//! Egress geo resolution.
//!
//! # Why this is a precondition, not a report
//!
//! A proxy endpoint being reachable says nothing about where traffic emerges.
//! Residential pools rotate, providers occasionally hand out a node in the
//! wrong region, and a stale credential can land on a shared exit. The only
//! way to know what a profile will actually look like from the outside is to
//! ask from *through* the tunnel and compare.
//!
//! So resolution is a gate: [`verify`] returns an error when observed egress
//! contradicts the profile's expectations, and the caller is expected to
//! refuse to launch. A profile that silently comes up on the wrong exit is
//! worse than one that fails to start.
//!
//! # What is and is not checked
//!
//! Country and IP are checked when configured. Everything else is reported but
//! not enforced: timezone and locale agreement is the validator's job in a
//! later phase, and duplicating the rules here would give two places to keep in
//! sync.

use crate::error::ProxyError;
use crate::ip_class::{classify_egress, IpClass};
use crate::upstream::{open_tunnel, Destination};
use hollow_core::ProxyConfig;
use serde::{Deserialize, Serialize};
use std::io::{ErrorKind, Read, Write};
use std::time::{Duration, Instant};

/// Wire-level timing, TLS handshake, and echo telemetry observed through a proxy tunnel.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireTelemetry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round_trip_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_cipher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpn_protocol: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub echo_ja4: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub echo_http_protocol: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub echo_client_tcp_rtt_ms: Option<u64>,
    /// True when tunnel round-trip latency strongly exceeds initial proxy connect
    /// latency, indicating a likely multi-hop backconnect relay.
    #[serde(default)]
    pub multi_hop_rtt_suspect: bool,
}

/// Where traffic actually emerges, as seen through a tunnel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Egress {
    pub ip: String,
    /// ISO 3166-1 alpha-2, upper case.
    pub country: Option<String>,
    pub city: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// City-level IANA timezone resolved by the geo service (e.g. `Australia/Perth`, `America/Los_Angeles`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    pub asn: Option<String>,
    /// Stage-0 offline IP/ASN classification (`residential_or_isp`, `hosting`, `tor`, etc.).
    #[serde(default)]
    pub ip_class: IpClass,
    /// Wire-level TLS, timing, and echo telemetry recorded during tunnel verification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wire: Option<WireTelemetry>,
}

impl Egress {
    /// Country match, case-insensitively.
    ///
    /// Uppercasing both sides is not decoration: expectations are usually
    /// typed by hand, and `au` must not read as a mismatch against `AU`.
    pub fn matches_country(&self, expected: &str) -> bool {
        match &self.country {
            Some(c) => c.eq_ignore_ascii_case(expected.trim()),
            None => false,
        }
    }
}

/// What a profile expects its exit to look like.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Expectations {
    pub country: Option<String>,
    pub ip: Option<String>,
}

