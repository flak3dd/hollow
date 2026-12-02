//! Full multi-stage proxy verification probe.
//!
//! Unlike a raw TCP connect check, [`test_proxy`] walks the same upstream path
//! a launched browser will actually use:
//!
//! 1. **TCP reachability** to `host:port` (`tcp_ms`).
//! 2. **Proxy handshake & credentials** — HTTP `CONNECT` (with Basic
//!    `Proxy-Authorization` when configured) or SOCKS5 greeting + RFC 1929
//!    username/password sub-negotiation + `CONNECT`.
//! 3. **Egress & geo lookup** through the established tunnel (with multi-provider
//!    fallback when a geo service rate-limits residential/datacenter IPs).
//! 4. **Expectation enforcement** against `expected_country` and `expected_ip`
//!    when configured on the proxy.

use crate::error::ProxyError;
use crate::geo::{self, Egress, Expectations, WireTelemetry};
use crate::ip_class::IpClass;
use crate::socks5::WireError;
use crate::upstream;
use hollow_core::{ProxyConfig, ProxyKind};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// Structured outcome of [`test_proxy`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyTestReport {
    /// True only when TCP, proxy handshake/credentials, tunnel, egress lookup,
    /// and configured expectations (if any) all succeeded.
    pub ok: bool,
    /// Terminal stage reached: `"ok"`, `"validation"`, `"unsupported"`, `"tcp"`,
    /// `"auth"`, `"tunnel"`, `"egress"`, or `"expectations"`.
    pub stage: String,
    /// Milliseconds spent establishing the initial TCP connection to the proxy.
    pub tcp_ms: Option<u64>,
    /// Total end-to-end probe duration in milliseconds.
    pub total_ms: u64,
    /// Whether TCP connection to the proxy `host:port` succeeded.
    pub tcp_ok: bool,
    /// Whether HTTP `CONNECT` or SOCKS5 handshake + authentication succeeded.
    pub tunnel_ok: bool,
    /// Whether credentials were sent during the proxy handshake.
    pub auth_used: bool,
    /// Observed egress IP / country / city / ASN resolved through the tunnel.
    pub egress: Option<Egress>,
    /// Stage-0 offline IP class (`residential_or_isp`, `hosting`, `vpn_or_proxy`, `tor`, etc.).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip_class: Option<IpClass>,
    /// Wire-level TLS, timing, and echo telemetry observed on the probe tunnel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wire: Option<WireTelemetry>,
    /// Whether configured expectations matched (`None` if no expectations set).
    pub expectations_matched: Option<bool>,
    /// Concise human-readable verdict or actionable remediation guidance.
    pub message: String,
}

/// Runs the full proxy probe using the built-in geo endpoint fallback chain.
pub fn test_proxy(upstream: &ProxyConfig, timeout: Duration) -> ProxyTestReport {
    test_proxy_inner(upstream, None, timeout)
}

/// Runs the full proxy probe against a specific geo endpoint (used by tests and
/// custom self-hosted resolvers).
pub fn test_proxy_with_geo_url(
    upstream: &ProxyConfig,
    geo_url: &str,
    timeout: Duration,
) -> ProxyTestReport {
    test_proxy_inner(upstream, Some(geo_url), timeout)
}

