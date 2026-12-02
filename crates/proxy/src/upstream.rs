//! Opening a tunnel to a destination through an upstream proxy.
//!
//! Two upstream kinds are supported, HTTP and SOCKS5. WireGuard is accepted as
//! a configuration value but cannot be dialled from here: it is a layer-3
//! tunnel, so once it is up the OS routing table already points at it and there
//! is nothing to CONNECT through. The caller is expected to have brought the
//! interface up before asking for a tunnel.
//!
//! # DNS
//!
//! When `socks_remote_dns` is set, a hostname is forwarded to the upstream
//! unresolved. That is the only correct behaviour for a proxy whose whole point
//! is that the real network does not observe the browsing: resolving locally
//! sends a DNS query naming the destination to the host's resolver, which
//! defeats it. When the flag is off we resolve here, which is only correct for
//! an upstream in the same network as the host.

use crate::error::ProxyError;
use crate::socks5::{self, TargetAddr};
use hollow_core::{ProxyConfig, ProxyKind};
use std::io::{self, Read, Write};
use std::net::{IpAddr, TcpStream};
use std::time::Duration;

/// How long to wait for the TCP connect and the handshake.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// A destination, as the caller states it.
///
/// `Host` carries the port explicitly rather than inferring it later. The port
/// arrives from the SOCKS5 client as a separate field, and a struct that only
/// held a name would have to re-derive it - which silently replaces the
/// client's port with a default and sends the connection somewhere the client
/// never asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destination {
    /// A hostname. Forwarded unresolved when the upstream should resolve it.
    Host { name: String, port: u16 },
    /// An address that is already numeric.
    Addr(std::net::SocketAddr),
}

impl Destination {
    /// A hostname destination, defaulting the port from any scheme or explicit
    /// port in `name`.
    pub fn named(name: impl Into<String>) -> Self {
        let name = name.into();
        let port = default_port(&name);
        Destination::Host {
            name: strip_port(&name),
            port,
        }
    }

    /// A hostname destination on a known port.
    pub fn host_port(name: impl Into<String>, port: u16) -> Self {
        Destination::Host {
            name: name.into(),
            port,
        }
    }

    pub fn port(&self) -> u16 {
        match self {
            Destination::Host { port, .. } => *port,
            Destination::Addr(a) => a.port(),
        }
    }

    /// The host without its port, for an `authority` or a SOCKS5 name.
    ///
    /// Stripping the port matters for HTTP CONNECT: `example.com:9000:443` is
    /// not a valid authority, so the upstream would reject it - or, worse,
    /// interpret the first `host:port` as something else entirely.
    pub fn host(&self) -> String {
        match self {
            Destination::Host { name, .. } => name.clone(),
            Destination::Addr(a) => a.ip().to_string(),
        }
    }

    /// Bracketed `host:port` authority suitable for HTTP `CONNECT` and `Host` headers.
    pub fn authority(&self) -> String {
        match self {
            Destination::Host { name, port } => {
                if name.contains(':') && !name.starts_with('[') {
                    format!("[{name}]:{port}")
                } else {
                    format!("{name}:{port}")
                }
            }
            Destination::Addr(std::net::SocketAddr::V6(v6)) => {
                format!("[{}]:{}", v6.ip(), v6.port())
            }
            Destination::Addr(std::net::SocketAddr::V4(v4)) => {
                format!("{}:{}", v4.ip(), v4.port())
            }
        }
    }

    /// Why this destination is on the host's own network, if it is.
    ///
    /// The local endpoint refuses these, and that is what makes "proxied" mean
    /// something: without it a page can ask for `127.0.0.1` or `localhost` and
    /// have the *upstream* dial it - which reaches the host's own services
    /// through the thing that is supposed to be isolating them, and on some
    /// upstreams reaches a loopback interface on the proxy's machine, which is a
    /// different network entirely and not the one the profile chose.
    ///
    /// Classification is on the address as the *client stated it*. A hostname
    /// the upstream resolves to loopback is deliberately not caught here - the
    /// upstream does the resolution, so the name is by definition not ours to
    /// judge (see the module docs on remote DNS).
    ///
    /// The classification is of *this machine's* network neighbourhood, and a
    /// proxy is exactly the case where that is the conservative side to err on:
    /// a profile whose traffic never leaves the host has no business claiming to
    /// be in another country.
    pub fn host_network_reason(&self) -> Option<&'static str> {
        match self {
            Destination::Host { name, .. } => {
                // A trailing dot is the absolute form of the same name, and
                // `LOCALHOST` is the same name in another case; neither
                // spelling is a different host.
                let name = name.trim_end_matches('.').to_ascii_lowercase();
                if name == "localhost" || name.ends_with(".localhost") {
                    Some("the name is loopback")
                } else {
                    None
                }
            }
            Destination::Addr(a) => host_network_ip(a.ip()),
        }
    }
}

