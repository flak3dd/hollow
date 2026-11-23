//! Answering "is this profile's browser coherent?" against a live instance.
//!
//! # Why this is local and not am-i-unique.com
//!
//! The obvious way to verify a fingerprint is to load a public fingerprint
//! test and read the verdict. That is the wrong tool here, for three reasons
//! that are practical rather than ideological.
//!
//! First, the request would come from *this* machine, not from the profile's
//! proxy. AmIUnique's answer is therefore a statement about the host's IP and
//! the host's network, mixed with a statement about the browser. A profile
//! launched through a German residential proxy, verified from an unproxied
//! office connection, produces a report that is confidently wrong.
//!
//! Second, the verdict is a population statistic - "your browser is one of
//! 18,000" - which is not the question a person configuring a profile is
//! asking. The question is narrower and more actionable: *do the signals this
//! browser reports contradict each other?* A contradiction is a bug, and it
//! has a specific fix. A uniqueness percentage does not.
//!
//! Third, scraping a third party's site to automate it is a dependency on
//! their layout, their rate limits, and their tolerance for it, in exchange for
//! less information than [`hollow_validator`] already produces offline.
//!
//! # What this actually does
//!
//! It attaches to a running profile's debugging port, evaluates the validator's
//! probe in the page, and runs the pure check. The result is a list of
//! specific findings, each with what was observed, what was expected, and what
//! to change. It reports; it does not patch. That boundary is the validator's
//! own, documented in `hollow-validator`, and this module does not quietly
//! cross it: a report that also silently fixed what it found would be
//! impossible to trust.
//!
//! The probe is read-only. It evaluates two expressions and changes nothing,
//! so it is safe to run against a page the user is in the middle of using.

use hollow_core::ProfileId;
use hollow_validator::coherence::{
    evaluate_coherence, inspect_storage, waf_clearance_vendor, AnonymizerStatus, CoherenceInput,
    CoherenceReport, GeoLocaleAlignment, TransportAlignment, WafTokenFinding, WorkspaceIpCollision,
};
use hollow_validator::{collect::collect, Expectation, Report, Severity};

use crate::launch::Launcher;
use crate::service::{ApiError, Service};

/// Why a fingerprint report could not be produced.
///
/// Every variant means something different about what the user must do, and
/// collapsing them would make the most common one - a profile that is not
/// running - look like a failure of the browser rather than of the request.
#[derive(Debug, thiserror::Error)]
pub enum FingerprintError {
    /// The profile is not running, so there is nothing to inspect.
    ///
    /// A conflict rather than a fault: the user's remedy is to launch it, and
    /// the front end can say so without parsing a message.
    #[error("this profile is not running; launch it first")]
    NotRunning,

    #[error("could not attach to the browser: {0}")]
    Attach(String),

    #[error("could not read the profile's environment: {0}")]
    Collect(String),
}

/// A report plus the small amount of shape a front end needs to render it.
///
/// [`Report`] alone is almost what is needed, but a caller has to recompute
/// the same three numbers every time otherwise, and the worst severity is the
/// one that decides whether a panel shows a red or a green badge.
#[derive(Debug, Clone, serde::Serialize, schemars::JsonSchema)]
pub struct FingerprintReport {
    #[serde(flatten)]
    pub report: Report,
    /// The worst severity present, or `None` when nothing was found.
    pub worst_severity: Option<Severity>,
    pub fatal_count: usize,
    pub warning_count: usize,
    pub info_count: usize,
    /// Whether the probe actually inspected the browser.
    ///
    /// Distinct from `findings` being empty, and deliberately so: a report with
    /// no findings means "checked, nothing wrong", while this being `false`
    /// means "could not check", which is a very different thing to show a user
    /// as a clean bill of health.
    pub verified: bool,
}

impl FingerprintReport {
    /// True when the profile was inspected and nothing was found.
    ///
    /// Not merely "no fatal findings": a warning is still a signal that this
    /// browser is distinguishable, which is the thing the user is asking about.
    pub fn is_coherent(&self) -> bool {
        self.verified && self.report.is_clean()
    }
}

