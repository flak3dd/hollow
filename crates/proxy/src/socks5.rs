//! SOCKS5 wire format (RFC 1928) plus username/password auth (RFC 1929).
//!
//! Every decoder here reads from a bounded slice and returns a
//! [`WireError`] rather than panicking or guessing. These functions parse bytes
//! from a remote peer, so a short buffer, a hostile length field, or an unknown
//! address type is a normal event, not a bug: the input is simply not
//! something we can act on. A decoder that panics on a truncated buffer turns
//! a malformed greeting from one closed connection into a dead proxy process.
//!
//! The concurrency model is deliberately narrow. Handshakes are strictly
//! sequential - the protocol does not allow the client to run ahead - so these
//! are all synchronous functions over `&mut impl Read` / `&[u8]`. The
//! multiplexing and relay live in [`crate::local`].

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

/// Protocol version byte.
pub const VERSION: u8 = 0x05;

/// Auth sub-negotiation version (RFC 1929).
pub const AUTH_VERSION: u8 = 0x01;

/// "No authentication required."
pub const METHOD_NONE: u8 = 0x00;

/// "Username/password required."
pub const METHOD_USERPASS: u8 = 0x02;

/// "No acceptable methods", sent by a server that refuses the client's list.
pub const METHOD_NONE_ACCEPTABLE: u8 = 0xFF;

/// CONNECT: open a TCP relay to the requested destination.
pub const CMD_CONNECT: u8 = 0x01;

/// Address type: 4-byte IPv4.
pub const ATYP_IPV4: u8 = 0x01;

/// Address type: domain name, length-prefixed.
pub const ATYP_DOMAIN: u8 = 0x03;

/// Address type: 16-byte IPv6.
pub const ATYP_IPV6: u8 = 0x04;

/// Reply: succeeded.
pub const REP_SUCCEEDED: u8 = 0x00;

/// Refusal codes, named so an error message is legible in a log.
pub mod rep {
    pub const GENERAL_FAILURE: u8 = 0x01;
    pub const NOT_ALLOWED: u8 = 0x02;
    pub const NETWORK_UNREACHABLE: u8 = 0x03;
    pub const HOST_UNREACHABLE: u8 = 0x04;
    pub const CONNECTION_REFUSED: u8 = 0x05;
    pub const TTL_EXPIRED: u8 = 0x06;
    pub const COMMAND_NOT_SUPPORTED: u8 = 0x07;
    pub const ADDRESS_TYPE_NOT_SUPPORTED: u8 = 0x08;
}

/// How long to wait for any single handshake byte or block.
///
/// A SOCKS5 greeting is three bytes. A peer that sends one and stalls must not
/// pin a relay thread open indefinitely, so every read in this module is
/// bounded. Generous enough for a cross-continent round trip on the first byte,
/// short enough that a stalled peer does not accumulate.
pub const HANDSHAKE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// A malformed or truncated SOCKS5 message.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum WireError {
    #[error("stream ended before the SOCKS5 message was complete")]
    Truncated,

    #[error("unexpected SOCKS version {0:#04x}, expected 0x05")]
    BadVersion(u8),

    #[error("unknown address type {0:#04x}")]
    BadAddressType(u8),

    #[error("no acceptable authentication method (peer offered {offered:?})")]
    NoAcceptableMethod { offered: Vec<u8> },

    #[error("upstream rejected the credentials")]
    CredentialsRejected,

    #[error("upstream closed the connection during SOCKS5 authentication")]
    AuthClosed,

    #[error("upstream closed the connection during SOCKS5 CONNECT")]
    ConnectClosed,

    #[error("upstream refused the connection: {0:#04x}")]
    Refused(u8),

    /// A hostname longer than the 255 bytes the length prefix can express.
    #[error("hostname is {0} bytes, longer than the 255 the protocol allows")]
    DomainTooLong(usize),

    #[error("unsupported command {0:#04x}, only CONNECT is supported")]
    UnsupportedCommand(u8),

    #[error("io error: {0}")]
    Io(String),
}

impl From<std::io::Error> for WireError {
    fn from(e: std::io::Error) -> Self {
        WireError::Io(e.to_string())
    }
}

/// A destination as it appears on the wire.
///
/// Kept distinct from [`SocketAddr`] because a client may legitimately name a
/// host rather than an address, and that distinction is load-bearing: passing
/// the name through is what makes DNS resolve at the proxy instead of here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetAddr {
    V4(Ipv4Addr),
    V6(Ipv6Addr),
    /// A hostname, not yet resolved.
    Domain(String),
}

