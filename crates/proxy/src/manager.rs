//! Owning the local endpoint for every running profile.
//!
//! # Start, verify, or start nothing
//!
//! The order here is load-bearing. A profile is only given a browser once its
//! egress has been confirmed, because a browser that starts first and fails
//! verification second has already made requests. Anyone can observe - the
//! sites it visited saw the wrong IP, and the DNS resolver saw the names.
//!
//! So the sequence is: dial the upstream, resolve geo through the tunnel, check
//! the answer against expectations, and only then bind the local endpoint. A
//! mismatch leaves no endpoint, no browser, and nothing to clean up.
//!
//! # Why a mismatch is not retried here
//!
//! A wrong-country exit is not a flaky failure. The same endpoint will produce
//! the same answer on the next attempt, so retrying it wastes time and hides
//! the problem. The error says so, and the caller rotates to a different
//! upstream.
//!
//! # Endpoint lifetime
//!
//! Endpoints are keyed by [`ProfileId`] and live until explicitly stopped. A
//! stopped endpoint's port is released, so a restarted profile gets a fresh one
//! rather than inheriting a stale listener.
//!
//! Replacement is the awkward case, and it is why each endpoint carries a
//! generation number. `start` for a profile that is already running stops the
//! old endpoint and installs a new one, but the *old handle* still exists - in
//! a launcher that restarted the profile, say - and its `Drop` runs later. If a
//! handle stopped "its" profile by id alone, the successor would be torn down
//! and the browser left pointed at a port nothing listens on. A handle therefore
//! stops the entry only if it is still the generation that handle started.
//!
//! # Poisoning
//!
//! The map is behind one mutex, and a panic while it was held would otherwise
//! poison it and make every later call panic - one failed connection thread
//! turning into a manager that can neither report nor stop any profile's proxy.
//! The contents are still valid (every mutation is a single insert or remove),
//! so the poison is cleared rather than propagated.

use crate::error::ProxyError;
use crate::geo::{self, Expectations};
use crate::local::{self, LocalEndpoint};
use crate::upstream;
use hollow_core::{ProfileId, ProxyConfig, ProxyId};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// Options for bringing a profile's proxy up.
#[derive(Debug, Clone)]
pub struct StartOptions {
    /// How long to allow for the TCP connect, handshake, and geo lookup.
    pub timeout: Duration,
    /// Override the geo endpoint. Mainly for tests and self-hosted resolvers.
    pub geo_url: Option<String>,
    /// Skip geo verification entirely.
    ///
    /// For a profile with no country or IP expectation this costs a round trip
    /// and proves nothing, so skipping is reasonable. It must never be used to
    /// wave through an expectation that was actually set.
    pub skip_verify: bool,
    /// When `skip_verify` is true, attempt a bounded non-fatal geo lookup to
    /// record `observed_egress_ip` for workspace collision checks and cross-IP
    /// WAF rotation cleanup, without failing launch if the geo service errors.
    pub observe_egress: bool,
}

impl Default for StartOptions {
    fn default() -> Self {
        Self {
            timeout: crate::upstream::CONNECT_TIMEOUT,
            geo_url: None,
            skip_verify: false,
            observe_egress: false,
        }
    }
}

impl StartOptions {
    /// Options for a profile with no egress expectations.
    pub fn unverified() -> Self {
        Self {
            skip_verify: true,
            observe_egress: false,
            ..Default::default()
        }
    }

    /// Options for a profile with no egress expectations that still records
    /// its observed exit IP on a best-effort, non-fatal basis.
    pub fn observe_only(timeout: Duration) -> Self {
        Self {
            timeout,
            geo_url: None,
            skip_verify: true,
            observe_egress: true,
        }
    }
}

/// A live endpoint plus the egress it was confirmed to have.
#[derive(Debug)]
pub struct ActiveProxy {
    endpoint: LocalEndpoint,
    upstream: ProxyConfig,
    /// `None` when verification was skipped.
    egress: Option<geo::Egress>,
    /// Which `start` produced this entry. A handle compares it against its own
    /// before stopping, so a superseded handle cannot stop its successor.
    generation: u64,
}