/// Why `ip` is on the host's own network, if it is.
///
/// An IPv4-mapped IPv6 address is unwrapped first. `::ffff:127.0.0.1` is the
/// same socket as `127.0.0.1`, so classifying it as IPv6 would let the mapped
/// spelling through the check that refuses the plain one.
fn host_network_ip(ip: IpAddr) -> Option<&'static str> {
    let ip = match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
        v4 => v4,
    };
    match ip {
        IpAddr::V4(a) if a.is_loopback() => Some("the address is loopback"),
        IpAddr::V4(a) if a.octets()[0] == 0 => Some("the address is unspecified"),
        IpAddr::V4(a) if a.is_link_local() => Some("the address is link-local"),
        IpAddr::V4(a) if a.is_broadcast() => Some("the address is broadcast"),
        IpAddr::V4(a) if a.is_multicast() => Some("the address is multicast"),
        IpAddr::V6(a) if a.is_loopback() => Some("the address is loopback"),
        IpAddr::V6(a) if a.is_unspecified() => Some("the address is unspecified"),
        IpAddr::V6(a) if a.is_unicast_link_local() => Some("the address is link-local"),
        IpAddr::V6(a) if a.is_multicast() => Some("the address is multicast"),
        _ => None,
    }
}

/// Removes any scheme, path, and explicit port from a host string.
///
/// A bracketed IPv6 literal is unwrapped rather than split, since splitting on
/// the last colon would treat the tail of the address as a port.
fn strip_port(h: &str) -> String {
    let h = h
        .strip_prefix("https://")
        .or_else(|| h.strip_prefix("http://"))
        .unwrap_or(h);
    // Drop any path before looking for a port, so a URL-shaped input does not
    // make the digits after the colon look non-numeric.
    let h = match h.find('/') {
        Some(i) => &h[..i],
        None => h,
    };
    if let Some(rest) = h.strip_prefix('[') {
        if let Some((inside, _)) = rest.split_once(']') {
            return inside.to_string();
        }
        return h.to_string();
    }
    if let Some((head, p)) = h.rsplit_once(':') {
        if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) {
            return head.to_string();
        }
    }
    h.to_string()
}

/// Port to assume for a bare hostname.
///
/// Only schemes that carry an explicit port (`https:8443`) are recognised. For
/// a name with no dots the assumption does not matter, and for one with dots
/// we would be guessing, so this deliberately does not strip a leading digit
/// run - `8080.example.com` is a hostname, not a host and a port.
fn default_port(host: &str) -> u16 {
    if let Some(rest) = host.strip_prefix("https://") {
        return port_of(rest).unwrap_or(443);
    }
    if let Some(rest) = host.strip_prefix("http://") {
        return port_of(rest).unwrap_or(80);
    }
    if host.starts_with('[') {
        if let Some((_, after)) = host.split_once("]:") {
            let p = after.split('/').next().unwrap_or(after);
            if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) {
                if let Ok(n) = p.parse::<u16>() {
                    return n;
                }
            }
        }
        return 443;
    }
    if let Some((_, p)) = host.rsplit_once(':') {
        if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(n) = p.parse::<u16>() {
                return n;
            }
        }
    }
    443
}

fn port_of(rest: &str) -> Option<u16> {
    let (hostport, _) = rest.split_once('/').unwrap_or((rest, ""));
    if hostport.starts_with('[') {
        let (_, p) = hostport.split_once("]:")?;
        if p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        return p.parse().ok();
    }
    let (_, p) = hostport.rsplit_once(':')?;
    if p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    p.parse().ok()
}