impl Expectations {
    /// Reads the expectations already carried on a [`ProxyConfig`].
    pub fn from_config(c: &ProxyConfig) -> Self {
        Self {
            country: c.expected_country.clone(),
            ip: c.expected_ip.clone(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.country.is_none() && self.ip.is_none()
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum TimezoneField {
    Text(String),
    Obj {
        id: Option<String>,
        name: Option<String>,
    },
}

/// A response from an ip-geo service.
///
/// Separate optional fields avoid serde duplicate-field failures on providers
/// (such as `api.ip.sb`, `ipwho.is`, and `ifconfig.co`) that return both a full
/// `"country"` name and a two-letter ISO `"country_code"` / `"country_iso"`, or
/// return `"timezone"` either as a string (`"Australia/Perth"`) or an object
/// (`{"id": "Australia/Perth"}`).
#[derive(Debug, Deserialize)]
struct GeoReply {
    status: Option<String>,
    success: Option<bool>,
    message: Option<String>,
    #[serde(alias = "ip", alias = "query")]
    ip: String,
    country_code: Option<String>,
    #[serde(rename = "countryCode")]
    country_code_camel: Option<String>,
    country_iso: Option<String>,
    country: Option<String>,
    #[serde(alias = "city")]
    city: Option<String>,
    region: Option<String>,
    region_name: Option<String>,
    #[serde(rename = "regionName")]
    region_name_camel: Option<String>,
    timezone: Option<TimezoneField>,
    time_zone: Option<String>,
    asn: Option<StringOrNum>,
    #[serde(rename = "as")]
    as_field: Option<StringOrNum>,
    org: Option<String>,
    connection: Option<GeoConnectionObj>,
    ja4: Option<String>,
    http_protocol: Option<String>,
    client_tcp_rtt_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct GeoConnectionObj {
    asn: Option<StringOrNum>,
    isp: Option<String>,
    org: Option<String>,
}

impl GeoReply {
    fn resolved_country(&self) -> Option<String> {
        let candidate = self
            .country_code
            .as_deref()
            .or(self.country_code_camel.as_deref())
            .or(self.country_iso.as_deref())
            .or(self.country.as_deref())?;
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_uppercase())
        }
    }

    fn resolved_region(&self) -> Option<String> {
        let candidate = self
            .region_name_camel
            .as_deref()
            .or(self.region_name.as_deref())
            .or(self.region.as_deref())?;
        let trimmed = candidate.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    }

    fn resolved_timezone(
        &self,
        country: Option<&str>,
        region: Option<&str>,
        city: Option<&str>,
    ) -> Option<String> {
        let raw_tz = match &self.timezone {
            Some(TimezoneField::Text(s)) => Some(s.as_str()),
            Some(TimezoneField::Obj { id, name }) => id.as_deref().or(name.as_deref()),
            None => None,
        }
        .or(self.time_zone.as_deref());

        if let Some(tz) = raw_tz
            .map(str::trim)
            .filter(|t| hollow_core::is_valid_iana_timezone(t))
        {
            return Some(tz.to_string());
        }
        hollow_core::infer_iana_timezone_from_city_region(country, region, city).map(str::to_string)
    }

    fn resolved_asn(&self) -> Option<String> {
        if let Some(a) = &self.as_field {
            let s = a.to_string();
            let t = s.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
        if let Some(org) = &self.org {
            let t = org.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
        if let Some(conn) = &self.connection {
            if let Some(isp) = conn
                .isp
                .as_deref()
                .or(conn.org.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if let Some(asn) = &conn.asn {
                    return Some(format!("AS{asn} {isp}"));
                }
                return Some(isp.to_string());
            }
            if let Some(asn) = &conn.asn {
                return Some(format!("AS{asn}"));
            }
        }
        if let Some(a) = &self.asn {
            return match a {
                StringOrNum::Num(n) => Some(format!("AS{n}")),
                StringOrNum::Text(s) => {
                    let t = s.trim();
                    if t.is_empty() {
                        None
                    } else {
                        Some(t.to_string())
                    }
                }
            };
        }
        None
    }
}

/// Some services return the ASN as a string, others as a number.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum StringOrNum {
    Text(String),
    Num(u64),
}

impl std::fmt::Display for StringOrNum {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StringOrNum::Text(s) => write!(f, "{s}"),
            StringOrNum::Num(n) => write!(f, "{n}"),
        }
    }
}

/// The default endpoint used to ask "where am I".
pub const DEFAULT_GEO_URL: &str = "https://ipinfo.io/json";

/// Ordered fallback geo endpoints tried when a provider rate-limits (`429`) or
/// returns an unparseable reply. Upstream proxy/auth/tunnel errors fail fast
/// without falling through the list.
pub const FALLBACK_GEO_URLS: &[&str] = &[
    DEFAULT_GEO_URL,
    "https://ipwho.is/",
    "https://api.ip.sb/geoip",
    "https://ifconfig.co/json",
    "http://ip-api.com/json/?fields=status,query,countryCode,regionName,city,timezone,as",
];

/// How long to allow for the whole resolve.
pub const RESOLVE_TIMEOUT: Duration = Duration::from_secs(20);

use std::sync::{Arc, OnceLock};

pub(crate) fn tls_config() -> Arc<rustls::ClientConfig> {
    static CONFIG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let mut roots = rustls::RootCertStore::empty();
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let mut cfg = rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .expect("valid default TLS versions")
                .with_root_certificates(roots)
                .with_no_client_auth();
            cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
            Arc::new(cfg)
        })
        .clone()
}