/// A handle that stops its endpoint when dropped.
///
/// This is the safety net: a proxy that outlives its profile is a listener
/// that outlives it, and dropping a handle is the natural place to prevent that.
///
/// The handle only stops *its* endpoint. If the profile's proxy was replaced
/// while this handle was alive, the entry under the profile belongs to someone
/// else and is left running - see the module docs on generations.
#[derive(Debug)]
pub struct ProxyHandle {
    profile: ProfileId,
    generation: u64,
    manager: ProxyManager,
}

impl ProxyHandle {
    pub fn profile(&self) -> ProfileId {
        self.profile
    }

    /// The `--proxy-server` value for this profile's browser.
    pub fn proxy_server_arg(&self) -> String {
        self.manager
            .endpoint_for(self.profile)
            .map(|e| e.proxy_server_arg())
            .unwrap_or_default()
    }

    /// The egress observed at start, if verification ran.
    pub fn egress(&self) -> Option<geo::Egress> {
        self.manager.egress_for(self.profile)
    }

    /// Stops the endpoint now rather than at drop.
    pub fn stop(self) {
        self.manager.stop_if_current(self.profile, self.generation);
    }
}

impl Drop for ProxyHandle {
    fn drop(&mut self) {
        self.manager.stop_if_current(self.profile, self.generation);
    }
}

/// The manager's map, plus the counter that makes a stale handle detectable.
#[derive(Debug, Default)]
struct State {
    endpoints: HashMap<ProfileId, ActiveProxy>,
    /// Bumped for every endpoint ever started in this manager.
    next_generation: u64,
}

/// Tracks local endpoints by profile.
#[derive(Clone, Debug, Default)]
pub struct ProxyManager {
    inner: Arc<Mutex<State>>,
}