/// Dials `upstream` and establishes a tunnel to `dest`.
///
/// Returns the stream positioned at the first byte of tunnelled payload. For
/// both supported kinds that means the handshake has completed and consumed;
/// whatever the caller does next is opaque relay.
pub fn open_tunnel(
    upstream: &ProxyConfig,
    dest: &Destination,
    timeout: Duration,
) -> Result<TcpStream, ProxyError> {
    match upstream.kind {
        ProxyKind::Http => connect_http(upstream, dest, timeout),
        ProxyKind::Socks5 => connect_socks5(upstream, dest, timeout),
        ProxyKind::WireGuard => Err(ProxyError::InvalidUpstream(
            upstream.id,
            "wireguard is a layer-3 tunnel; bring the interface up instead of \
             dialing it"
                .into(),
        )),
    }
}

/// Confirms the upstream is reachable, without tunnelling anything.
///
/// This is the cheap pre-flight for a start: a TCP connect to the upstream's
/// own port catches a dead or wrong host before a browser is launched, for the
/// cost of one round trip. It proves reachability and nothing more - whether the
/// exit is in the right country is [`crate::geo`]'s job.
///
/// Worth doing even when geo verification is skipped, because a profile that
/// starts against an unreachable proxy looks healthy and then fails every single
/// request, which is much harder to diagnose than a start that refuses.
pub fn probe(upstream: &ProxyConfig, timeout: Duration) -> Result<(), ProxyError> {
    // Dropped immediately: the point is the connect, not the stream.
    drop(dial(upstream, timeout)?);
    Ok(())
}

/// Where an HTTP upstream is asked to `CONNECT` during [`probe_auth`]. Only the
/// status line is read: a 407 means the credentials were refused, anything else
/// means they were accepted (whether the destination itself was reachable is
/// not what this check is about).
const AUTH_PROBE_AUTHORITY: &str = "example.com:443";

/// Confirms the upstream accepts this config's credentials, without relaying.
///
/// [`probe`] proves only that the port answers. A proxy that rejects the
/// stored username and password passes it, the profile launches "healthy",
/// and then every page fails with a generic connection error. This runs the
/// real handshake instead: SOCKS5 greeting plus RFC 1929 auth (no CONNECT is
/// sent), or an HTTP `CONNECT` whose status is checked for 407.
pub fn probe_auth(upstream: &ProxyConfig, timeout: Duration) -> Result<(), ProxyError> {
    match upstream.kind {
        ProxyKind::Socks5 => {
            let mut s = dial(upstream, timeout)?;
            socks5_negotiate(upstream, &mut s)?;
            let _ = s.shutdown(std::net::Shutdown::Both);
            Ok(())
        }
        ProxyKind::Http => {
            let mut s = dial(upstream, timeout)?;
            let mut req = format!(
                "CONNECT {AUTH_PROBE_AUTHORITY} HTTP/1.1\r\nHost: {AUTH_PROBE_AUTHORITY}\r\n"
            );
            if let Some(c) = &upstream.credentials {
                req.push_str(&format!(
                    "Proxy-Authorization: Basic {}\r\n",
                    base64(format!("{}:{}", c.username, c.password).as_bytes())
                ));
            }
            req.push_str("\r\n");
            s.write_all(req.as_bytes())?;
            let head = read_connect_headers(&mut s)?;
            let _ = s.shutdown(std::net::Shutdown::Both);
            let status = head.lines().next().unwrap_or_default().trim_end();
            if status.split_whitespace().nth(1) == Some("407") {
                return Err(ProxyError::InvalidUpstream(
                    upstream.id,
                    format!("CONNECT rejected: {status}"),
                ));
            }
            Ok(())
        }
        ProxyKind::WireGuard => Ok(()),
    }
}