/// Opens a tunnel to `geo_url` (speaking TLS when `https://`) and reads the reply.
pub fn resolve_through(
    upstream: &ProxyConfig,
    geo_url: &str,
    timeout: Duration,
) -> Result<Egress, ProxyError> {
    let (is_https, hostport, path) = split_url(geo_url)
        .ok_or_else(|| ProxyError::Geo(format!("{geo_url} is not an http(s) URL")))?;
    let default_scheme_port = if is_https { 443 } else { 80 };
    let (host_only, port) = split_host_port(&hostport, default_scheme_port);

    let connect_started = Instant::now();
    let s = open_tunnel(
        upstream,
        &Destination::host_port(host_only.clone(), port),
        timeout,
    )?;
    let connect_ms = connect_started.elapsed().as_millis() as u64;
    let path_str = path.as_deref().unwrap_or("/");

    // Tunnel is already established; any TLS or HTTP exchange failure from here
    // on belongs to the geo endpoint rather than the upstream proxy handshake,
    // so classify it as `ProxyError::Geo` to allow fallback providers to run.
    let rtt_started = Instant::now();
    let (raw, tls_version, tls_cipher, alpn_protocol) = if is_https {
        let server_name = rustls::pki_types::ServerName::try_from(host_only)
            .map_err(|e| ProxyError::Geo(format!("invalid TLS server name: {e}")))?;
        let conn = rustls::ClientConnection::new(tls_config(), server_name)
            .map_err(|e| ProxyError::Geo(format!("TLS init failed: {e}")))?;
        let mut tls = rustls::StreamOwned::new(conn, s);
        let bytes = exchange_http(&mut tls, &hostport, path_str)
            .map_err(|e| ProxyError::Geo(format!("geo request failed: {e}")))?;
        let proto = tls.conn.protocol_version().map(|v| format!("{v:?}"));
        let cipher = tls
            .conn
            .negotiated_cipher_suite()
            .map(|c| format!("{:?}", c.suite()));
        let alpn = tls
            .conn
            .alpn_protocol()
            .map(|a| String::from_utf8_lossy(a).into_owned());
        (bytes, proto, cipher, alpn)
    } else {
        let mut plain = s;
        let bytes = exchange_http(&mut plain, &hostport, path_str)
            .map_err(|e| ProxyError::Geo(format!("geo request failed: {e}")))?;
        (bytes, None, None, None)
    };
    let round_trip_ms = rtt_started.elapsed().as_millis() as u64;

    let body = parse_http_geo_body(&raw)?;
    let reply: GeoReply = serde_json::from_str(body.trim())
        .map_err(|e| ProxyError::Geo(format!("could not parse geo reply: {e}")))?;
    if reply.success == Some(false) {
        let detail = reply
            .message
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .unwrap_or("unsuccessful lookup");
        return Err(ProxyError::Geo(format!(
            "geo endpoint reported success=false: {detail}"
        )));
    }
    if let Some(status) = reply.status.as_deref() {
        if !status.eq_ignore_ascii_case("success") {
            let detail = reply
                .message
                .as_deref()
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .unwrap_or("unsuccessful status");
            return Err(ProxyError::Geo(format!(
                "geo endpoint reported status '{status}': {detail}"
            )));
        }
    }
    let ip = reply.ip.trim().to_string();
    if ip.is_empty() {
        return Err(ProxyError::Geo("geo endpoint returned an empty IP".into()));
    }

    let country = reply.resolved_country();
    let region = reply.resolved_region();
    let asn = reply.resolved_asn();
    let city = reply.city.as_deref().and_then(|c| {
        let t = c.trim();
        if t.is_empty() {
            None
        } else {
            Some(t.to_string())
        }
    });
    let timezone = reply.resolved_timezone(country.as_deref(), region.as_deref(), city.as_deref());

    let classification = classify_egress(&ip, asn.as_deref());
    let multi_hop_rtt_suspect =
        round_trip_ms >= 900 && (connect_ms == 0 || round_trip_ms > connect_ms.saturating_mul(8));
    let wire = WireTelemetry {
        connect_ms: Some(connect_ms),
        round_trip_ms: Some(round_trip_ms),
        tls_version,
        tls_cipher,
        alpn_protocol,
        echo_ja4: reply.ja4.filter(|s| !s.trim().is_empty()),
        echo_http_protocol: reply.http_protocol.filter(|s| !s.trim().is_empty()),
        echo_client_tcp_rtt_ms: reply.client_tcp_rtt_ms,
        multi_hop_rtt_suspect,
    };

    Ok(Egress {
        ip,
        country,
        city,
        region,
        timezone,
        asn,
        ip_class: classification.ip_class,
        wire: Some(wire),
    })
}

fn exchange_http(
    io: &mut (impl Read + Write),
    host_header: &str,
    path: &str,
) -> Result<Vec<u8>, ProxyError> {
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host_header}\r\nAccept: application/json\r\n\
         User-Agent: hollow/0.1\r\nConnection: close\r\n\r\n",
    );
    io.write_all(req.as_bytes())?;
    io.flush()?;

    let mut raw = Vec::new();
    // Bounded: a hostile or broken endpoint must not be able to exhaust memory
    // through a proxy we already trust with our traffic.
    let mut limited = io.take(64 * 1024);
    if let Err(e) = limited.read_to_end(&mut raw) {
        if raw.is_empty() || e.kind() != ErrorKind::UnexpectedEof {
            return Err(e.into());
        }
    }
    Ok(raw)
}