fn test_proxy_inner(
    upstream: &ProxyConfig,
    geo_url: Option<&str>,
    timeout: Duration,
) -> ProxyTestReport {
    let started = Instant::now();
    let auth_used = upstream.credentials.is_some();

    if let Err(err) = upstream.validate() {
        return ProxyTestReport {
            ok: false,
            stage: "validation".into(),
            tcp_ms: None,
            total_ms: started.elapsed().as_millis() as u64,
            tcp_ok: false,
            tunnel_ok: false,
            auth_used,
            egress: None,
            ip_class: None,
            wire: None,
            expectations_matched: None,
            message: format!("Invalid proxy configuration: {err}"),
        };
    }

    if upstream.kind == ProxyKind::WireGuard {
        return ProxyTestReport {
            ok: false,
            stage: "unsupported".into(),
            tcp_ms: None,
            total_ms: started.elapsed().as_millis() as u64,
            tcp_ok: false,
            tunnel_ok: false,
            auth_used,
            egress: None,
            ip_class: None,
            wire: None,
            expectations_matched: None,
            message: format!(
                "WireGuard ({}:{}) is a layer-3 UDP tunnel and is not supported by Hollow's proxy relay (use HTTP CONNECT or SOCKS5).",
                upstream.host, upstream.port
            ),
        };
    }

    // Stage 1: TCP connect to the upstream proxy endpoint.
    let tcp_start = Instant::now();
    if let Err(err) = upstream::probe(upstream, timeout) {
        return ProxyTestReport {
            ok: false,
            stage: "tcp".into(),
            tcp_ms: None,
            total_ms: started.elapsed().as_millis() as u64,
            tcp_ok: false,
            tunnel_ok: false,
            auth_used,
            egress: None,
            ip_class: None,
            wire: None,
            expectations_matched: None,
            message: format!(
                "Could not connect to {}:{} over TCP: {err}",
                upstream.host, upstream.port
            ),
        };
    }
    let tcp_ms = tcp_start.elapsed().as_millis() as u64;

    // Stage 2 & 3: Handshake + Credentials + CONNECT/SOCKS5 Tunnel + Egress Geo.
    let resolve_result = match geo_url {
        Some(url) => geo::resolve_through(upstream, url, timeout),
        None => geo::resolve_with_timeout(upstream, timeout),
    };

    let egress = match resolve_result {
        Ok(egress) => egress,
        Err(err) => {
            let (stage, tunnel_ok, message) =
                classify_probe_error(upstream, &err, tcp_ms, timeout);
            let total_ms = started.elapsed().as_millis() as u64;
            return ProxyTestReport {
                ok: false,
                stage: stage.into(),
                tcp_ms: Some(tcp_ms),
                total_ms,
                tcp_ok: true,
                tunnel_ok,
                auth_used,
                egress: None,
                ip_class: None,
                wire: None,
                expectations_matched: None,
                message,
            };
        }
    };

    // Stage 4: Compare observed egress against expected_country / expected_ip.
    let expectations = Expectations::from_config(upstream);
    let total_ms = started.elapsed().as_millis() as u64;
    let proto = match upstream.kind {
        ProxyKind::Http => "HTTP CONNECT",
        ProxyKind::Socks5 => "SOCKS5",
        ProxyKind::WireGuard => "WireGuard",
    };
    let auth_label = if auth_used { " + auth" } else { "" };
    let location = format_egress_summary(&egress);
    let ip_class = Some(egress.ip_class);
    let wire = egress.wire.clone();

    if expectations.is_empty() {
        return ProxyTestReport {
            ok: true,
            stage: "ok".into(),
            tcp_ms: Some(tcp_ms),
            total_ms,
            tcp_ok: true,
            tunnel_ok: true,
            auth_used,
            egress: Some(egress),
            ip_class,
            wire,
            expectations_matched: None,
            message: format!(
                "Verified via {proto}{auth_label} in {total_ms} ms (TCP {tcp_ms} ms) · Exit {location}."
            ),
        };
    }

    match geo::check(&egress, &expectations) {
        Ok(()) => ProxyTestReport {
            ok: true,
            stage: "ok".into(),
            tcp_ms: Some(tcp_ms),
            total_ms,
            tcp_ok: true,
            tunnel_ok: true,
            auth_used,
            egress: Some(egress),
            ip_class,
            wire,
            expectations_matched: Some(true),
            message: format!(
                "Verified via {proto}{auth_label} in {total_ms} ms (TCP {tcp_ms} ms) · Exit {location} (expectations matched)."
            ),
        },
        Err(mismatch) => ProxyTestReport {
            ok: false,
            stage: "expectations".into(),
            tcp_ms: Some(tcp_ms),
            total_ms,
            tcp_ok: true,
            tunnel_ok: true,
            auth_used,
            egress: Some(egress),
            ip_class,
            wire,
            expectations_matched: Some(false),
            message: format!(
                "Tunnel & credentials work via {proto}{auth_label} (exit {location}), but {mismatch}."
            ),
        },
    }
}