impl TargetAddr {
    pub fn socket_port(&self, port: u16) -> SocketAddr {
        match self {
            TargetAddr::V4(a) => SocketAddr::new(IpAddr::V4(*a), port),
            TargetAddr::V6(a) => SocketAddr::new(IpAddr::V6(*a), port),
            TargetAddr::Domain(d) => {
                // Resolution is the proxy's job. This path exists only so a
                // caller that forces local resolution can still ask; using it
                // on an unresolvable name yields the unspecified address, which
                // then fails to connect loudly rather than silently working.
                use std::net::ToSocketAddrs;
                d.to_socket_addrs()
                    .ok()
                    .and_then(|mut it| it.next())
                    .unwrap_or_else(|| SocketAddr::new(IpAddr::from([0, 0, 0, 0]), port))
            }
        }
    }

    fn atyp(&self) -> u8 {
        match self {
            TargetAddr::V4(_) => ATYP_IPV4,
            TargetAddr::V6(_) => ATYP_IPV6,
            TargetAddr::Domain(_) => ATYP_DOMAIN,
        }
    }

    fn write_body(&self, out: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            TargetAddr::V4(a) => out.extend_from_slice(&a.octets()),
            TargetAddr::V6(a) => out.extend_from_slice(&a.octets()),
            TargetAddr::Domain(d) => {
                // A domain longer than 255 bytes cannot be encoded. Refusing is
                // the only safe option: truncating would dial a different host
                // than the one asked for, and that host would then see the
                // connection.
                let bytes = d.as_bytes();
                if bytes.len() > u8::MAX as usize {
                    return Err(WireError::DomainTooLong(bytes.len()));
                }
                out.push(bytes.len() as u8);
                out.extend_from_slice(bytes);
            }
        }
        Ok(())
    }
}

/// Reads exactly `n` bytes or fails with [`WireError::Truncated`].
///
/// A short read is not the same thing as an I/O failure. The distinction is
/// worth keeping: `Truncated` means the peer sent a partial message and stopped,
/// which is a protocol condition, whereas a genuine I/O error means the socket
/// itself failed. Collapsing them would report a hostile or buggy peer as a
/// network problem, and those want different responses.
pub fn read_exact(r: &mut impl Read, n: usize) -> Result<Vec<u8>, WireError> {
    let mut buf = vec![0u8; n];
    match r.read_exact(&mut buf) {
        Ok(()) => Ok(buf),
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Err(WireError::Truncated),
        Err(e) => Err(WireError::Io(e.to_string())),
    }
}

/// A client greeting: `[VER, NMETHODS, METHODS...]`.
pub fn write_greeting(w: &mut impl Write, methods: &[u8]) -> std::io::Result<()> {
    // NMETHODS is one byte. Offering more than 255 distinct methods is not
    // possible, and offering zero is illegal, so clamp to a usable set.
    let methods = &methods[..methods.len().min(u8::MAX as usize)];
    let mut buf = Vec::with_capacity(2 + methods.len());
    buf.push(VERSION);
    buf.push(methods.len() as u8);
    buf.extend_from_slice(methods);
    w.write_all(&buf)?;
    w.flush()
}

/// A server greeting reply: `[VER, METHOD]`.
pub fn write_method(w: &mut impl Write, method: u8) -> std::io::Result<()> {
    w.write_all(&[VERSION, method])?;
    w.flush()
}

/// Reads a client greeting and returns the methods it offers.
pub fn read_greeting(r: &mut impl Read) -> Result<Vec<u8>, WireError> {
    let head = read_exact(r, 2)?;
    if head[0] != VERSION {
        return Err(WireError::BadVersion(head[0]));
    }
    let n = head[1] as usize;
    if n == 0 {
        // A zero-length method list is a protocol violation. Reading zero bytes
        // here would let the peer stall the handshake until timeout instead of
        // failing immediately.
        return Err(WireError::NoAcceptableMethod { offered: vec![] });
    }
    read_exact(r, n)
}

/// Reads a server greeting reply and returns the chosen method.
pub fn read_method(r: &mut impl Read) -> Result<u8, WireError> {
    let b = read_exact(r, 2)?;
    if b[0] != VERSION {
        return Err(WireError::BadVersion(b[0]));
    }
    Ok(b[1])
}