fn dial(upstream: &ProxyConfig, timeout: Duration) -> Result<TcpStream, ProxyError> {
    use std::net::ToSocketAddrs;
    let addrs = (upstream.host.as_str(), upstream.port)
        .to_socket_addrs()
        .map_err(|e| ProxyError::Io(io::Error::new(io::ErrorKind::NotFound, e)))?;
    let mut last: Option<io::Error> = None;
    for a in addrs {
        match TcpStream::connect_timeout(&a, timeout) {
            Ok(s) => {
                let _ = s.set_nodelay(true);
                s.set_read_timeout(Some(timeout))?;
                s.set_write_timeout(Some(timeout))?;
                return Ok(s);
            }
            Err(e) => last = Some(e),
        }
    }
    Err(ProxyError::Io(last.unwrap_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "no addresses for upstream host")
    })))
}

/// Maximum size of an HTTP `CONNECT` response header block.
const MAX_CONNECT_HEADER_BYTES: usize = 16 * 1024;

/// Reads an HTTP response header block unbuffered (byte-by-byte) up to
/// `\r\n\r\n` or `\n\n` so zero post-header tunnel bytes are ever consumed into
/// a discarded read-ahead buffer.
fn read_connect_headers(s: &mut TcpStream) -> io::Result<String> {
    let mut raw = Vec::with_capacity(256);
    let mut byte = [0u8; 1];
    loop {
        let n = s.read(&mut byte)?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "upstream closed during CONNECT",
            ));
        }
        raw.push(byte[0]);
        if raw.ends_with(b"\r\n\r\n") || raw.ends_with(b"\n\n") {
            break;
        }
        if raw.len() >= MAX_CONNECT_HEADER_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "CONNECT response headers exceeded 16 KiB limit",
            ));
        }
    }
    Ok(String::from_utf8_lossy(&raw).into_owned())
}

/// HTTP CONNECT, with `Proxy-Authorization` when credentials are configured.
fn connect_http(
    upstream: &ProxyConfig,
    dest: &Destination,
    timeout: Duration,
) -> Result<TcpStream, ProxyError> {
    let mut s = dial(upstream, timeout)?;
    let authority = dest.authority();

    let mut req = format!(
        "CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\nProxy-Connection: keep-alive\r\n"
    );
    if let Some(c) = &upstream.credentials {
        // Basic auth is the only scheme these upstreams implement, and the
        // credentials are already base64 - not encryption. This hop is only
        // safe because the local listener is loopback-bound.
        req.push_str(&format!(
            "Proxy-Authorization: Basic {}\r\n",
            base64(format!("{}:{}", c.username, c.password).as_bytes())
        ));
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes())?;

    let head = read_connect_headers(&mut s)?;
    let status = head.lines().next().unwrap_or_default().trim_end();
    let ok = status
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse::<u16>().ok())
        .map(|c| (200..300).contains(&c))
        .unwrap_or(false);
    if !ok {
        return Err(ProxyError::InvalidUpstream(
            upstream.id,
            format!("CONNECT rejected: {status}"),
        ));
    }

    Ok(s)
}

/// SOCKS5, with username/password auth when the upstream asks for it.
fn connect_socks5(
    upstream: &ProxyConfig,
    dest: &Destination,
    timeout: Duration,
) -> Result<TcpStream, ProxyError> {
    let mut s = dial(upstream, timeout)?;
    socks5_negotiate(upstream, &mut s)?;

    // Remote DNS means forwarding the name. Otherwise resolve here, which is
    // only correct when the upstream shares the host's network.
    let (target, port) = match dest {
        Destination::Addr(a) => (addr_to_target(a.ip()), a.port()),
        Destination::Host { name, port } => {
            if upstream.socks_remote_dns {
                (TargetAddr::Domain(name.clone()), *port)
            } else {
                use std::net::ToSocketAddrs;
                let resolved = (name.as_str(), *port)
                    .to_socket_addrs()
                    .map_err(|e| ProxyError::Io(io::Error::new(io::ErrorKind::NotFound, e)))?;
                let first = resolved.into_iter().next().ok_or_else(|| {
                    ProxyError::Io(io::Error::new(
                        io::ErrorKind::NotFound,
                        format!("{name} did not resolve"),
                    ))
                })?;
                if let Some(reason) = host_network_ip(first.ip()) {
                    return Err(ProxyError::DestinationRefused {
                        destination: format!("{name}:{port} -> {}", first.ip()),
                        reason,
                    });
                }
                (addr_to_target(first.ip()), *port)
            }
        }
    };

    socks5::write_connect(&mut s, &target, port)?;
    let rep = socks5::read_reply(&mut s).map_err(|e| match e {
        socks5::WireError::Truncated => ProxyError::Wire(socks5::WireError::ConnectClosed),
        other => ProxyError::Wire(other),
    })?;
    if rep != socks5::REP_SUCCEEDED {
        return Err(ProxyError::Wire(socks5::WireError::Refused(rep)));
    }
    Ok(s)
}

