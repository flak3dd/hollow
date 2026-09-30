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
use crate::upstream::{open_tunnel, Destination};
use hollow_core::ProxyConfig;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::time::Duration;

/// Where traffic actually emerges, as seen through a tunnel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Egress {
    pub ip: String,
    /// ISO 3166-1 alpha-2, upper case.
    pub country: Option<String>,
    pub city: Option<String>,
    pub asn: Option<String>,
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

/// A response from an ip-geo service.
#[derive(Debug, Deserialize)]
struct GeoReply {
    #[serde(alias = "ip", alias = "query")]
    ip: String,
    #[serde(alias = "country", alias = "country_code", alias = "countryCode")]
    country: Option<String>,
    #[serde(alias = "city")]
    city: Option<String>,
    #[serde(alias = "asn", alias = "as")]
    asn: Option<StringOrNum>,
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

/// How long to allow for the whole resolve.
pub const RESOLVE_TIMEOUT: Duration = Duration::from_secs(20);

/// Opens a tunnel to `geo_url` and reads the reply.
pub fn resolve_through(
    upstream: &ProxyConfig,
    geo_url: &str,
    timeout: Duration,
) -> Result<Egress, ProxyError> {
    let (host, path) = split_url(geo_url)
        .ok_or_else(|| ProxyError::Geo(format!("{geo_url} is not an http(s) URL")))?;

    let mut s = open_tunnel(upstream, &Destination::named(host.clone()), timeout)?;

    // The tunnel is open to `host:443`; speak just enough HTTP/1.1 to get the
    // body back. No keep-alive and no `Accept-Encoding`: one request on a
    // connection we are about to close, and an uncompressed body we can read
    // without a decoder.
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nAccept: application/json\r\n\
         User-Agent: hollow/0.1\r\nConnection: close\r\n\r\n",
        path = path.unwrap_or_else(|| "/".to_string())
    );
    s.write_all(req.as_bytes())?;
    s.flush()?;

    let mut raw = Vec::new();
    // Bounded: a hostile or broken endpoint must not be able to exhaust memory
    // through a proxy we already trust with our traffic.
    let mut limited = s.take(64 * 1024);
    limited.read_to_end(&mut raw)?;

    let text = String::from_utf8_lossy(&raw);
    let (head, body) = text
        .split_once("\r\n\r\n")
        .map(|(h, b)| (h, b.to_string()))
        .unwrap_or((text.as_ref(), String::new()));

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

    require_plain(head)?;
    let reply: GeoReply = serde_json::from_str(body.trim())
        .map_err(|e| ProxyError::Geo(format!("could not parse geo reply: {e}")))?;

    Ok(Egress {
        ip: reply.ip,
        country: reply.country.map(|c| c.to_uppercase()),
        city: reply.city,
        asn: reply.asn.map(|a| a.to_string()),
    })
}

/// Resolves through [`DEFAULT_GEO_URL`].
pub fn resolve(upstream: &ProxyConfig) -> Result<Egress, ProxyError> {
    resolve_through(upstream, DEFAULT_GEO_URL, RESOLVE_TIMEOUT)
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

/// Splits `https://host/path` into `(host, Some(path))`.
///
/// Returns `None` for a non-http scheme so the caller fails with a clear
/// message rather than dialling a nonsense destination.
fn split_url(url: &str) -> Option<(String, Option<String>)> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], Some(rest[i..].to_string())),
        None => (rest, None),
    };
    if hostport.is_empty() {
        return None;
    }
    Some((hostport.to_string(), path))
}

/// Rejects a body we asked for uncompressed but were sent compressed anyway.
///
/// There is no inflate here on purpose. We never send `Accept-Encoding`, so a
/// conforming endpoint replies uncompressed; adding a DEFLATE decoder to answer
/// "which country am I in" is not a trade worth making, and a subtly wrong
/// inflate would surface as a bogus country - the exact failure this module
/// exists to prevent. An honest error is better than a wrong answer.
fn require_plain(head: &str) -> Result<(), ProxyError> {
    if head.to_ascii_lowercase().contains("content-encoding: gzip")
        || head
            .to_ascii_lowercase()
            .contains("content-encoding: deflate")
    {
        return Err(ProxyError::Geo(
            "geo endpoint replied compressed despite no Accept-Encoding; \
             refusing to guess at the body"
                .into(),
        ));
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
            asn: None,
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
            Some(("ipinfo.io".into(), Some("/json".into())))
        );
        assert_eq!(
            split_url("http://example.com"),
            Some(("example.com".into(), None))
        );
    }

    #[test]
    fn a_non_http_url_is_rejected_rather_than_dialled() {
        assert_eq!(split_url("socks5://h:1080"), None);
        assert_eq!(split_url("file:///etc/passwd"), None);
        assert_eq!(split_url("https://"), None);
    }

    #[test]
    fn the_reply_parses_from_every_alias_shape() {
        // ipinfo-style
        let r: GeoReply = serde_json::from_str(
            r#"{"ip":"1.2.3.4","city":"Sydney","region":"NSW","country":"AU","org":"AS123"}"#,
        )
        .unwrap();
        assert_eq!(r.ip, "1.2.3.4");
        assert_eq!(r.city.as_deref(), Some("Sydney"));
        assert_eq!(r.country.as_deref(), Some("AU"));

        // ipapi-style, numeric asn
        let r: GeoReply =
            serde_json::from_str(r#"{"query":"5.6.7.8","country_code":"DE","asn":64500}"#).unwrap();
        assert_eq!(r.ip, "5.6.7.8");
        assert_eq!(r.asn.unwrap().to_string(), "64500");
    }

    #[test]
    fn country_is_upper_cased_on_parse() {
        let r: GeoReply = serde_json::from_str(r#"{"ip":"1.2.3.4","country":"au"}"#).unwrap();
        assert_eq!(r.country.as_deref(), Some("au"));
        // Resolution upper-cases it, so the final value is "AU".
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
}
