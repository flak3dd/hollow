//! cleanip.io lookup for a profile health check.
//!
//! The request uses the same upstream tunnel as egress geo resolution. A
//! proxied profile never falls back to this machine's direct connection.
//! Set `HOLLOW_CLEANIP_API_KEY` to enable the query. Without a key the check
//! is unknown and still links the public report for the exit IP.
//!
//! Successful readings are cached per exit IP for one hour. A timeout, a
//! rate limit, or any other transport failure is unknown, not a failed check.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use hollow_core::{Profile, ProxyConfig, ProxyKind};
use hollow_validator::cleanip::{
    lookup_route, lookup_url, normalize_ip, parse_response, CleanIpAssessment, CleanIpStatus,
    LookupRoute, CACHE_TTL_SECS,
};

use crate::service::Service;

/// Bound for one health-check lookup, including an exit-IP read when we do
/// not already know it.
pub const LOOKUP_TIMEOUT: Duration = Duration::from_secs(8);

struct CacheEntry {
    at: Instant,
    value: CleanIpAssessment,
}

fn cache() -> &'static Mutex<HashMap<String, CacheEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<String, CacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_lookup(
    map: &HashMap<String, CacheEntry>,
    ip: &str,
    now: Instant,
) -> Option<CleanIpAssessment> {
    let ip = normalize_ip(ip)?;
    let entry = map.get(&ip)?;
    let age = now.saturating_duration_since(entry.at);
    if age >= Duration::from_secs(CACHE_TTL_SECS) {
        None
    } else {
        Some(entry.value.clone())
    }
}

fn cache_insert(map: &mut HashMap<String, CacheEntry>, value: &CleanIpAssessment, now: Instant) {
    if !matches!(
        value.status,
        CleanIpStatus::Pass | CleanIpStatus::Warn | CleanIpStatus::Fail
    ) {
        return;
    }
    let Some(ip) = value.ip.as_deref().and_then(normalize_ip) else {
        return;
    };
    map.insert(
        ip,
        CacheEntry {
            at: now,
            value: value.clone(),
        },
    );
}

fn cached(ip: &str) -> Option<CleanIpAssessment> {
    let map = cache().lock().unwrap_or_else(|p| p.into_inner());
    cache_lookup(&map, ip, Instant::now())
}

fn remember(value: &CleanIpAssessment) {
    let mut map = cache().lock().unwrap_or_else(|p| p.into_inner());
    cache_insert(&mut map, value, Instant::now());
}

fn api_key() -> Option<String> {
    let raw = std::env::var("HOLLOW_CLEANIP_API_KEY").ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0) {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn kind_name(kind: ProxyKind) -> &'static str {
    match kind {
        ProxyKind::Http => "http",
        ProxyKind::Socks5 => "socks5",
        ProxyKind::WireGuard => "wireguard",
    }
}

/// Assess `known_exit_ip` (or discover it through the profile route).
///
/// `known_exit_ip` should be the exit already observed through the proxy.
/// When the profile has a proxy, the cleanip.io request is sent through that
/// proxy even if this returns unknown.
pub async fn assess_profile(
    service: &Service,
    profile: &Profile,
    known_exit_ip: Option<String>,
) -> CleanIpAssessment {
    let known = known_exit_ip.as_deref().and_then(normalize_ip);
    if let Some(ip) = &known {
        if let Some(hit) = cached(ip) {
            return hit;
        }
    }
    if api_key().is_none() {
        return CleanIpAssessment::unknown(
            known.as_deref(),
            "Set HOLLOW_CLEANIP_API_KEY to query cleanip.io. The report link opens this exit IP on cleanip.io.",
        );
    }
    // The test suite must not dial cleanip.io, even if a key is present in
    // the environment. Production builds do not set `cfg(test)`.
    if cfg!(test) {
        return CleanIpAssessment::unknown(
            known.as_deref(),
            "cleanip.io lookup is skipped in tests",
        );
    }

    let upstream = if profile.proxy_id.is_some() {
        match service.profile_proxy(&profile.id).await {
            Ok(Some(cfg)) => Some(cfg),
            _ => {
                return CleanIpAssessment::unknown(
                    known.as_deref(),
                    "the profile proxy could not be opened, so cleanip.io was not queried on the direct connection",
                );
            }
        }
    } else {
        None
    };

    let Some(key) = api_key() else {
        return CleanIpAssessment::unknown(known.as_deref(), "cleanip.io API key is missing");
    };
    let known_for_task = known.clone();
    let joined = tokio::task::spawn_blocking(move || {
        blocking_lookup(upstream, known_for_task, key, LOOKUP_TIMEOUT)
    })
    .await;
    let assessment = match joined {
        Ok(value) => value,
        Err(_) => CleanIpAssessment::unknown(
            known.as_deref(),
            "cleanip.io lookup task failed; this check was skipped",
        ),
    };
    remember(&assessment);
    assessment
}