/// Secondary diagnosis when a SOCKS5 endpoint closes the socket with EOF
/// during the initial greeting (instead of sending `0x05 0xFF` or an HTTP 400).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Socks5GreetingEofHint {
    /// The server closed on a no-auth greeting (`0x05 0x01 0x00`), but replied
    /// `0x05 0x02` when offered username/password auth.
    RequiresUserPass,
    /// The server closed on binary SOCKS5 bytes, but answered an HTTP `CONNECT`
    /// request with an `HTTP/` status line.
    SpeaksHttpConnect,
}

/// Probes why a SOCKS5 endpoint dropped the TCP stream during the greeting.
///
/// Best-effort diagnostic used only by [`crate::probe::test_proxy`]; never
/// fails the caller if the extra check itself times out or closes.
pub(crate) fn diagnose_socks5_greeting_eof(
    upstream: &ProxyConfig,
    timeout: Duration,
) -> Option<Socks5GreetingEofHint> {
    let probe_timeout = timeout.min(Duration::from_secs(4));

    if upstream.credentials.is_none() {
        if let Ok(mut s) = dial(upstream, probe_timeout) {
            if socks5::write_greeting(&mut s, &[socks5::METHOD_USERPASS]).is_ok()
                && matches!(socks5::read_method(&mut s), Ok(socks5::METHOD_USERPASS))
            {
                let _ = s.shutdown(std::net::Shutdown::Both);
                return Some(Socks5GreetingEofHint::RequiresUserPass);
            }
        }
    }

    if let Ok(mut s) = dial(upstream, probe_timeout) {
        let req = format!(
            "CONNECT {AUTH_PROBE_AUTHORITY} HTTP/1.1\r\nHost: {AUTH_PROBE_AUTHORITY}\r\n\r\n"
        );
        if s.write_all(req.as_bytes()).is_ok() {
            let mut prefix = [0u8; 5];
            if s.read_exact(&mut prefix).is_ok() && &prefix == b"HTTP/" {
                let _ = s.shutdown(std::net::Shutdown::Both);
                return Some(Socks5GreetingEofHint::SpeaksHttpConnect);
            }
        }
    }

    None
}

/// SOCKS5 greeting and, when the upstream asks for it, username/password auth.
fn socks5_negotiate(upstream: &ProxyConfig, s: &mut TcpStream) -> Result<(), ProxyError> {
    // Offer user/pass only when we have credentials. Offering a method we
    // cannot satisfy would let the upstream pick it and then fail confusingly.
    let offered: Vec<u8> = match &upstream.credentials {
        Some(_) => vec![socks5::METHOD_USERPASS, socks5::METHOD_NONE],
        None => vec![socks5::METHOD_NONE],
    };
    socks5::write_greeting(s, &offered)?;
    let method = socks5::read_method(s)?;
    if method == socks5::METHOD_NONE_ACCEPTABLE {
        return Err(ProxyError::InvalidUpstream(
            upstream.id,
            "no acceptable authentication method".into(),
        ));
    }
    if method == socks5::METHOD_USERPASS {
        let c = upstream.credentials.as_ref().ok_or_else(|| {
            ProxyError::InvalidUpstream(
                upstream.id,
                "upstream demanded credentials but none are configured".into(),
            )
        })?;
        socks5::write_auth(s, &c.username, &c.password)?;
        match socks5::read_auth(s) {
            Ok(true) => {}
            Ok(false) => return Err(ProxyError::Wire(socks5::WireError::CredentialsRejected)),
            Err(socks5::WireError::Truncated) => {
                // Many SOCKS5 servers close the TCP connection immediately on
                // invalid credentials (or IP-allowlist mismatch) rather than
                // returning an RFC 1929 [0x01, 0x01] failure frame.
                return Err(ProxyError::Wire(socks5::WireError::AuthClosed));
            }
            Err(e) => return Err(ProxyError::Wire(e)),
        }
    } else if method != socks5::METHOD_NONE {
        return Err(ProxyError::InvalidUpstream(
            upstream.id,
            format!("upstream chose unknown method {method:#04x}"),
        ));
    }

    Ok(())
}