impl ProxyManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// The map, with a poisoned lock recovered rather than propagated.
    ///
    /// Only this module mutates the map, and every mutation is a single insert
    /// or remove, so the contents are consistent even if the previous holder
    /// panicked mid-call. Propagating the poison would turn one panic into a
    /// manager where every later call panics - including `stop`, which is what
    /// would clean up the endpoints.
    fn state(&self) -> MutexGuard<'_, State> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Verifies egress, then starts a local endpoint for `profile`.
    ///
    /// Returns the handle, plus the upstream it is bound to so a caller can
    /// record what the profile is actually running on. Rejects with
    /// [`ProxyError::NotConfigured`] when the profile has no proxy, and with
    /// [`ProxyError::EgressMismatch`] when the exit is not what was expected -
    /// in both cases without starting anything.
    pub fn start(
        &self,
        profile: ProfileId,
        upstream: &ProxyConfig,
        opts: &StartOptions,
    ) -> Result<(ProxyHandle, ProxyConfig), ProxyError> {
        // Validate before any side effect, so a malformed config cannot leave a
        // half-started endpoint behind.
        upstream
            .validate()
            .map_err(|e| ProxyError::InvalidUpstream(upstream.id, e.to_string()))?;

        // A tunnelled proxy is already in the routing table; there is nothing to
        // CONNECT through. Starting a local listener would only add a hop.
        if upstream.kind.is_tunnelled() {
            return Err(ProxyError::InvalidUpstream(
                upstream.id,
                "wireguard profiles do not need a local socks endpoint".into(),
            ));
        }

        // Replacing a live endpoint first means the old one cannot be left
        // dangling if this attempt fails partway.
        self.stop(profile);

        let expectations = Expectations::from_config(upstream);
        if opts.skip_verify && !expectations.is_empty() {
            // Expectations were set but verification was asked to be skipped.
            // Honouring that silently is how a wrong-country profile ships, so
            // it is refused rather than treated as a typo. Checked before the
            // probe because it is a configuration mistake, not a network one.
            return Err(ProxyError::InvalidUpstream(
                upstream.id,
                "verification skipped but egress expectations are set".into(),
            ));
        }

        // Reachability next, even when verification is skipped. One round trip
        // now beats a profile that launches healthy and fails every request.
        upstream::probe(upstream, opts.timeout)?;
        // Then the credentials, also even when verification is skipped: a
        // proxy that refuses them would otherwise launch "healthy" and fail
        // every page silently.
        upstream::probe_auth(upstream, opts.timeout)?;

        let egress = if opts.skip_verify {
            if opts.observe_egress {
                let observed = match &opts.geo_url {
                    Some(url) => geo::resolve_through(upstream, url, opts.timeout),
                    None => geo::resolve_through(upstream, geo::DEFAULT_GEO_URL, opts.timeout),
                };
                match observed {
                    Ok(e) => Some(e),
                    Err(err) => {
                        tracing::debug!(
                            profile = %profile,
                            proxy = %upstream.id,
                            %err,
                            "best-effort egress observation unavailable; continuing launch"
                        );
                        None
                    }
                }
            } else {
                None
            }
        } else {
            let observed = match &opts.geo_url {
                Some(url) => geo::resolve_through(upstream, url, opts.timeout)?,
                None => geo::resolve_with_timeout(upstream, opts.timeout)?,
            };
            geo::check(&observed, &expectations)?;
            Some(observed)
        };

        let endpoint = local::start(upstream)?;
        let loopback_port = endpoint.port();
        let proxy_id = upstream.id;

        let generation = {
            let mut state = self.state();
            state.next_generation += 1;
            let generation = state.next_generation;
            state.endpoints.insert(
                profile,
                ActiveProxy {
                    endpoint,
                    upstream: upstream.clone(),
                    egress: egress.clone(),
                    generation,
                },
            );
            generation
        };
        tracing::info!(
            profile = %profile,
            proxy = %proxy_id,
            port = loopback_port,
            egress = egress.as_ref().map(|e| e.ip.as_str()).unwrap_or("unverified"),
            "profile proxy is live"
        );

        Ok((
            ProxyHandle {
                profile,
                generation,
                manager: self.clone(),
            },
            upstream.clone(),
        ))
    }

    /// Stops and forgets the endpoint for `profile`. No-op if there is none.
    pub fn stop(&self, profile: ProfileId) {
        let removed = self.state().endpoints.remove(&profile);
        if let Some(a) = removed {
            a.endpoint.stop();
            tracing::info!(%profile, "profile proxy stopped");
        }
    }

    /// Stops the endpoint for `profile` only if it is still `generation`'s.
    ///
    /// This is what a [`ProxyHandle`] calls on drop. When the endpoint has been
    /// replaced, the entry belongs to the replacement and stopping it would
    /// leave a live browser pointed at a dead port.
    fn stop_if_current(&self, profile: ProfileId, generation: u64) {
        let removed = {
            let mut state = self.state();
            match state.endpoints.get(&profile) {
                Some(a) if a.generation == generation => state.endpoints.remove(&profile),
                _ => None,
            }
        };
        if let Some(a) = removed {
            a.endpoint.stop();
            tracing::info!(%profile, "profile proxy stopped");
        }
    }

    /// The proxy a profile is currently bound to, if any.
    pub fn upstream_for(&self, profile: ProfileId) -> Option<ProxyConfig> {
        self.state()
            .endpoints
            .get(&profile)
            .map(|a| a.upstream.clone())
    }

    /// The local port assigned to a profile, if it has one.
    pub fn port_for(&self, profile: ProfileId) -> Option<u16> {
        self.state()
            .endpoints
            .get(&profile)
            .map(|a| a.endpoint.port())
    }

    fn endpoint_for(&self, profile: ProfileId) -> Option<LocalEndpointView> {
        self.state()
            .endpoints
            .get(&profile)
            .map(|a| LocalEndpointView {
                port: a.endpoint.port(),
            })
    }

    fn egress_for(&self, profile: ProfileId) -> Option<geo::Egress> {
        self.state()
            .endpoints
            .get(&profile)
            .and_then(|a| a.egress.clone())
    }

    /// Profiles with a live proxy.
    pub fn active_profiles(&self) -> Vec<ProfileId> {
        self.state().endpoints.keys().copied().collect()
    }

    /// Stops every endpoint. Used on shutdown and in tests.
    pub fn stop_all(&self) {
        let drained: Vec<ActiveProxy> = self.state().endpoints.drain().map(|(_, v)| v).collect();
        for a in drained {
            a.endpoint.stop();
        }
    }

    /// The `ProxyId` a profile is running on, for cross-checking against config.
    pub fn proxy_id_for(&self, profile: ProfileId) -> Option<ProxyId> {
        self.upstream_for(profile).map(|u| u.id)
    }
}