pub(crate) fn split_host_port(hostport: &str, default_port: u16) -> (String, u16) {
    if let Some(rest) = hostport.strip_prefix('[') {
        if let Some((inside, after)) = rest.split_once(']') {
            let port = after
                .strip_prefix(':')
                .and_then(|p| p.parse::<u16>().ok())
                .unwrap_or(default_port);
            return (inside.to_string(), port);
        }
    }
    if let Some((host, port_str)) = hostport.rsplit_once(':') {
        if !port_str.is_empty() && port_str.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(p) = port_str.parse::<u16>() {
                return (host.to_string(), p);
            }
        }
    }
    (hostport.to_string(), default_port)
}

pub(crate) fn split_http_response(raw: &[u8]) -> (&[u8], &[u8]) {
    for i in 0..raw.len() {
        if raw[i..].starts_with(b"\r\n\r\n") {
            return (&raw[..i], &raw[i + 4..]);
        }
        if raw[i..].starts_with(b"\n\n") {
            return (&raw[..i], &raw[i + 2..]);
        }
    }
    (raw, &[])
}

pub(crate) fn header_values<'a>(head: &'a str, name_lower: &str) -> impl Iterator<Item = &'a str> {
    let want = name_lower.to_ascii_lowercase();
    head.lines().skip(1).filter_map(move |line| {
        let (k, v) = line.split_once(':')?;
        k.trim()
            .eq_ignore_ascii_case(&want)
            .then(|| v.trim_matches([' ', '\t', '\r']))
    })
}

pub(crate) fn is_chunked_transfer_encoding(head: &str) -> bool {
    header_values(head, "transfer-encoding").any(|val| {
        val.split(',').any(|tok| {
            tok.trim_matches([' ', '\t'])
                .eq_ignore_ascii_case("chunked")
        })
    })
}

fn parse_http_geo_body(raw: &[u8]) -> Result<String, ProxyError> {
    let (head_bytes, raw_body) = split_http_response(raw);
    let head = String::from_utf8_lossy(head_bytes);
    let status_ok = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .map(|c| (200..300).contains(&c))
        .unwrap_or(false);
    if !status_ok {
        return Err(ProxyError::Geo(format!(
            "geo endpoint returned: {}",
            head.lines().next().unwrap_or("<malformed response>")
        )));
    }

    require_plain(&head)?;
    let body_bytes: std::borrow::Cow<'_, [u8]> = if is_chunked_transfer_encoding(&head) {
        std::borrow::Cow::Owned(
            decode_chunked_bytes(raw_body)
                .ok_or_else(|| ProxyError::Geo("malformed chunked geo response".into()))?,
        )
    } else {
        std::borrow::Cow::Borrowed(raw_body)
    };
    std::str::from_utf8(&body_bytes)
        .map(str::to_string)
        .map_err(|e| ProxyError::Geo(format!("geo response body is not valid UTF-8: {e}")))
}

pub(crate) fn decode_chunked_bytes(mut input: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let nl = input.iter().position(|&b| b == b'\n')?;
        let mut size_line = &input[..nl];
        if let Some(stripped) = size_line.strip_suffix(b"\r") {
            size_line = stripped;
        }
        let size_str = std::str::from_utf8(size_line).ok()?;
        let hex = size_str.split(';').next()?.trim();
        if hex.is_empty() {
            return None;
        }
        let len = usize::from_str_radix(hex, 16).ok()?;
        let rest = &input[nl + 1..];
        if len == 0 {
            return Some(out);
        }
        if rest.len() < len {
            return None;
        }
        out.extend_from_slice(&rest[..len]);
        let after = &rest[len..];
        input = after
            .strip_prefix(b"\r\n")
            .or_else(|| after.strip_prefix(b"\n"))?;
    }
}

#[cfg(test)]
fn decode_chunked(input: &str) -> Option<String> {
    String::from_utf8(decode_chunked_bytes(input.as_bytes())?).ok()
}