fn blocking_lookup(
    upstream: Option<ProxyConfig>,
    known_ip: Option<String>,
    api_key: String,
    timeout: Duration,
) -> CleanIpAssessment {
    let deadline = Instant::now() + timeout;
    let route = lookup_route(upstream.as_ref().map(|cfg| kind_name(cfg.kind)));
    let mut ip = known_ip.and_then(|raw| normalize_ip(&raw));
    if route == LookupRoute::Unsupported {
        return CleanIpAssessment::unknown(
            ip.as_deref(),
            "this proxy is a layer-3 tunnel, so cleanip.io was not queried on the direct connection",
        );
    }
    if ip.is_none() && route == LookupRoute::Tunnel {
        if let Some(cfg) = &upstream {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return CleanIpAssessment::unknown(
                    None,
                    "timed out before the exit IP could be read; this check was skipped",
                );
            }
            let budget = remaining.min(Duration::from_secs(4));
            if let Ok(egress) = hollow_proxy::geo::resolve_with_timeout(cfg, budget) {
                ip = normalize_ip(&egress.ip);
            }
        }
    }
    // A direct profile's exit is this machine, so `/api/v2/me` names it.
    // A tunnel query names the known exit IP when we have one, and otherwise
    // uses `/api/v2/me` through the same tunnel.
    let query_ip = match route {
        LookupRoute::Direct => None,
        LookupRoute::Tunnel => ip.as_deref(),
        LookupRoute::Unsupported => None,
    };
    let Some(url) = lookup_url(query_ip) else {
        return CleanIpAssessment::unknown(ip.as_deref(), "exit IP is not a valid address");
    };
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return CleanIpAssessment::unknown(
            ip.as_deref(),
            "timed out before cleanip.io could be queried; this check was skipped",
        );
    }
    let headers = [("X-API-Key", api_key.as_str())];
    let fetched = match route {
        LookupRoute::Tunnel => {
            let Some(cfg) = upstream.as_ref() else {
                return CleanIpAssessment::unknown(
                    ip.as_deref(),
                    "refusing to query cleanip.io on the direct connection for a proxied profile",
                );
            };
            hollow_proxy::get_https_through(cfg, &url, &headers, remaining)
        }
        LookupRoute::Direct => {
            if upstream.is_some() {
                return CleanIpAssessment::unknown(
                    ip.as_deref(),
                    "refusing to query cleanip.io on the direct connection for a proxied profile",
                );
            }
            hollow_proxy::get_https_direct(&url, &headers, remaining)
        }
        LookupRoute::Unsupported => {
            return CleanIpAssessment::unknown(
                ip.as_deref(),
                "this proxy is a layer-3 tunnel, so cleanip.io was not queried on the direct connection",
            );
        }
    };
    let expected = match route {
        LookupRoute::Tunnel => ip.as_deref(),
        _ => None,
    };
    match fetched {
        Ok(response) => parse_response(response.status, &response.body, expected),
        Err(_) => CleanIpAssessment::unknown(
            ip.as_deref(),
            "cleanip.io could not be reached through this profile's route; this check was skipped",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scored(ip: &str, status: CleanIpStatus) -> CleanIpAssessment {
        CleanIpAssessment {
            status,
            ip: Some(ip.into()),
            score: Some(95),
            grade: Some("A+".into()),
            proxy: Some(false),
            vpn: Some(false),
            tor: Some(false),
            abuse_reports: Some(0),
            blacklists: Some(0),
            ipqs_score: None,
            report_url: Some(format!("https://cleanip.io/{ip}")),
            summary: "cleanip.io purity 95/100, grade A+.".into(),
            flags_summary: "Proxy: no".into(),
            skipped_reason: None,
        }
    }

    #[test]
    fn cache_hits_within_the_hour_and_ignores_unknown_and_expired() {
        let mut map = HashMap::new();
        let now = Instant::now();
        let pass = scored("203.0.113.9", CleanIpStatus::Pass);
        cache_insert(&mut map, &pass, now);
        assert_eq!(
            cache_lookup(&map, "203.0.113.9", now)
                .as_ref()
                .map(|a| a.status),
            Some(CleanIpStatus::Pass)
        );
        let stale_at = now
            .checked_sub(Duration::from_secs(CACHE_TTL_SECS + 1))
            .expect("clock can represent an hour ago");
        cache_insert(&mut map, &pass, stale_at);
        assert!(cache_lookup(&map, "203.0.113.9", now).is_none());

        map.clear();
        let skipped = CleanIpAssessment::unknown(Some("203.0.113.9"), "rate limit");
        cache_insert(&mut map, &skipped, now);
        assert!(map.is_empty());
    }

    #[test]
    fn a_proxied_kind_is_never_a_direct_route() {
        assert_eq!(
            lookup_route(Some(kind_name(ProxyKind::Socks5))),
            LookupRoute::Tunnel
        );
        assert_eq!(
            lookup_route(Some(kind_name(ProxyKind::Http))),
            LookupRoute::Tunnel
        );
        assert_eq!(
            lookup_route(Some(kind_name(ProxyKind::WireGuard))),
            LookupRoute::Unsupported
        );
        assert_ne!(
            lookup_route(Some(kind_name(ProxyKind::Socks5))),
            LookupRoute::Direct
        );
    }
}