/// Minimal view of an endpoint, so the manager does not hand out a reference to
/// live state it does not own.
pub(crate) struct LocalEndpointView {
    pub(crate) port: u16,
}

impl LocalEndpointView {
    fn proxy_server_arg(&self) -> String {
        format!("socks5://127.0.0.1:{}", self.port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::socks5;
    use hollow_core::ProxyKind;
    use std::net::{Ipv4Addr, SocketAddr, TcpListener};
    use std::thread;

    /// A port nothing is listening on. Used to model a dead upstream.
    fn dead_port() -> u16 {
        TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    /// A SOCKS5 upstream that accepts connections and answers any CONNECT with
    /// success. Nothing here verifies geo, so it backs the `unverified` path.
    ///
    /// It runs in a loop rather than serving one connection: the local listener
    /// and the reachability probe each dial it, and a listener that exits after
    /// one accept would leave later tests with a dead port.
    fn live_upstream() -> u16 {
        let l = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = l.local_addr().unwrap().port();
        thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                thread::spawn(move || {
                    let _ = socks5::read_greeting(&mut c);
                    let _ = socks5::write_method(&mut c, socks5::METHOD_NONE);
                    if socks5::read_connect(&mut c).is_ok() {
                        let _ = socks5::write_reply(
                            &mut c,
                            socks5::REP_SUCCEEDED,
                            "127.0.0.1:0".parse().unwrap(),
                        );
                    }
                    // Hold briefly so the probe's connect is not a race against
                    // an immediate close.
                    let _ = c.shutdown(std::net::Shutdown::Both);
                });
            }
        });
        port
    }