/// Resolves through [`FALLBACK_GEO_URLS`] within a shared total `timeout` budget.
///
/// Upstream proxy errors (TCP, auth, SOCKS5/CONNECT refusal) fail fast on the
/// first attempt rather than retrying against secondary geo hosts. Only
/// geo-endpoint errors (e.g. HTTP 429 rate limits, post-tunnel drops, or
/// unparseable provider responses) fall back to the next provider.
pub fn resolve_with_timeout(
    upstream: &ProxyConfig,
    timeout: Duration,
) -> Result<Egress, ProxyError> {
    if let Ok(custom) = std::env::var("HOLLOW_GEO_URL") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            let mut chain = Vec::with_capacity(FALLBACK_GEO_URLS.len() + 1);
            chain.push(trimmed);
            chain.extend_from_slice(FALLBACK_GEO_URLS);
            return resolve_with_urls(upstream, &chain, timeout);
        }
    }
    resolve_with_urls(upstream, FALLBACK_GEO_URLS, timeout)
}

pub(crate) fn resolve_with_urls(
    upstream: &ProxyConfig,
    urls: &[&str],
    timeout: Duration,
) -> Result<Egress, ProxyError> {
    let deadline = Instant::now() + timeout;
    let per_attempt_cap = (timeout / 2).max(Duration::from_millis(250));
    let mut last_geo_err: Option<ProxyError> = None;
    for (idx, url) in urls.iter().enumerate() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let is_last = idx + 1 == urls.len();
        let attempt_timeout = if is_last {
            remaining
        } else {
            remaining.min(per_attempt_cap)
        };
        match resolve_through(upstream, url, attempt_timeout) {
            Ok(egress) => return Ok(egress),
            Err(err @ ProxyError::Geo(_)) => {
                tracing::debug!(url, error = %err, "geo provider failed; trying next fallback");
                last_geo_err = Some(err);
            }
            Err(err) => return Err(err),
        }
    }
    Err(last_geo_err
        .unwrap_or_else(|| ProxyError::Geo("all geo endpoints failed or timed out".into())))
}

/// Resolves through [`FALLBACK_GEO_URLS`] with [`RESOLVE_TIMEOUT`].
pub fn resolve(upstream: &ProxyConfig) -> Result<Egress, ProxyError> {
    resolve_with_timeout(upstream, RESOLVE_TIMEOUT)
}

/// Resolves and enforces the expectations, returning the observed egress.
///
/// Returns [`ProxyError::EgressMismatch`] when the tunnel works but emerges
/// somewhere else. That is deliberately not an `Io` error: retrying against the
/// same endpoint will produce the same answer, so the caller must rotate.
pub fn verify(upstream: &ProxyConfig, expectations: &Expectations) -> Result<Egress, ProxyError> {
    let observed = resolve(upstream)?;
    check(&observed, expectations)?;
    Ok(observed)
}

/// The comparison itself, split out so it can be tested without a network.
pub fn check(observed: &Egress, expectations: &Expectations) -> Result<(), ProxyError> {
    if let Some(want_ip) = &expectations.ip {
        if observed.ip.trim() != want_ip.trim() {
            return Err(ProxyError::EgressMismatch(format!(
                "expected ip {want_ip}, emerged as {}",
                observed.ip
            )));
        }
    }
    if let Some(want_country) = &expectations.country {
        if !observed.matches_country(want_country) {
            return Err(ProxyError::EgressMismatch(match &observed.country {
                Some(c) => format!("expected country {want_country}, emerged in {c}"),
                None => format!("expected country {want_country}, emerged country unknown"),
            }));
        }
    }
    Ok(())
}

/// Splits `https://host/path` into `(is_https, hostport, Some(path))`.
///
/// Returns `None` for a non-http scheme so the caller fails with a clear
/// message rather than dialling a nonsense destination.
pub(crate) fn split_url(url: &str) -> Option<(bool, String, Option<String>)> {
    let (is_https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else {
        (false, url.strip_prefix("http://")?)
    };
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], Some(rest[i..].to_string())),
        None => (rest, None),
    };
    if hostport.is_empty() {
        return None;
    }
    Some((is_https, hostport.to_string(), path))
}