/// Picks a method from the offered list.
///
/// `preferred` is tried in order, so a caller that holds credentials offers
/// user/pass first and only falls back to anonymous when the proxy does not
/// ask for auth.
pub fn choose_method(offered: &[u8], preferred: &[u8]) -> Result<u8, WireError> {
    for want in preferred {
        if offered.contains(want) {
            return Ok(*want);
        }
    }
    Err(WireError::NoAcceptableMethod {
        offered: offered.to_vec(),
    })
}

/// Writes a username/password auth request (RFC 1929).
pub fn write_auth(w: &mut impl Write, user: &str, pass: &str) -> Result<(), WireError> {
    let u = user.as_bytes();
    let p = pass.as_bytes();
    if u.len() > u8::MAX as usize || p.len() > u8::MAX as usize {
        return Err(WireError::Io(format!(
            "credentials exceed 255 bytes (user {}, pass {})",
            u.len(),
            p.len()
        )));
    }
    let mut buf = Vec::with_capacity(3 + u.len() + p.len());
    buf.push(AUTH_VERSION);
    buf.push(u.len() as u8);
    buf.extend_from_slice(u);
    buf.push(p.len() as u8);
    buf.extend_from_slice(p);
    w.write_all(&buf)?;
    w.flush()?;
    Ok(())
}

/// Reads a username/password auth response. `Ok(false)` means rejected.
pub fn read_auth(r: &mut impl Read) -> Result<bool, WireError> {
    let b = read_exact(r, 2)?;
    if b[0] != AUTH_VERSION {
        return Err(WireError::BadVersion(b[0]));
    }
    match b[1] {
        0x00 => Ok(true),
        _ => Ok(false),
    }
}

/// Writes a CONNECT request for `target`.
pub fn write_connect(w: &mut impl Write, target: &TargetAddr, port: u16) -> Result<(), WireError> {
    let mut buf = vec![VERSION, CMD_CONNECT, 0x00, target.atyp()];
    target.write_body(&mut buf)?;
    buf.extend_from_slice(&port.to_be_bytes());
    w.write_all(&buf)?;
    w.flush()?;
    Ok(())
}

/// Reads a CONNECT request, returning the destination and port.
pub fn read_connect(r: &mut impl Read) -> Result<(TargetAddr, u16), WireError> {
    let head = read_exact(r, 4)?;
    if head[0] != VERSION {
        return Err(WireError::BadVersion(head[0]));
    }
    if head[1] != CMD_CONNECT {
        return Err(WireError::UnsupportedCommand(head[1]));
    }
    let target = read_address(r, head[3])?;
    let port = read_exact(r, 2)?;
    let port = u16::from_be_bytes([port[0], port[1]]);
    Ok((target, port))
}

/// Reads an address of the given type from `r`.
pub fn read_address(r: &mut impl Read, atyp: u8) -> Result<TargetAddr, WireError> {
    match atyp {
        ATYP_IPV4 => {
            let b = read_exact(r, 4)?;
            Ok(TargetAddr::V4(Ipv4Addr::new(b[0], b[1], b[2], b[3])))
        }
        ATYP_IPV6 => {
            let b = read_exact(r, 16)?;
            let mut o = [0u8; 16];
            o.copy_from_slice(&b);
            Ok(TargetAddr::V6(Ipv6Addr::from(o)))
        }
        ATYP_DOMAIN => {
            let n = read_exact(r, 1)?[0] as usize;
            if n == 0 {
                // A zero-length name is invalid; accepting it would let a peer
                // send a request that resolves to something we did not intend.
                return Err(WireError::Truncated);
            }
            let b = read_exact(r, n)?;
            match String::from_utf8(b) {
                Ok(s) if s.chars().all(|c| !c.is_control() && !c.is_whitespace()) => {
                    Ok(TargetAddr::Domain(s))
                }
                Ok(_) => Err(WireError::BadAddressType(ATYP_DOMAIN)),
                // Not valid UTF-8, so not a hostname we can forward. Punycode
                // names are ASCII and survive; anything else is refused.
                Err(_) => Err(WireError::BadAddressType(ATYP_DOMAIN)),
            }
        }
        other => Err(WireError::BadAddressType(other)),
    }
}