fn addr_to_target(ip: std::net::IpAddr) -> TargetAddr {
    match ip {
        std::net::IpAddr::V4(a) => TargetAddr::V4(a),
        std::net::IpAddr::V6(a) => TargetAddr::V6(a),
    }
}

/// Standard base64 with padding. Small enough to inline, and used only for the
/// Basic auth header that every HTTP proxy upstream understands.
fn base64(input: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(A[(n >> 18) as usize & 63] as char);
        out.push(A[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            A[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            A[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;

    /// The classification the local endpoint refuses on, as a pure function.
    ///
    /// Kept separate from the endpoint's test so the *set* of refused
    /// destinations can be read at a glance: a check that missed one spelling
    /// would still pass an endpoint test that only tried `127.0.0.1`.
    #[test]
    fn host_network_destinations_are_recognised() {
        let refused = [
            ("127.0.0.1", "v4 loopback"),
            ("127.1.2.3", "the rest of 127.0.0.0/8"),
            ("0.0.0.0", "the unspecified address"),
            ("0.0.0.1", "the rest of 0.0.0.0/8"),
            ("169.254.1.1", "v4 link-local"),
            ("255.255.255.255", "broadcast"),
            ("224.0.0.1", "v4 multicast"),
            ("::1", "v6 loopback"),
            ("::", "the v6 unspecified address"),
            ("fe80::1", "v6 link-local"),
            ("ff02::1", "v6 multicast"),
            ("::ffff:127.0.0.1", "the mapped form of v4 loopback"),
            ("::ffff:0.0.0.1", "the mapped form of 0.0.0.0/8"),
            ("::ffff:169.254.1.1", "the mapped form of v4 link-local"),
        ];
        for (ip, label) in refused {
            let dest = Destination::Addr(SocketAddr::new(ip.parse().unwrap(), 443));
            assert!(
                dest.host_network_reason().is_some(),
                "{label} ({ip}) must be refused"
            );
        }

        for (name, label) in [
            ("localhost", "the name localhost"),
            ("LocalHost", "a differently-cased localhost"),
            ("localhost.", "an absolute localhost"),
            ("api.localhost", "a .localhost subdomain"),
        ] {
            assert!(
                Destination::host_port(name, 443)
                    .host_network_reason()
                    .is_some(),
                "{label} must be refused"
            );
        }

        assert_eq!(
            Destination::Addr(SocketAddr::new("0.0.0.1".parse().unwrap(), 80))
                .host_network_reason(),
            Some("the address is unspecified")
        );
    }

    /// The other half: public destinations must be proxyable, or the check has
    /// turned a proxy into an outage.
    #[test]
    fn public_destinations_are_not_refused() {
        for ip in ["1.1.1.1", "8.8.8.8", "2606:4700:4700::1111", "10.0.0.1"] {
            let dest = Destination::Addr(SocketAddr::new(ip.parse().unwrap(), 443));
            assert_eq!(
                dest.host_network_reason(),
                None,
                "{ip} must be proxyable (a private address is still not the host's)"
            );
        }
        for name in [
            "example.com",
            "localhost.example.com",
            "notlocalhost",
            "127.0.0.1.example.com",
        ] {
            assert_eq!(
                Destination::host_port(name, 443).host_network_reason(),
                None,
                "{name} must be proxyable: the upstream resolves it, so its \
                 neighbourhood is the upstream's to judge"
            );
        }
    }

    /// A hostname is only refused when the *name* is loopback. A name that
    /// merely contains it, or that the upstream would resolve to loopback, is
    /// the upstream's business - the audit trail has to show we asked for it.
    #[test]
    fn a_name_is_judged_by_its_suffix_not_by_containment() {
        assert!(Destination::host_port("localhost.localhost", 80)
            .host_network_reason()
            .is_some());
        assert_eq!(
            Destination::host_port("mylocalhost", 80).host_network_reason(),
            None
        );
    }

    #[test]
    fn base64_matches_rfc4648_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn base64_handles_the_full_alphabet() {
        // Exercises every symbol including '+' and '/', which a naive
        // implementation gets wrong.
        let raw: Vec<u8> = (0u8..=255).collect();
        let encoded = base64(&raw);
        assert!(encoded
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '='));
        assert_eq!(encoded.len(), raw.len().div_ceil(3) * 4);
    }

    #[test]
    fn credentials_encode_to_the_expected_header() {
        let c = base64(b"user:hunter2");
        assert_eq!(c, "dXNlcjpodW50ZXIy");
    }

    #[test]
    fn a_bare_hostname_defaults_to_https() {
        assert_eq!(default_port("example.com"), 443);
    }

    #[test]
    fn an_explicit_port_is_honoured() {
        assert_eq!(default_port("example.com:8080"), 8080);
    }

    #[test]
    fn schemes_carry_their_default_port() {
        assert_eq!(default_port("https://example.com"), 443);
        assert_eq!(default_port("http://example.com"), 80);
        assert_eq!(default_port("https://example.com:8443/x"), 8443);
    }

    /// `8080.example.com` is a hostname, not a host and a port. Splitting on
    /// the last colon is what makes this safe, since there is no colon at all.
    #[test]
    fn a_hostname_starting_with_digits_is_not_mistaken_for_a_port() {
        assert_eq!(default_port("8080.example.com"), 443);
    }

    #[test]
    fn bracketed_ipv6_ports_and_authorities_are_formatted_correctly() {
        assert_eq!(default_port("[::1]:8080"), 8080);
        assert_eq!(default_port("[::1]"), 443);
        assert_eq!(default_port("https://[::1]:8443/x"), 8443);
        let d = Destination::Addr(
            "2606:4700::1111:443"
                .parse::<SocketAddr>()
                .unwrap_or_else(|_| "[2606:4700::1111]:443".parse().unwrap()),
        );
        assert_eq!(d.authority(), "[2606:4700::1111]:443");
    }

    #[test]
    fn wireguard_is_refused_with_an_explanation() {
        let up = ProxyConfig::new("wg", ProxyKind::WireGuard, "10.0.0.1", 51820);
        let err =
            open_tunnel(&up, &Destination::named("example.com"), CONNECT_TIMEOUT).unwrap_err();
        assert!(matches!(err, ProxyError::InvalidUpstream(..)));
        assert!(
            err.to_string().contains("layer-3"),
            "the error should say why: {err}"
        );
    }

    #[test]
    fn an_unresolvable_upstream_host_is_an_io_error() {
        let up = ProxyConfig::new("dead", ProxyKind::Socks5, "no-such-host.invalid", 1080);
        let err = open_tunnel(
            &up,
            &Destination::named("example.com"),
            Duration::from_millis(500),
        )
        .unwrap_err();
        assert!(matches!(err, ProxyError::Io(_)), "got {err}");
    }

    #[test]
    fn destination_reports_host_and_port() {
        let a = Destination::Addr("1.2.3.4:8443".parse().unwrap());
        assert_eq!(a.host(), "1.2.3.4");
        assert_eq!(a.port(), 8443);

        let h = Destination::named("example.com:9000");
        assert_eq!(h.host(), "example.com");
        assert_eq!(h.port(), 9000);
    }

    /// The port must be stripped before the name reaches the wire, or the
    /// upstream receives a name that is not a hostname.
    #[test]
    fn a_scheme_and_port_are_stripped_from_the_authority() {
        assert_eq!(strip_port("https://example.com:8443/x"), "example.com");
        assert_eq!(strip_port("example.com:9000"), "example.com");
        assert_eq!(strip_port("example.com"), "example.com");
        assert_eq!(strip_port("8080.example.com"), "8080.example.com");
    }

    #[test]
    fn a_bracketed_ipv6_literal_is_unwrapped_not_split() {
        assert_eq!(strip_port("[::1]:8080"), "::1");
        assert_eq!(strip_port("[::1]"), "::1");
    }
}