/// Probes a running profile and checks what it reports.
///
/// Needs the [`Launcher`] rather than a raw port so that "is it running" is
/// answered by the same reaping logic that `stop` and `launch` use. A stale
/// entry would otherwise hand back a port nothing is listening on and turn
/// every such call into a 20-second attach timeout.
///
/// The expectation is the host's own values, because Hollow launches a real
/// window on the host: a headless marker or a software renderer is wrong here
/// regardless of what the profile nominally claims to be.
pub async fn inspect(
    launcher: &Launcher,
    id: &ProfileId,
) -> Result<FingerprintReport, FingerprintError> {
    let port = launcher
        .debug_port(id)
        .await
        .ok_or(FingerprintError::NotRunning)?;

    let target = hollow_cdp::attach_first_page(port, std::time::Duration::from_secs(20))
        .await
        .map_err(|e| FingerprintError::Attach(e.to_string()))?;
    let client = hollow_cdp::CdpClient::connect(&target.ws_url)
        .await
        .map_err(|e| FingerprintError::Attach(e.to_string()))?;

    let snapshot = collect(&client).await;
    client.close().await;
    let snapshot = snapshot.map_err(|e| FingerprintError::Collect(e.to_string()))?;

    let mut expectation = Expectation::default();
    if let Some((expected_os, headless_expected)) = launcher.expected_environment(id).await {
        expectation.host_os = expected_os;
        expectation.headless_expected = headless_expected;
    }
    let report = hollow_validator::check(&snapshot, &expectation);

    Ok(FingerprintReport {
        fatal_count: report.count_at(Severity::Fatal),
        warning_count: report.count_at(Severity::Warning),
        info_count: report.count_at(Severity::Info),
        worst_severity: report.worst(),
        verified: true,
        report,
    })
}

/// Runs the 4-Pillar, 7-Gate Multiplicative Coherence & Hygiene Audit for a profile.
///
/// Works offline (pre-launch) without requiring the browser to be running, and
/// automatically folds in live CDP validator findings and live jar WAF cookies
/// when the profile is currently running.
pub async fn audit_coherence(
    service: &Service,
    launcher: &Launcher,
    id: &ProfileId,
) -> Result<CoherenceReport, ApiError> {
    let profile = service.get_profile(id).await?;
    let all_profiles = service.list_profiles().await?;
    let proxy = match profile.proxy_id {
        Some(pid) => service.get_proxy(&pid).await.ok(),
        None => None,
    };
    let identity = match profile.identity_id {
        Some(iid) => service.get_identity(&iid).await.ok(),
        None => None,
    };

    // --- Gate G6: Workspace IP & Dedicated Proxy Collision ---
    let mut colliding = Vec::new();
    let mut shared_endpoint = None;
    for other in &all_profiles {
        if other.id == profile.id {
            continue;
        }
        if let (Some(ip_a), Some(ip_b)) = (
            profile.observed_egress_ip.as_deref(),
            other.observed_egress_ip.as_deref(),
        ) {
            if !ip_a.trim().is_empty() && ip_a == ip_b {
                colliding.push(other.name.clone());
                shared_endpoint = Some(ip_a.to_string());
                continue;
            }
        }
        if let (Some(pa), Some(pb)) = (profile.proxy_id, other.proxy_id) {
            if pa == pb {
                colliding.push(other.name.clone());
                if shared_endpoint.is_none() {
                    shared_endpoint = proxy
                        .as_ref()
                        .map(|p| format!("{}:{}", p.host, p.port))
                        .or_else(|| Some(pa.to_string()));
                }
            }
        }
    }
    let workspace_collision = WorkspaceIpCollision {
        shared_endpoint,
        colliding_profiles: colliding,
        is_cgnat: false,
    };

    // --- Gate G3: Geo / Timezone / Locale Alignment ---
    let geo_locale_alignment = evaluate_geo_alignment(&profile, proxy.as_ref(), identity.as_ref());

    // --- Static Browser/GPU/UA Coherence (pre-launch) ---
    let (static_fatal_count, static_warning_count) = evaluate_static_browser(&profile);

    // --- Gate G5: Read-Only Offline SQLite/LevelDB & WAF Token Forensics ---
    let user_data_dir = launcher
        .data_root()
        .join("profiles")
        .join(id.to_string())
        .join("data");
    let expected_ip = proxy.as_ref().and_then(|p| p.expected_ip.as_deref());
    let observed_ip = profile.observed_egress_ip.as_deref();
    let mut storage = inspect_storage(&user_data_dir, expected_ip, observed_ip);

    // If the profile is running, incorporate live CDP validator findings and live WAF cookies.
    let mut live_report = None;
    if launcher.debug_port(id).await.is_some() {
        if let Ok(fp) = inspect(launcher, id).await {
            live_report = Some(fp.report);
        }
        if let Ok(live_cookies) = crate::cookies::list(launcher, id).await {
            let ip_changed = match (expected_ip, observed_ip) {
                (Some(a), Some(b)) => !a.is_empty() && !b.is_empty() && a != b,
                _ => false,
            };
            let mut seen: std::collections::HashSet<(String, String)> = storage
                .waf_tokens
                .iter()
                .map(|w| (w.name.clone(), w.host_key.clone()))
                .collect();
            for c in &live_cookies {
                if let Some(vendor) = waf_clearance_vendor(&c.name) {
                    let key = (c.name.clone(), c.domain.clone());
                    if seen.insert(key) {
                        storage.waf_tokens.push(WafTokenFinding {
                            name: c.name.clone(),
                            host_key: c.domain.clone(),
                            vendor: vendor.into(),
                            stale_cross_ip: ip_changed,
                        });
                    }
                }
            }
            if storage.total_cookies == 0 && !live_cookies.is_empty() {
                storage.total_cookies = live_cookies.len();
                storage.is_day_zero_cold = false;
            }
        }
    }

    let input = CoherenceInput {
        has_proxy: profile.proxy_id.is_some(),
        proxy_required: profile.proxy_required,
        observed_egress_ip: profile.observed_egress_ip.clone(),
        transport_alignment: TransportAlignment::AlignedOrUnprobed,
        anonymizer_status: AnonymizerStatus::CleanOrUnprobed,
        geo_locale_alignment,
        live_report,
        static_fatal_count,
        static_warning_count,
        storage,
        workspace_collision,
        dbsc_cross_host_warning: false,
        billing_geo_aligned: None,
        recent_failed_attempts: None,
        human_cadence_or_3ds: None,
        card_term_override: None,
    };

    Ok(evaluate_coherence(&input))
}