/// Rejects a body we asked for uncompressed but were sent compressed anyway.
///
/// There is no inflate here on purpose. We never send `Accept-Encoding`, so a
/// conforming endpoint replies uncompressed; adding a DEFLATE decoder to answer
/// "which country am I in" is not a trade worth making, and a subtly wrong
/// inflate would surface as a bogus country - the exact failure this module
/// exists to prevent. An honest error is better than a wrong answer.
pub(crate) fn require_plain(head: &str) -> Result<(), ProxyError> {
    for val in header_values(head, "content-encoding") {
        for enc in val.split(',') {
            let tok = enc.trim_matches([' ', '\t']);
            if !tok.is_empty() && !tok.eq_ignore_ascii_case("identity") {
                return Err(ProxyError::Geo(
                    "geo endpoint replied compressed despite no Accept-Encoding; \
                     refusing to guess at the body"
                        .into(),
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eg(ip: &str, country: Option<&str>) -> Egress {
        Egress {
            ip: ip.into(),
            country: country.map(|c| c.into()),
            city: None,
            region: None,
            timezone: None,
            asn: None,
            ip_class: IpClass::Unknown,
            wire: None,
        }
    }

    #[test]
    fn country_comparison_ignores_case_and_padding() {
        let e = eg("1.2.3.4", Some("AU"));
        assert!(e.matches_country("au"));
        assert!(e.matches_country(" AU "));
        assert!(e.matches_country("Au"));
    }

    /// An unknown country must not silently pass a country expectation. If the
    /// geo service could not tell us, "it matched" would be a lie.
    #[test]
    fn an_unknown_country_never_matches() {
        let e = eg("1.2.3.4", None);
        assert!(!e.matches_country("AU"));
        assert!(check(
            &e,
            &Expectations {
                country: Some("AU".into()),
                ip: None
            }
        )
        .is_err());
    }

    #[test]
    fn a_matching_country_passes() {
        let e = eg("1.2.3.4", Some("AU"));
        assert!(check(
            &e,
            &Expectations {
                country: Some("AU".into()),
                ip: None
            }
        )
        .is_ok());
    }

    #[test]
    fn a_wrong_country_fails_with_both_values_named() {
        let e = eg("1.2.3.4", Some("DE"));
        let err = check(
            &e,
            &Expectations {
                country: Some("AU".into()),
                ip: None,
            },
        )
        .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("AU"), "{msg}");
        assert!(msg.contains("DE"), "{msg}");
    }

    #[test]
    fn ip_is_compared_exactly() {
        let e = eg("1.2.3.4", Some("AU"));
        assert!(check(
            &e,
            &Expectations {
                country: None,
                ip: Some("1.2.3.4".into())
            }
        )
        .is_ok());
        assert!(check(
            &e,
            &Expectations {
                country: None,
                ip: Some("1.2.3.5".into())
            }
        )
        .is_err());
    }

    #[test]
    fn no_expectations_means_anything_goes() {
        let e = eg("1.2.3.4", Some("DE"));
        assert!(check(&e, &Expectations::default()).is_ok());
    }

    /// The mismatch message must not read as a transport failure, or a caller
    /// will retry the same dead endpoint instead of rotating.
    #[test]
    fn a_mismatch_is_not_an_io_error() {
        let e = eg("1.2.3.4", Some("DE"));
        let err = check(
            &e,
            &Expectations {
                country: Some("AU".into()),
                ip: None,
            },
        )
        .unwrap_err();
        assert!(matches!(err, ProxyError::EgressMismatch(_)));
    }

    #[test]
    fn expectations_are_read_from_the_config() {
        let mut c = hollow_core::ProxyConfig::new("x", hollow_core::ProxyKind::Socks5, "h", 1);
        c.expected_country = Some("AU".into());
        c.expected_ip = Some("1.2.3.4".into());
        let e = Expectations::from_config(&c);
        assert!(!e.is_empty());
        assert_eq!(e.country.as_deref(), Some("AU"));
    }

    #[test]
    fn urls_split_into_host_and_path() {
        assert_eq!(
            split_url("https://ipinfo.io/json"),
            Some((true, "ipinfo.io".into(), Some("/json".into())))
        );
        assert_eq!(
            split_url("http://example.com"),
            Some((false, "example.com".into(), None))
        );
    }

    #[test]
    fn chunked_geo_body_decodes_cleanly() {
        let raw = "10\r\n{\"ip\":\"1.2.3.4\",\r\nf\r\n\"country\":\"AU\"}\r\n0\r\n\r\n";
        assert_eq!(
            decode_chunked(raw).as_deref(),
            Some("{\"ip\":\"1.2.3.4\",\"country\":\"AU\"}")
        );
    }

    #[test]
    fn chunked_multibyte_utf8_split_across_chunks_and_ows_headers_decode_cleanly() {
        // Split 2-byte 'ã' ([0xC3, 0xA3]) in "São Paulo" AND 3-byte '東' ([0xE6, 0x9D, 0xB1])
        // across separate HTTP chunks, with tab-padded `Transfer-Encoding:\tchunked`.
        let json_payload =
            r#"{"ip":"200.160.2.3","country_code":"BR","city":"São Paulo","region":"東京"}"#;
        let payload_bytes = json_payload.as_bytes();
        // Find exact byte index right inside 'ã' (0xC3 | 0xA3) and inside '東' (0xE6 | 0x9D 0xB1).
        let split1 = payload_bytes
            .iter()
            .position(|&b| b == 0xC3)
            .expect("0xC3 byte of 'ã'")
            + 1;
        let split2 = payload_bytes
            .iter()
            .position(|&b| b == 0xE6)
            .expect("0xE6 byte of '東'")
            + 1;
        assert!(!json_payload.is_char_boundary(split1));
        assert!(!json_payload.is_char_boundary(split2));

        let c1 = &payload_bytes[..split1];
        let c2 = &payload_bytes[split1..split2];
        let c3 = &payload_bytes[split2..];

        let mut raw_resp = Vec::new();
        raw_resp.extend_from_slice(
            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding:\tchunked\r\n\r\n",
        );
        raw_resp.extend_from_slice(format!("{:x}\r\n", c1.len()).as_bytes());
        raw_resp.extend_from_slice(c1);
        raw_resp.extend_from_slice(b"\r\n");
        raw_resp.extend_from_slice(format!("{:x}\r\n", c2.len()).as_bytes());
        raw_resp.extend_from_slice(c2);
        raw_resp.extend_from_slice(b"\r\n");
        raw_resp.extend_from_slice(format!("{:x}\r\n", c3.len()).as_bytes());
        raw_resp.extend_from_slice(c3);
        raw_resp.extend_from_slice(b"\r\n0\r\n\r\n");

        let decoded = parse_http_geo_body(&raw_resp).expect("chunked UTF-8 body should decode");
        assert_eq!(decoded, json_payload);
        let reply: GeoReply = serde_json::from_str(&decoded).expect("valid GeoReply JSON");
        assert_eq!(reply.city.as_deref(), Some("São Paulo"));
        assert_eq!(reply.resolved_region().as_deref(), Some("東京"));

        // Verify `\n\n` header separator fallback and `Content-Encoding:\tbr` rejection.
        let lf_only = b"HTTP/1.1 200 OK\nContent-Type: application/json\n\n{\"ip\":\"1.1.1.1\"}";
        assert_eq!(
            parse_http_geo_body(lf_only).unwrap(),
            "{\"ip\":\"1.1.1.1\"}"
        );
        let compressed_ows = b"HTTP/1.1 200 OK\r\nContent-Encoding:\tbr\r\n\r\nxxxx";
        assert!(parse_http_geo_body(compressed_ows).is_err());
    }

    #[test]
    fn a_non_http_url_is_rejected_rather_than_dialled() {
        assert_eq!(split_url("socks5://h:1080"), None);
        assert_eq!(split_url("file:///etc/passwd"), None);
        assert_eq!(split_url("https://"), None);
    }

    #[test]
    fn the_reply_parses_from_every_alias_shape() {
        // ipinfo-style (uses `org` for ASN)
        let r: GeoReply = serde_json::from_str(
            r#"{"ip":"1.2.3.4","city":"Sydney","region":"NSW","country":"AU","org":"AS123 Example ISP"}"#,
        )
        .unwrap();
        assert_eq!(r.ip, "1.2.3.4");
        assert_eq!(r.city.as_deref(), Some("Sydney"));
        assert_eq!(r.resolved_country().as_deref(), Some("AU"));
        assert_eq!(r.resolved_asn().as_deref(), Some("AS123 Example ISP"));

        // api.ip.sb-style: carries BOTH full `"country"` name and ISO `"country_code"`
        let r: GeoReply = serde_json::from_str(
            r#"{"ip":"5.6.7.8","country":"Australia","country_code":"AU","city":"Melbourne","asn":4804}"#,
        )
        .unwrap();
        assert_eq!(r.ip, "5.6.7.8");
        assert_eq!(r.resolved_country().as_deref(), Some("AU"));
        assert_eq!(r.resolved_asn().as_deref(), Some("AS4804"));

        // ifconfig.co-style: carries BOTH `"country"` and `"country_iso"`
        let r: GeoReply = serde_json::from_str(
            r#"{"ip":"9.9.9.9","country":"Germany","country_iso":"de","city":"Frankfurt"}"#,
        )
        .unwrap();
        assert_eq!(r.resolved_country().as_deref(), Some("DE"));

        // ip-api-style: uses `"query"`, `"countryCode"`, `"regionName"`, `"timezone"`, and `"as"`
        let r: GeoReply = serde_json::from_str(
            r#"{"status":"success","query":"8.8.8.8","countryCode":"US","regionName":"California","city":"Los Angeles","timezone":"America/Los_Angeles","as":"AS15169 Google LLC"}"#,
        )
        .unwrap();
        assert_eq!(r.ip, "8.8.8.8");
        assert_eq!(r.resolved_country().as_deref(), Some("US"));
        assert_eq!(
            r.resolved_timezone(
                Some("US"),
                r.resolved_region().as_deref(),
                r.city.as_deref()
            )
            .as_deref(),
            Some("America/Los_Angeles")
        );

        // ipwho.is-style: nested `"timezone": {"id": "Australia/Perth"}` + `"connection"`
        let r: GeoReply = serde_json::from_str(
            r#"{"ip":"123.208.217.91","success":true,"country_code":"AU","region":"Western Australia","city":"Perth","timezone":{"id":"Australia/Perth"},"connection":{"asn":135887,"isp":"Belong"}}"#,
        )
        .unwrap();
        assert_eq!(r.resolved_country().as_deref(), Some("AU"));
        assert_eq!(
            r.resolved_timezone(
                Some("AU"),
                r.resolved_region().as_deref(),
                r.city.as_deref()
            )
            .as_deref(),
            Some("Australia/Perth")
        );
        assert_eq!(r.resolved_asn().as_deref(), Some("AS135887 Belong"));

        // ifconfig.co-style `"time_zone"` + city fallback when `"timezone"` omitted
        let r: GeoReply =
            serde_json::from_str(r#"{"ip":"123.208.217.91","country_iso":"au","city":"Perth"}"#)
                .unwrap();
        assert_eq!(
            r.resolved_timezone(Some("AU"), None, r.city.as_deref())
                .as_deref(),
            Some("Australia/Perth")
        );
    }

    #[test]
    fn country_is_upper_cased_on_parse() {
        let r: GeoReply = serde_json::from_str(r#"{"ip":"1.2.3.4","country":"au"}"#).unwrap();
        assert_eq!(r.resolved_country().as_deref(), Some("AU"));
    }

    #[test]
    fn an_uncompressed_body_is_accepted() {
        let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n";
        assert!(require_plain(head).is_ok());
    }

    /// A compressed reply must fail loudly. Passing compressed bytes to the
    /// JSON parser would report a parse error, which reads as "the geo service
    /// is broken" instead of the truth.
    #[test]
    fn a_compressed_body_is_refused_rather_than_guessed_at() {
        let head = "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\n\r\n";
        let err = require_plain(head).unwrap_err();
        assert!(matches!(err, ProxyError::Geo(_)));
        assert!(err.to_string().contains("compressed"), "{err}");
    }

    #[test]
    fn ip_api_fail_status_and_post_tunnel_drops_fall_back_cleanly() {
        use std::net::{Ipv4Addr, SocketAddr, TcpListener};
        use std::thread;

        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let mut buf = [0u8; 2048];
                let Ok(n) = s.read(&mut buf) else { continue };
                if n == 0 {
                    continue;
                }
                let connect_req = String::from_utf8_lossy(&buf[..n]).into_owned();
                let _ = s.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n");
                let Ok(n2) = s.read(&mut buf) else { continue };
                if n2 == 0 {
                    continue;
                }
                if connect_req.contains("drop.test") {
                    // Simulate geo provider dropping connection after tunnel opens.
                    drop(s);
                } else if connect_req.contains("fail.test") {
                    let body =
                        r#"{"status":"fail","message":"reserved range","query":"127.0.0.1"}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = s.write_all(resp.as_bytes());
                } else {
                    let body =
                        r#"{"ip":"198.51.100.42","country_code":"AU","city":"Sydney","asn":4804}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = s.write_all(resp.as_bytes());
                }
            }
        });

        let cfg = hollow_core::ProxyConfig::new(
            "fallback-test",
            hollow_core::ProxyKind::Http,
            "127.0.0.1",
            port,
        );

        // Standalone fail status must error as Geo, not succeed with empty country.
        let fail_err =
            resolve_through(&cfg, "http://fail.test/json", Duration::from_secs(2)).unwrap_err();
        assert!(matches!(fail_err, ProxyError::Geo(_)), "got {fail_err:?}");
        assert!(
            fail_err.to_string().contains("reserved range"),
            "{fail_err}"
        );

        // Post-tunnel drop + fail status must both fall through to the 3rd healthy provider.
        let egress = resolve_with_urls(
            &cfg,
            &[
                "http://drop.test/json",
                "http://fail.test/json",
                "http://ok.test/json",
            ],
            Duration::from_secs(3),
        )
        .expect("should fall back to healthy geo provider");
        assert_eq!(egress.ip, "198.51.100.42");
        assert_eq!(egress.country.as_deref(), Some("AU"));
    }
}