fn format_egress_summary(e: &Egress) -> String {
    let mut details = Vec::new();
    if let Some(country) = &e.country {
        if let Some(city) = &e.city {
            details.push(format!("{city}, {country}"));
        } else {
            details.push(country.clone());
        }
    } else if let Some(city) = &e.city {
        details.push(city.clone());
    }
    if let Some(tz) = &e.timezone {
        details.push(tz.clone());
    }
    if let Some(asn) = &e.asn {
        details.push(asn.clone());
    }
    if details.is_empty() {
        e.ip.clone()
    } else {
        format!("{} ({})", e.ip, details.join(" · "))
    }
}

fn is_auth_reason(reason: &str) -> bool {
    let lower = reason.to_ascii_lowercase();
    lower.contains("407")
        || lower.contains("proxy authentication required")
        || lower.contains("no acceptable authentication method")
        || lower.contains("demanded credentials")
        || lower.contains("credentials rejected")
}

fn classify_probe_error(
    upstream: &ProxyConfig,
    err: &ProxyError,
    tcp_ms: u64,
    timeout: Duration,
) -> (&'static str, bool, String) {
    match err {
        ProxyError::Wire(WireError::CredentialsRejected) => (
            "auth",
            false,
            format!(
                "TCP reachable ({tcp_ms} ms), but SOCKS5 rejected the username and password."
            ),
        ),
        ProxyError::Wire(WireError::AuthClosed) => (
            "auth",
            false,
            format!(
                "TCP reachable ({tcp_ms} ms) and SOCKS5 requested username/password auth, but {}:{} closed the connection immediately after receiving the credentials — check your username/password, plan status, or IP allowlist.",
                upstream.host, upstream.port
            ),
        ),
        ProxyError::Wire(WireError::ConnectClosed) => (
            "tunnel",
            false,
            format!(
                "TCP reachable ({tcp_ms} ms) and SOCKS5 authentication succeeded, but {}:{} closed the connection during CONNECT — try toggling 'Resolve DNS on the proxy' or check whether the proxy exit is online.",
                upstream.host, upstream.port
            ),
        ),
        ProxyError::InvalidUpstream(_, reason) if is_auth_reason(reason) => {
            let detail = if upstream.credentials.is_none() {
                format!(
                    "TCP reachable ({tcp_ms} ms), but proxy requires authentication ({reason}) and no username/password are configured."
                )
            } else {
                format!(
                    "TCP reachable ({tcp_ms} ms), but proxy rejected the configured credentials ({reason})."
                )
            };
            ("auth", false, detail)
        }
        ProxyError::Wire(WireError::BadVersion(0x48)) => (
            "tunnel",
            false,
            format!(
                "TCP reachable ({tcp_ms} ms), but {}:{} replied with HTTP instead of SOCKS5 — try switching Kind to HTTP CONNECT.",
                upstream.host, upstream.port
            ),
        ),
        ProxyError::Wire(WireError::Truncated) => {
            match upstream::diagnose_socks5_greeting_eof(upstream, timeout) {
                Some(upstream::Socks5GreetingEofHint::RequiresUserPass) => (
                    "auth",
                    false,
                    format!(
                        "TCP reachable ({tcp_ms} ms), and {}:{} requires SOCKS5 username/password authentication, but no credentials are configured.",
                        upstream.host, upstream.port
                    ),
                ),
                Some(upstream::Socks5GreetingEofHint::SpeaksHttpConnect) => (
                    "tunnel",
                    false,
                    format!(
                        "TCP reachable ({tcp_ms} ms), but {}:{} replied with HTTP instead of SOCKS5 — try switching Kind to HTTP CONNECT.",
                        upstream.host, upstream.port
                    ),
                ),
                None => (
                    "tunnel",
                    false,
                    format!(
                        "TCP reachable ({tcp_ms} ms), but {}:{} closed the connection during the SOCKS5 greeting (check the port, protocol kind, or IP allowlist).",
                        upstream.host, upstream.port
                    ),
                ),
            }
        }
        ProxyError::Wire(wire) => (
            "tunnel",
            false,
            format!(
                "TCP reachable ({tcp_ms} ms), but SOCKS5 handshake failed: {wire}."
            ),
        ),
        ProxyError::InvalidUpstream(_, reason) => {
            let hint = if upstream.kind == ProxyKind::Http && !reason.contains("HTTP/") {
                " Check whether this endpoint speaks SOCKS5 instead of HTTP CONNECT."
            } else {
                ""
            };
            (
                "tunnel",
                false,
                format!("TCP reachable ({tcp_ms} ms), but tunnel failed: {reason}.{hint}"),
            )
        }
        ProxyError::Geo(reason) => (
            "egress",
            true,
            format!(
                "TCP ({tcp_ms} ms) and proxy tunnel succeeded, but egress IP lookup failed: {reason}."
            ),
        ),
        ProxyError::Io(io_err) => {
            let hint = if upstream.kind == ProxyKind::Http
                && io_err.kind() == std::io::ErrorKind::UnexpectedEof
            {
                " (If this endpoint is SOCKS5, try switching Kind to SOCKS5.)"
            } else {
                ""
            };
            (
                "tunnel",
                false,
                format!(
                    "TCP reachable ({tcp_ms} ms), but proxy tunnel closed or timed out: {io_err}.{hint}"
                ),
            )
        }
        other => (
            "tunnel",
            false,
            format!("TCP reachable ({tcp_ms} ms), but tunnel failed: {other}."),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::socks5;
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, SocketAddr, TcpListener};
    use std::thread;

    fn spawn_http_connect_proxy(
        require_auth_header: Option<&'static str>,
        geo_body: &'static str,
    ) -> u16 {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                thread::spawn(move || {
                    let mut s = stream;
                    let mut buf = [0u8; 2048];
                    let Ok(n) = s.read(&mut buf) else { return };
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]);
                    if let Some(expected_auth) = require_auth_header {
                        if !req.contains(expected_auth) {
                            let _ = s.write_all(
                                b"HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm=\"test\"\r\nContent-Length: 0\r\n\r\n",
                            );
                            return;
                        }
                    }
                    let _ = s.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n");
                    // Read the tunnelled plain-HTTP GET for geo_url.
                    let Ok(n2) = s.read(&mut buf) else { return };
                    if n2 == 0 {
                        return;
                    }
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        geo_body.len(),
                        geo_body
                    );
                    let _ = s.write_all(resp.as_bytes());
                });
            }
        });
        port
    }

    fn spawn_socks5_auth_proxy(
        want_user: &'static str,
        want_pass: &'static str,
        geo_body: &'static str,
    ) -> u16 {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                thread::spawn(move || {
                    let mut s = stream;
                    let Ok(offered) = socks5::read_greeting(&mut s) else {
                        return;
                    };
                    if !offered.contains(&socks5::METHOD_USERPASS) {
                        let _ = socks5::write_method(&mut s, socks5::METHOD_NONE_ACCEPTABLE);
                        return;
                    }
                    let _ = socks5::write_method(&mut s, socks5::METHOD_USERPASS);
                    // Read RFC 1929 auth: [0x01, ulen, user..., plen, pass...]
                    let Ok(head) = socks5::read_exact(&mut s, 2) else {
                        return;
                    };
                    let ulen = head[1] as usize;
                    let Ok(u_bytes) = socks5::read_exact(&mut s, ulen) else {
                        return;
                    };
                    let Ok(plen_b) = socks5::read_exact(&mut s, 1) else {
                        return;
                    };
                    let Ok(p_bytes) = socks5::read_exact(&mut s, plen_b[0] as usize) else {
                        return;
                    };
                    let ok = u_bytes == want_user.as_bytes() && p_bytes == want_pass.as_bytes();
                    let _ = s.write_all(&[socks5::AUTH_VERSION, if ok { 0x00 } else { 0x01 }]);
                    if !ok {
                        return;
                    }
                    let Ok((_target, _port)) = socks5::read_connect(&mut s) else {
                        return;
                    };
                    let bound = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
                    let _ = socks5::write_reply(&mut s, socks5::REP_SUCCEEDED, bound);
                    let mut buf = [0u8; 1024];
                    let Ok(n) = s.read(&mut buf) else { return };
                    if n == 0 {
                        return;
                    }
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        geo_body.len(),
                        geo_body
                    );
                    let _ = s.write_all(resp.as_bytes());
                });
            }
        });
        port
    }

    #[test]
    fn http_connect_probe_verifies_auth_and_egress() {
        // Basic base64("alice:secret") == "YWxpY2U6c2VjcmV0"
        let port = spawn_http_connect_proxy(
            Some("Proxy-Authorization: Basic YWxpY2U6c2VjcmV0"),
            r#"{"ip":"203.0.113.7","country":"AU","city":"Sydney","org":"AS4804 Optus"}"#,
        );
        let mut cfg = ProxyConfig::new("joe", ProxyKind::Http, "127.0.0.1", port)
            .with_credentials("alice", "secret");
        cfg.expected_country = Some("AU".into());

        let report = test_proxy_with_geo_url(&cfg, "http://geo.test/json", Duration::from_secs(3));
        assert!(report.ok, "{report:?}");
        assert_eq!(report.stage, "ok");
        assert!(report.tcp_ok);
        assert!(report.tunnel_ok);
        assert!(report.auth_used);
        assert_eq!(report.expectations_matched, Some(true));
        let egress = report.egress.expect("egress populated");
        assert_eq!(egress.ip, "203.0.113.7");
        assert_eq!(egress.country.as_deref(), Some("AU"));
        assert_eq!(egress.city.as_deref(), Some("Sydney"));
        assert_eq!(egress.asn.as_deref(), Some("AS4804 Optus"));
    }

    #[test]
    fn http_407_is_reported_as_auth_failure_not_tcp_success() {
        let port = spawn_http_connect_proxy(
            Some("Proxy-Authorization: Basic YWxpY2U6c2VjcmV0"),
            r#"{"ip":"203.0.113.7"}"#,
        );
        let cfg = ProxyConfig::new("joe", ProxyKind::Http, "127.0.0.1", port)
            .with_credentials("alice", "wrong");

        let report = test_proxy_with_geo_url(&cfg, "http://geo.test/json", Duration::from_secs(3));
        assert!(!report.ok);
        assert_eq!(report.stage, "auth");
        assert!(report.tcp_ok);
        assert!(!report.tunnel_ok);
        assert!(report.message.contains("407"), "{}", report.message);
    }

    #[test]
    fn socks5_probe_verifies_credentials_and_catches_rejection() {
        let port = spawn_socks5_auth_proxy(
            "bob",
            "hunter2",
            r#"{"ip":"198.51.100.9","country_code":"US","country":"United States","city":"Austin","asn":7922}"#,
        );
        let ok_cfg = ProxyConfig::new("us-socks", ProxyKind::Socks5, "127.0.0.1", port)
            .with_credentials("bob", "hunter2");
        let ok_report =
            test_proxy_with_geo_url(&ok_cfg, "http://geo.test/json", Duration::from_secs(3));
        assert!(ok_report.ok, "{ok_report:?}");
        assert_eq!(ok_report.stage, "ok");
        assert!(ok_report.tunnel_ok);
        let eg = ok_report.egress.unwrap();
        assert_eq!(eg.country.as_deref(), Some("US"));
        assert_eq!(eg.asn.as_deref(), Some("AS7922"));

        let bad_cfg = ProxyConfig::new("us-socks", ProxyKind::Socks5, "127.0.0.1", port)
            .with_credentials("bob", "badpass");
        let bad_report =
            test_proxy_with_geo_url(&bad_cfg, "http://geo.test/json", Duration::from_secs(3));
        assert!(!bad_report.ok);
        assert_eq!(bad_report.stage, "auth");
        assert!(bad_report.tcp_ok);
        assert!(!bad_report.tunnel_ok);
    }

    #[test]
    fn socks5_against_http_proxy_suggests_switching_to_http_connect() {
        // Spawn a responder that immediately replies with an HTTP/1.1 400 to a SOCKS5 greeting.
        let http_only = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let http_port = http_only.local_addr().unwrap().port();
        thread::spawn(move || {
            for mut s in http_only.incoming().flatten() {
                let mut buf = [0u8; 32];
                let _ = s.read(&mut buf);
                let _ = s.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
            }
        });
        let cfg = ProxyConfig::new("wrong-kind", ProxyKind::Socks5, "127.0.0.1", http_port);
        let report = test_proxy_with_geo_url(&cfg, "http://geo.test/json", Duration::from_secs(3));
        assert!(!report.ok);
        assert_eq!(report.stage, "tunnel");
        assert!(
            report.message.contains("HTTP CONNECT"),
            "expected protocol hint, got: {}",
            report.message
        );
    }

    #[test]
    fn wireguard_reports_unsupported_immediately_without_tcp_wait() {
        // 192.0.2.1 (TEST-NET-1) would otherwise hang for the full TCP timeout.
        let cfg = ProxyConfig::new("wg", ProxyKind::WireGuard, "192.0.2.1", 51820);
        let report = test_proxy_with_geo_url(&cfg, "http://geo.test/json", Duration::from_secs(5));
        assert!(!report.ok);
        assert_eq!(report.stage, "unsupported");
        assert!(!report.tcp_ok);
        assert!(!report.tunnel_ok);
        assert!(
            report.total_ms < 500,
            "should not wait for TCP dial: {report:?}"
        );
    }

    #[test]
    fn post_tunnel_geo_drop_reports_egress_stage_with_tunnel_ok() {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let mut buf = [0u8; 1024];
                if s.read(&mut buf).unwrap_or(0) == 0 {
                    continue;
                }
                let _ = s.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n");
                let _ = s.read(&mut buf);
                // Close immediately to simulate geo endpoint dropping post-tunnel.
            }
        });
        let cfg = ProxyConfig::new("drop-geo", ProxyKind::Http, "127.0.0.1", port);
        let report = test_proxy_with_geo_url(&cfg, "http://geo.test/json", Duration::from_secs(3));
        assert!(!report.ok);
        assert_eq!(report.stage, "egress", "{report:?}");
        assert!(report.tcp_ok);
        assert!(report.tunnel_ok);
    }

    #[test]
    fn country_mismatch_reports_expectations_stage_with_tunnel_ok() {
        let port = spawn_http_connect_proxy(
            None,
            r#"{"ip":"203.0.113.7","country":"DE","city":"Frankfurt"}"#,
        );
        let mut cfg = ProxyConfig::new("au-proxy", ProxyKind::Http, "127.0.0.1", port);
        cfg.expected_country = Some("AU".into());

        let report = test_proxy_with_geo_url(&cfg, "http://geo.test/json", Duration::from_secs(3));
        assert!(!report.ok);
        assert_eq!(report.stage, "expectations");
        assert!(report.tunnel_ok);
        assert_eq!(report.expectations_matched, Some(false));
        assert!(report.message.contains("AU") && report.message.contains("DE"));
    }

    #[test]
    fn socks5_eof_after_auth_is_reported_as_auth_failure() {
        // Real-world SOCKS5 gateways frequently drop the TCP socket with 0 bytes
        // instead of replying [0x01, 0x01] on bad credentials or IP-allowlist failure,
        // and also drop on a no-auth greeting instead of replying [0x05, 0xFF].
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let Ok(offered) = socks5::read_greeting(&mut s) else {
                    continue;
                };
                if !offered.contains(&socks5::METHOD_USERPASS) {
                    // Close immediately with EOF rather than 0x05 0xFF.
                    continue;
                }
                let _ = socks5::write_method(&mut s, socks5::METHOD_USERPASS);
                let mut buf = [0u8; 256];
                let _ = s.read(&mut buf);
                // Close immediately with EOF rather than 0x01 0x01.
            }
        });

        let with_creds = ProxyConfig::new("strict-socks", ProxyKind::Socks5, "127.0.0.1", port)
            .with_credentials("alice", "wrong");
        let auth_report =
            test_proxy_with_geo_url(&with_creds, "http://geo.test/json", Duration::from_secs(3));
        assert!(!auth_report.ok);
        assert_eq!(auth_report.stage, "auth", "{}", auth_report.message);
        assert!(auth_report.tcp_ok);
        assert!(!auth_report.tunnel_ok);
        assert!(
            auth_report
                .message
                .contains("closed the connection immediately after receiving the credentials"),
            "{}",
            auth_report.message
        );

        let no_creds = ProxyConfig::new("strict-socks", ProxyKind::Socks5, "127.0.0.1", port);
        let no_auth_report =
            test_proxy_with_geo_url(&no_creds, "http://geo.test/json", Duration::from_secs(3));
        assert!(!no_auth_report.ok);
        assert_eq!(no_auth_report.stage, "auth", "{}", no_auth_report.message);
        assert!(
            no_auth_report
                .message
                .contains("requires SOCKS5 username/password authentication"),
            "{}",
            no_auth_report.message
        );
    }

    #[test]
    fn socks5_eof_on_http_only_proxy_suggests_http_connect() {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let mut buf = [0u8; 256];
                let Ok(n) = s.read(&mut buf) else { continue };
                if n > 0 && buf[..n].starts_with(b"CONNECT ") {
                    let _ = s.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n");
                }
                // Non-HTTP bytes (like a SOCKS5 greeting) get silent EOF.
            }
        });

        let cfg = ProxyConfig::new("http-silent-eof", ProxyKind::Socks5, "127.0.0.1", port);
        let report = test_proxy_with_geo_url(&cfg, "http://geo.test/json", Duration::from_secs(3));
        assert!(!report.ok);
        assert_eq!(report.stage, "tunnel");
        assert!(
            report.message.contains("HTTP CONNECT"),
            "expected HTTP CONNECT hint, got: {}",
            report.message
        );
    }

    #[test]
    fn socks5_eof_during_connect_reports_auth_succeeded() {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let Ok(_) = socks5::read_greeting(&mut s) else {
                    continue;
                };
                let _ = socks5::write_method(&mut s, socks5::METHOD_USERPASS);
                let mut auth_buf = [0u8; 256];
                let _ = s.read(&mut auth_buf);
                let _ = s.write_all(&[socks5::AUTH_VERSION, 0x00]);
                let _ = socks5::read_connect(&mut s);
                // Drop right after receiving CONNECT.
            }
        });

        let cfg = ProxyConfig::new("drop-connect", ProxyKind::Socks5, "127.0.0.1", port)
            .with_credentials("bob", "ok");
        let report = test_proxy_with_geo_url(&cfg, "http://geo.test/json", Duration::from_secs(3));
        assert!(!report.ok);
        assert_eq!(report.stage, "tunnel");
        assert!(
            report
                .message
                .contains("SOCKS5 authentication succeeded")
                && report.message.contains("during CONNECT"),
            "{}",
            report.message
        );
    }
}