fn evaluate_geo_alignment(
    profile: &hollow_core::Profile,
    proxy: Option<&crate::service::ProxyView>,
    identity: Option<&hollow_core::GeoIdentity>,
) -> GeoLocaleAlignment {
    let tz = profile
        .settings
        .timezone
        .as_deref()
        .or_else(|| identity.map(|i| i.timezone.as_str()));
    if let (Some(ident), Some(prof_tz)) = (identity, profile.settings.timezone.as_deref()) {
        if !prof_tz.trim().is_empty() && prof_tz != ident.timezone {
            return GeoLocaleAlignment::MismatchOrLeak;
        }
    }
    if proxy.is_some() && tz.is_none() && !profile.settings.auto_adjust_from_proxy_geo {
        return GeoLocaleAlignment::MinorDrift;
    }
    GeoLocaleAlignment::Aligned
}

fn evaluate_static_browser(profile: &hollow_core::Profile) -> (usize, usize) {
    let mut fatal = 0usize;
    let mut warning = 0usize;
    let ua = profile
        .settings
        .user_agent
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let renderer = profile
        .settings
        .webgl_renderer
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();

    if !ua.is_empty() && !renderer.is_empty() {
        let ua_win = ua.contains("windows");
        let ua_mac = ua.contains("mac os x") || ua.contains("macintosh");
        let gpu_apple = renderer.contains("apple") || renderer.contains("metal");
        let gpu_d3d = renderer.contains("direct3d") || renderer.contains("d3d11");
        if (ua_win && gpu_apple) || (ua_mac && gpu_d3d) {
            fatal += 1;
        }
    }
    if ua.contains("headless") && !profile.settings.headless {
        fatal += 1;
    }
    if profile.settings.hardware_concurrency == Some(0) {
        warning += 1;
    }
    (fatal, warning)
}