    /// Reads a client's request headers off the tunnel.
    ///
    /// A server has to receive the request before it answers it. This stub used
    /// to reply the instant the SOCKS5 CONNECT came back and then shut the socket
    /// down, which reset the connection while the client was still writing its
    /// request. Whether that surfaced as a reset or a successful read depended on
    /// how the two threads happened to be scheduled, so the test failed perhaps
    /// half the time and passed the rest.
    fn read_request(c: &mut impl std::io::Read) {
        let mut seen: Vec<u8> = Vec::new();
        let mut byte = [0u8; 1];
        // Bounded, so a broken client cannot wedge the stub's thread.
        while seen.len() < 16 * 1024 {
            match c.read(&mut byte) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    seen.push(byte[0]);
                    if seen.ends_with(b"\r\n\r\n") {
                        break;
                    }
                }
            }
        }
    }

    /// An upstream that also answers the geo HTTP request, reporting a fixed
    /// country. This makes the mismatch path testable without the internet.
    fn geo_upstream(country: &str, ip: &str) -> u16 {
        let l = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = l.local_addr().unwrap().port();
        let body = format!(r#"{{"ip":"{ip}","country":"{country}","city":"Nowhere"}}"#);
        let body_for = body.clone();
        thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                let body = body_for.clone();
                // Without this a client that stalls mid-request would hold the
                // stub's thread forever.
                let _ = c.set_read_timeout(Some(Duration::from_secs(5)));
                thread::spawn(move || {
                    let _ = socks5::read_greeting(&mut c);
                    let _ = socks5::write_method(&mut c, socks5::METHOD_NONE);
                    if socks5::read_connect(&mut c).is_err() {
                        return;
                    }
                    let _ = socks5::write_reply(
                        &mut c,
                        socks5::REP_SUCCEEDED,
                        "127.0.0.1:0".parse().unwrap(),
                    );
                    read_request(&mut c);
                    // Minimal HTTP/1.1 reply with a Content-Length so the client
                    // can find the end of the body.
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    use std::io::Write;
                    let _ = c.write_all(resp.as_bytes());
                    let _ = c.flush();
                    // Half-close. The client reads to end-of-stream, so it needs
                    // to see the end of *our* side; tearing the whole socket down
                    // can discard the reply and reset anything the client had
                    // left to send.
                    let _ = c.shutdown(std::net::Shutdown::Write);
                });
            }
        });
        port
    }

    fn socks_config(port: u16) -> ProxyConfig {
        let mut c = ProxyConfig::new("t", ProxyKind::Socks5, "127.0.0.1", port);
        c.socks_remote_dns = true;
        c
    }

    /// A config with no expectations and verification skipped, which is the only
    /// combination that can start without reaching the internet.
    fn startable() -> (ProxyConfig, StartOptions) {
        (socks_config(live_upstream()), StartOptions::unverified())
    }

    #[test]
    fn a_profile_with_no_proxy_is_refused() {
        let m = ProxyManager::new();
        let err = m
            .start(
                ProfileId::new(),
                &ProxyConfig::new("x", ProxyKind::Http, " ", 8080),
                &StartOptions::unverified(),
            )
            .unwrap_err();
        assert!(matches!(err, ProxyError::InvalidUpstream(..)));
    }

    /// WireGuard needs no local listener: it is already in the routing table.
    #[test]
    fn a_wireguard_profile_is_refused_a_local_endpoint() {
        let m = ProxyManager::new();
        let wg = ProxyConfig::new("wg", ProxyKind::WireGuard, "10.0.0.1", 51820);
        let err = m
            .start(ProfileId::new(), &wg, &StartOptions::unverified())
            .unwrap_err();
        assert!(matches!(err, ProxyError::InvalidUpstream(..)));
    }

    /// The whole point of the ordering: expectations set plus verification
    /// skipped must not quietly produce a browser.
    #[test]
    fn skipping_verification_with_expectations_set_is_refused() {
        let m = ProxyManager::new();
        let mut cfg = socks_config(live_upstream());
        cfg.expected_country = Some("AU".into());
        let err = m
            .start(ProfileId::new(), &cfg, &StartOptions::unverified())
            .unwrap_err();
        assert!(err.to_string().contains("expectations are set"), "{err}");
        assert!(m.active_profiles().is_empty());
    }

    /// A SOCKS5 upstream that requires user/pass and accepts only `u`/`p`.
    fn socks_auth_upstream() -> u16 {
        let l = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = l.local_addr().unwrap().port();
        thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                thread::spawn(move || {
                    if socks5::read_greeting(&mut c).is_err() {
                        return;
                    }
                    let _ = socks5::write_method(&mut c, socks5::METHOD_USERPASS);
                    let Ok(head) = socks5::read_exact(&mut c, 2) else {
                        return;
                    };
                    let user = socks5::read_exact(&mut c, head[1] as usize).unwrap_or_default();
                    let plen = socks5::read_exact(&mut c, 1).map(|b| b[0]).unwrap_or(0);
                    let pass = socks5::read_exact(&mut c, plen as usize).unwrap_or_default();
                    let ok = user == b"u" && pass == b"p";
                    let _ = std::io::Write::write_all(
                        &mut c,
                        &[socks5::AUTH_VERSION, if ok { 0 } else { 1 }],
                    );
                    if ok && socks5::read_connect(&mut c).is_ok() {
                        let _ = socks5::write_reply(
                            &mut c,
                            socks5::REP_SUCCEEDED,
                            "127.0.0.1:0".parse().unwrap(),
                        );
                    }
                    let _ = c.shutdown(std::net::Shutdown::Both);
                });
            }
        });
        port
    }

    /// An HTTP upstream that answers 407 unless Basic auth is `u:p`.
    fn http_auth_upstream() -> u16 {
        let l = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = l.local_addr().unwrap().port();
        thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                thread::spawn(move || {
                    use std::io::{Read, Write};
                    let mut raw = Vec::new();
                    let mut b = [0u8; 1];
                    while !raw.ends_with(b"\r\n\r\n") {
                        match c.read(&mut b) {
                            Ok(1) => raw.push(b[0]),
                            _ => return,
                        }
                    }
                    let req = String::from_utf8_lossy(&raw);
                    // base64("u:p") == "dTpw"
                    let reply: &[u8] = if req.contains("Proxy-Authorization: Basic dTpw") {
                        b"HTTP/1.1 200 Connection established\r\n\r\n"
                    } else {
                        b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n"
                    };
                    let _ = c.write_all(reply);
                    let _ = c.shutdown(std::net::Shutdown::Both);
                });
            }
        });
        port
    }

    fn with_creds(mut c: ProxyConfig, user: &str, pass: &str) -> ProxyConfig {
        c.credentials = Some(hollow_core::ProxyCredentials {
            username: user.into(),
            password: pass.into(),
        });
        c
    }

    /// Regression (P1-1): an unverified start only checked that the port
    /// answered, so a proxy that rejected the stored credentials launched
    /// "healthy" and every page then failed silently.
    #[test]
    fn rejected_socks5_credentials_refuse_to_start_even_unverified() {
        let m = ProxyManager::new();
        let port = socks_auth_upstream();
        let bad = with_creds(socks_config(port), "u", "wrong");
        let err = m
            .start(ProfileId::new(), &bad, &StartOptions::unverified())
            .unwrap_err();
        assert!(
            matches!(
                err,
                ProxyError::Wire(socks5::WireError::CredentialsRejected)
            ),
            "got {err}"
        );
        assert!(
            m.active_profiles().is_empty(),
            "no endpoint on a refused start"
        );

        let good = with_creds(socks_config(port), "u", "p");
        assert!(m
            .start(ProfileId::new(), &good, &StartOptions::unverified())
            .is_ok());
    }

    #[test]
    fn rejected_http_credentials_refuse_to_start_even_unverified() {
        let m = ProxyManager::new();
        let port = http_auth_upstream();
        let base = ProxyConfig::new("h", ProxyKind::Http, "127.0.0.1", port);
        let err = m
            .start(
                ProfileId::new(),
                &with_creds(base.clone(), "u", "wrong"),
                &StartOptions::unverified(),
            )
            .unwrap_err();
        assert!(err.to_string().contains("407"), "got {err}");
        assert!(m.active_profiles().is_empty());

        let err = m
            .start(ProfileId::new(), &base, &StartOptions::unverified())
            .unwrap_err();
        assert!(
            err.to_string().contains("407"),
            "missing credentials too: {err}"
        );

        assert!(m
            .start(
                ProfileId::new(),
                &with_creds(base, "u", "p"),
                &StartOptions::unverified()
            )
            .is_ok());
    }

    #[test]
    fn an_unreachable_upstream_leaves_no_endpoint() {
        let m = ProxyManager::new();
        let dead = socks_config(dead_port());
        let opts = StartOptions {
            timeout: Duration::from_millis(300),
            ..Default::default()
        };
        let err = m.start(ProfileId::new(), &dead, &opts).unwrap_err();
        assert!(matches!(err, ProxyError::Io(_)), "got {err}");
        assert!(
            m.active_profiles().is_empty(),
            "a failed start must not leave a listener"
        );
    }

    /// The single most important test in the crate. An exit in the wrong country
    /// must stop the profile: a browser that comes up anyway browses from the
    /// real address and nothing about it looks broken.
    #[test]
    fn a_wrong_country_exit_refuses_to_start_the_profile() {
        let m = ProxyManager::new();
        let mut cfg = socks_config(geo_upstream("DE", "1.2.3.4"));
        cfg.expected_country = Some("AU".into());
        let opts = StartOptions {
            timeout: Duration::from_secs(5),
            geo_url: Some("http://geo.test/json".into()),
            ..Default::default()
        };

        let err = m.start(ProfileId::new(), &cfg, &opts).unwrap_err();
        assert!(matches!(err, ProxyError::EgressMismatch(..)), "got {err}");
        assert!(
            m.active_profiles().is_empty(),
            "a profile must not be proxied through a mismatched exit"
        );
    }

    #[test]
    fn a_matching_country_starts_and_records_the_egress() {
        let m = ProxyManager::new();
        let mut cfg = socks_config(geo_upstream("AU", "1.2.3.4"));
        cfg.expected_country = Some("AU".into());
        let opts = StartOptions {
            timeout: Duration::from_secs(5),
            geo_url: Some("http://geo.test/json".into()),
            ..Default::default()
        };

        let (h, _) = m.start(ProfileId::new(), &cfg, &opts).unwrap();
        let egress = h.egress().expect("egress was verified");
        assert_eq!(egress.country.as_deref(), Some("AU"));
        assert_eq!(egress.ip, "1.2.3.4");
        assert!(m.port_for(h.profile()).is_some());
    }

    /// Replacing a live proxy must stop the old one, not strand it.
    #[test]
    fn starting_twice_replaces_rather_than_accumulates() {
        let m = ProxyManager::new();
        let p = ProfileId::new();
        let (cfg, opts) = startable();

        let (h1, _) = m.start(p, &cfg, &opts).unwrap();
        let first = h1.proxy_server_arg();

        // A second upstream on a different port, also unverified.
        let cfg2 = socks_config(live_upstream());
        let (h2, _) = m.start(p, &cfg2, &opts).unwrap();
        let second = h2.proxy_server_arg();

        assert_eq!(
            m.active_profiles().len(),
            1,
            "only one endpoint per profile"
        );
        assert_ne!(first, second, "the endpoint should have been replaced");
    }

    #[test]
    fn stopping_is_idempotent() {
        let m = ProxyManager::new();
        let p = ProfileId::new();
        let (cfg, opts) = startable();
        let (h, _) = m.start(p, &cfg, &opts).unwrap();
        assert!(m.port_for(p).is_some());
        m.stop(p);
        assert!(m.port_for(p).is_none());
        m.stop(p);
        drop(h);
    }

    /// A handle owns its endpoint: dropping it must stop the listener.
    #[test]
    fn dropping_a_handle_stops_the_endpoint() {
        let m = ProxyManager::new();
        let p = ProfileId::new();
        let (cfg, opts) = startable();
        let port = {
            let (h, _) = m.start(p, &cfg, &opts).unwrap();
            let port = m.port_for(p).unwrap();
            assert!(!h.proxy_server_arg().is_empty());
            port
        };
        assert!(m.port_for(p).is_none(), "endpoint outlived its handle");
        // And the port is free again.
        TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).unwrap();
    }

    /// The bug the generation counter exists for.
    ///
    /// `start` on a profile that already has an endpoint replaces it. The old
    /// handle outlives that replacement - a launcher that restarts a profile
    /// still holds the first one - and its `Drop` then runs. Stopping by
    /// profile id alone would take down the *new* endpoint, leaving a browser
    /// pointed at a port nothing listens on: every request fails with no
    /// visible cause and the proxy looks healthy in the registry.
    #[test]
    fn dropping_a_superseded_handle_leaves_the_successor_listening() {
        let m = ProxyManager::new();
        let p = ProfileId::new();
        let (cfg, opts) = startable();

        let (h1, _) = m.start(p, &cfg, &opts).unwrap();
        let (h2, _) = m.start(p, &cfg, &opts).unwrap();
        let live = m.port_for(p).expect("the replacement endpoint");

        drop(h1);

        assert_eq!(
            m.port_for(p),
            Some(live),
            "the superseded handle stopped its successor's endpoint"
        );
        drop(h2);
        assert!(
            m.port_for(p).is_none(),
            "the current handle must still stop"
        );
    }

    /// The same for an explicit `stop`, which shares the code path.
    #[test]
    fn stopping_a_superseded_handle_leaves_the_successor_listening() {
        let m = ProxyManager::new();
        let p = ProfileId::new();
        let (cfg, opts) = startable();

        let (h1, _) = m.start(p, &cfg, &opts).unwrap();
        let (h2, _) = m.start(p, &cfg, &opts).unwrap();
        let live = m.port_for(p).expect("the replacement endpoint");

        h1.stop();

        assert_eq!(m.port_for(p), Some(live));
        h2.stop();
        assert!(m.port_for(p).is_none());
    }

    /// One panic while the map was held must not disable the manager.
    ///
    /// `expect` on the lock would make every later call panic - so a single
    /// failed thread would take `stop` with it, and every endpoint would be
    /// stranded. The map is consistent after a panic (mutations are single
    /// inserts and removes), so the poison is cleared.
    #[test]
    fn a_poisoned_map_does_not_disable_the_manager() {
        let m = ProxyManager::new();
        let poisoner = m.clone();
        let _ = thread::spawn(move || {
            let _held = poisoner.inner.lock().unwrap();
            panic!("panic while the proxy map is held");
        })
        .join();

        let p = ProfileId::new();
        let (cfg, opts) = startable();
        let (h, _) = m
            .start(p, &cfg, &opts)
            .expect("a poisoned map must still accept an endpoint");
        assert!(m.port_for(p).is_some());
        drop(h);
        assert!(m.port_for(p).is_none(), "the manager could not stop");
    }

    #[test]
    fn two_profiles_get_different_ports() {
        let m = ProxyManager::new();
        let (cfg, opts) = startable();
        let (a, _) = m.start(ProfileId::new(), &cfg, &opts).unwrap();
        let (b, _) = m.start(ProfileId::new(), &cfg, &opts).unwrap();
        assert_ne!(a.proxy_server_arg(), b.proxy_server_arg());
        m.stop_all();
    }

    #[test]
    fn the_bound_upstream_is_reported_back() {
        let m = ProxyManager::new();
        let p = ProfileId::new();
        let (cfg, opts) = startable();
        // The handle must stay alive: dropping it stops the endpoint, which is
        // the whole point of it owning the listener.
        let (h, reported) = m.start(p, &cfg, &opts).unwrap();
        assert_eq!(reported.id, cfg.id);
        assert_eq!(m.proxy_id_for(p), Some(cfg.id));
        drop(h);
    }

    #[test]
    fn stop_all_clears_everything() {
        let m = ProxyManager::new();
        let (cfg, opts) = startable();
        let (a, _) = m.start(ProfileId::new(), &cfg, &opts).unwrap();
        let (b, _) = m.start(ProfileId::new(), &cfg, &opts).unwrap();
        assert_eq!(m.active_profiles().len(), 2);
        m.stop_all();
        assert!(m.active_profiles().is_empty());
        drop((a, b));
    }

    #[test]
    fn observe_only_records_egress_without_expectations_and_never_fails_on_geo_error() {
        let m = ProxyManager::new();
        // 1. Live mock geo server: observe_only populates egress even with no expectations set.
        let geo_port = geo_upstream("DE", "198.51.100.77");
        let cfg = socks_config(geo_port);
        assert!(Expectations::from_config(&cfg).is_empty());
        let mut opts = StartOptions::observe_only(Duration::from_secs(3));
        opts.geo_url = Some("http://geo.test/json".into());
        let p1 = ProfileId::new();
        let (h1, _) = m.start(p1, &cfg, &opts).expect("observe_only starts");
        let observed = h1.egress().expect("egress must be recorded");
        assert_eq!(observed.ip, "198.51.100.77");
        assert_eq!(observed.country.as_deref(), Some("DE"));
        h1.stop();

        // 2. Non-geo upstream (closes immediately on HTTP): observe_only still succeeds cleanly!
        let plain_port = live_upstream();
        let plain_cfg = socks_config(plain_port);
        let mut opts2 = StartOptions::observe_only(Duration::from_millis(500));
        opts2.geo_url = Some("http://127.0.0.1:1/fail".into());
        let p2 = ProfileId::new();
        let (h2, _) = m
            .start(p2, &plain_cfg, &opts2)
            .expect("geo failure in observe_only must be non-fatal");
        assert!(h2.egress().is_none());
        h2.stop();
    }
}