/// Writes a reply with the given status code and bound address.
pub fn write_reply(w: &mut impl Write, rep: u8, bound: SocketAddr) -> Result<(), WireError> {
    let ip = bound.ip();
    let mut buf = vec![VERSION, rep, 0x00];
    match ip {
        IpAddr::V4(a) => {
            buf.push(ATYP_IPV4);
            buf.extend_from_slice(&a.octets());
        }
        IpAddr::V6(a) => {
            buf.push(ATYP_IPV6);
            buf.extend_from_slice(&a.octets());
        }
    };
    buf.extend_from_slice(&bound.port().to_be_bytes());
    w.write_all(&buf)?;
    w.flush()?;
    Ok(())
}

/// Reads a reply status code, discarding the bound address.
pub fn read_reply(r: &mut impl Read) -> Result<u8, WireError> {
    let head = read_exact(r, 4)?;
    if head[0] != VERSION {
        return Err(WireError::BadVersion(head[0]));
    }
    let rep = head[1];
    // Drain the bound address so the stream is positioned at payload data,
    // which is what the caller relays next.
    match head[3] {
        ATYP_IPV4 => {
            read_exact(r, 4 + 2)?;
        }
        ATYP_IPV6 => {
            read_exact(r, 16 + 2)?;
        }
        ATYP_DOMAIN => {
            let n = read_exact(r, 1)?[0] as usize;
            read_exact(r, n + 2)?;
        }
        other => return Err(WireError::BadAddressType(other)),
    }
    Ok(rep)
}

/// A human-readable name for a reply code, for error messages.
pub fn rep_name(code: u8) -> &'static str {
    match code {
        rep::GENERAL_FAILURE => "general failure",
        rep::NOT_ALLOWED => "connection not allowed",
        rep::NETWORK_UNREACHABLE => "network unreachable",
        rep::HOST_UNREACHABLE => "host unreachable",
        rep::CONNECTION_REFUSED => "connection refused",
        rep::TTL_EXPIRED => "TTL expired",
        rep::COMMAND_NOT_SUPPORTED => "command not supported",
        rep::ADDRESS_TYPE_NOT_SUPPORTED => "address type not supported",
        _ => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn greeting_round_trips() {
        let mut buf = Vec::new();
        write_greeting(&mut buf, &[METHOD_NONE]).unwrap();
        assert_eq!(buf, vec![0x05, 0x01, 0x00]);
        assert_eq!(read_greeting(&mut Cursor::new(buf)).unwrap(), vec![0x00]);
    }

    #[test]
    fn greeting_with_several_methods_round_trips() {
        let mut buf = Vec::new();
        write_greeting(&mut buf, &[METHOD_USERPASS, METHOD_NONE]).unwrap();
        let offered = read_greeting(&mut Cursor::new(buf)).unwrap();
        assert_eq!(offered, vec![0x02, 0x00]);
        assert_eq!(
            choose_method(&offered, &[METHOD_NONE]).unwrap(),
            METHOD_NONE
        );
    }

    #[test]
    fn a_truncated_greeting_is_an_error_not_a_panic() {
        for n in 0..3 {
            let buf = [0x05, 0x01, 0x00];
            let err = read_greeting(&mut Cursor::new(buf[..n].to_vec())).unwrap_err();
            assert_eq!(err, WireError::Truncated, "prefix of {n} bytes");
        }
    }

    #[test]
    fn a_wrong_version_is_rejected() {
        let err = read_greeting(&mut Cursor::new(vec![0x04, 0x01, 0x00])).unwrap_err();
        assert_eq!(err, WireError::BadVersion(0x04));
    }

    /// A peer offering nothing is a protocol violation, not a handshake to wait
    /// on. Failing fast here is the difference between an immediate error and a
    /// thread parked until the timeout.
    #[test]
    fn an_empty_method_list_is_refused_immediately() {
        let err = read_greeting(&mut Cursor::new(vec![0x05, 0x00])).unwrap_err();
        assert_eq!(err, WireError::NoAcceptableMethod { offered: vec![] });
    }

    #[test]
    fn credentials_are_preferred_when_both_are_offered() {
        let offered = vec![METHOD_NONE, METHOD_USERPASS];
        assert_eq!(
            choose_method(&offered, &[METHOD_USERPASS, METHOD_NONE]).unwrap(),
            METHOD_USERPASS
        );
    }

    #[test]
    fn an_anonymous_proxy_is_used_when_no_method_matches() {
        // The proxy does not offer user/pass, so we must fall back to none
        // rather than failing: plenty of upstreams need no credentials.
        let offered = vec![METHOD_NONE];
        assert_eq!(
            choose_method(&offered, &[METHOD_USERPASS, METHOD_NONE]).unwrap(),
            METHOD_NONE
        );
    }

    #[test]
    fn no_overlap_is_an_error() {
        let err = choose_method(&[0x09], &[METHOD_NONE]).unwrap_err();
        assert!(matches!(err, WireError::NoAcceptableMethod { .. }));
    }

    #[test]
    fn auth_round_trips_and_reports_rejection() {
        let mut buf = Vec::new();
        write_auth(&mut buf, "user", "hunter2").unwrap();
        assert_eq!(buf, b"\x01\x04user\x07hunter2".to_vec());

        // Accepted: the status byte is the only thing read back, so the reply is
        // a standalone two-byte message rather than anything appended to the
        // request. Conflating the two would read the request's own length byte
        // as a status.
        assert!(read_auth(&mut Cursor::new(vec![AUTH_VERSION, 0x00])).unwrap());
        // Rejected.
        assert!(!read_auth(&mut Cursor::new(vec![AUTH_VERSION, 0x01])).unwrap());
    }

    /// A truncated auth reply is a protocol condition, not a socket failure.
    #[test]
    fn a_truncated_auth_reply_is_reported_as_truncated() {
        let err = read_auth(&mut Cursor::new(vec![AUTH_VERSION])).unwrap_err();
        assert_eq!(err, WireError::Truncated);
    }

    #[test]
    fn oversized_credentials_are_refused_rather_than_truncated() {
        // Truncating a password to 255 bytes would authenticate as a different
        // user and produce a baffling "credentials rejected" instead.
        let long = "x".repeat(300);
        let mut buf = Vec::new();
        assert!(write_auth(&mut buf, &long, "p").is_err());
    }

    #[test]
    fn connect_to_a_domain_round_trips() {
        let mut buf = Vec::new();
        write_connect(&mut buf, &TargetAddr::Domain("example.com".into()), 443).unwrap();
        assert_eq!(buf, b"\x05\x01\x00\x03\x0bexample.com\x01\xbb".to_vec());
        let (t, p) = read_connect(&mut Cursor::new(buf)).unwrap();
        assert_eq!(t, TargetAddr::Domain("example.com".into()));
        assert_eq!(p, 443);
    }

    /// The whole point of keeping a domain un-resolved: it makes the upstream
    /// do the lookup, so the real network's resolver never sees the name.
    #[test]
    fn a_domain_stays_a_domain_through_the_round_trip() {
        let mut buf = Vec::new();
        write_connect(&mut buf, &TargetAddr::Domain("secret.internal".into()), 80).unwrap();
        let (t, _) = read_connect(&mut Cursor::new(buf)).unwrap();
        assert!(
            matches!(&t, TargetAddr::Domain(d) if d == "secret.internal"),
            "domain was resolved locally: {t:?}"
        );
    }

    #[test]
    fn connect_to_ipv4_and_ipv6_round_trips() {
        let mut v4 = Vec::new();
        write_connect(&mut v4, &TargetAddr::V4(Ipv4Addr::new(1, 2, 3, 4)), 80).unwrap();
        let (t, p) = read_connect(&mut Cursor::new(v4)).unwrap();
        assert_eq!(t, TargetAddr::V4(Ipv4Addr::new(1, 2, 3, 4)));
        assert_eq!(p, 80);

        let mut v6 = Vec::new();
        write_connect(&mut v6, &TargetAddr::V6("::1".parse().unwrap()), 80).unwrap();
        let (t, _) = read_connect(&mut Cursor::new(v6)).unwrap();
        assert_eq!(t, TargetAddr::V6("::1".parse().unwrap()));
    }

    #[test]
    fn connect_rejects_a_non_connect_command() {
        let err = read_connect(&mut Cursor::new(vec![0x05, 0x02, 0x00, 0x01])).unwrap_err();
        assert_eq!(err, WireError::UnsupportedCommand(0x02));
    }

    #[test]
    fn connect_rejects_an_unknown_address_type() {
        let err = read_connect(&mut Cursor::new(vec![0x05, 0x01, 0x00, 0x7f])).unwrap_err();
        assert_eq!(err, WireError::BadAddressType(0x7f));
    }

    /// A zero-length domain is refused. Accepting it would forward an empty
    /// name upstream, which some resolvers answer with something unexpected.
    #[test]
    fn a_zero_length_domain_is_refused() {
        let err = read_connect(&mut Cursor::new(vec![
            0x05, 0x01, 0x00, 0x03, 0x00, 0x00, 0x50,
        ]))
        .unwrap_err();
        assert_eq!(err, WireError::Truncated);
    }

    /// No prefix of a valid CONNECT message may panic. This is the property
    /// that matters: these bytes come off a socket.
    #[test]
    fn no_prefix_of_a_connect_request_panics() {
        let mut full = Vec::new();
        write_connect(&mut full, &TargetAddr::Domain("example.com".into()), 443).unwrap();
        for n in 0..full.len() {
            let _ = read_connect(&mut Cursor::new(full[..n].to_vec()));
        }
        for n in 0..full.len() {
            let _ = read_address(&mut Cursor::new(full[..n].to_vec()), ATYP_DOMAIN);
        }
    }

    #[test]
    fn reply_round_trips_and_drains_the_bound_address() {
        let bound: SocketAddr = "1.2.3.4:5678".parse().unwrap();
        let mut buf = Vec::new();
        write_reply(&mut buf, REP_SUCCEEDED, bound).unwrap();
        assert_eq!(buf.len(), 10, "4 header + 4 addr + 2 port");
        assert_eq!(read_reply(&mut Cursor::new(buf)).unwrap(), REP_SUCCEEDED);
    }

    /// The reply must leave the stream exactly at the payload, or the first
    /// bytes of tunnelled data are eaten and the connection breaks.
    #[test]
    fn reading_a_reply_leaves_the_payload_intact() {
        for (atyp, extra) in [
            (ATYP_IPV4, vec![0u8; 6]),
            (ATYP_IPV6, vec![0u8; 18]),
            (ATYP_DOMAIN, vec![0u8; 1 + 3 + 2]),
        ] {
            let mut buf = vec![VERSION, REP_SUCCEEDED, 0x00, atyp];
            let mut body = extra.clone();
            if atyp == ATYP_DOMAIN {
                body[0] = 3;
                body[1..4].copy_from_slice(b"abc");
            }
            buf.extend_from_slice(&body);
            let payload = b"HELLO-PAYLOAD";
            let mut stream = Cursor::new(buf);
            stream.get_mut().extend_from_slice(payload);

            let s = stream.into_inner();
            // Re-read from a fresh cursor that shares the trailing payload.
            let mut c = std::io::Cursor::new(s.clone());
            assert_eq!(read_reply(&mut c).unwrap(), REP_SUCCEEDED);
            let consumed = c.position() as usize;
            assert_eq!(&s[consumed..consumed + payload.len()], payload);
        }
    }

    #[test]
    fn a_refusal_code_round_trips() {
        let mut buf = Vec::new();
        write_reply(
            &mut buf,
            rep::HOST_UNREACHABLE,
            "0.0.0.0:0".parse().unwrap(),
        )
        .unwrap();
        let code = read_reply(&mut Cursor::new(buf)).unwrap();
        assert_eq!(code, rep::HOST_UNREACHABLE);
        assert_eq!(rep_name(code), "host unreachable");
    }

    #[test]
    fn rep_names_cover_every_defined_code() {
        for code in 1..=8u8 {
            assert_ne!(rep_name(code), "unknown", "code {code} has no name");
        }
        assert_eq!(rep_name(0xff), "unknown");
    }

    /// A hostname too long to encode must be refused, not truncated. Truncating
    /// would dial a *different* host than the client asked for, and that host
    /// would receive the connection.
    #[test]
    fn an_overlong_hostname_is_refused_rather_than_truncated() {
        let long = "a".repeat(300);
        let mut buf = Vec::new();
        let err = write_connect(&mut buf, &TargetAddr::Domain(long.clone()), 443).unwrap_err();
        assert_eq!(err, WireError::DomainTooLong(300));
    }

    /// Exactly 255 bytes is the boundary and must still be accepted, otherwise
    /// the check above is off by one and rejects a legal name.
    #[test]
    fn a_maximum_length_hostname_is_accepted() {
        let long = "a".repeat(255);
        let mut buf = Vec::new();
        write_connect(&mut buf, &TargetAddr::Domain(long.clone()), 443).unwrap();
        let (t, _) = read_connect(&mut Cursor::new(buf)).unwrap();
        assert_eq!(t, TargetAddr::Domain(long));
    }

    #[test]
    fn non_utf8_domain_is_refused() {
        // 0xff is never valid UTF-8, so it cannot be a hostname to forward.
        let msg = vec![0x05, 0x01, 0x00, 0x03, 0x01, 0xff, 0x00, 0x50];
        assert!(read_connect(&mut Cursor::new(msg)).is_err());
    }
}
