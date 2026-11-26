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

use hollow_core::{BrowserSettings, GeoIdentity, Profile, ProfileId, ProxyKind};
use hollow_validator::coherence::{
    amiunique_error, amiunique_placeholder, evaluate_coherence, inspect_storage,
    parse_amiunique_payload, waf_clearance_vendor, AnonymizerStatus, CoherenceAuditFinding,
    CoherenceInput, CoherenceReport, ExternalScoreResult, ExternalScoreStatus, GeoLocaleAlignment,
    TransportAlignment, WafTokenFinding, WorkspaceIpCollision, AMIUNIQUE_SOURCE, AMIUNIQUE_URL,
};
use hollow_validator::{collect::collect, Expectation, Report, Severity};

use crate::launch::Launcher;
use crate::service::{ApiError, ProfileSpec, ProxyView, Service};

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

/// Runs the 4-Pillar, 10-Gate Multiplicative Coherence & Hygiene Audit for a profile.
///
/// Works offline (pre-launch) without requiring the browser to be running, and
/// automatically folds in live CDP validator findings, live jar WAF cookies,
/// and any cached session external test scores (e.g. `amiunique.org`).
pub async fn audit_coherence(
    service: &Service,
    launcher: &Launcher,
    id: &ProfileId,
) -> Result<CoherenceReport, ApiError> {
    audit_coherence_with_options(service, launcher, id, false).await
}

/// Runs the Coherence & Hygiene Audit, optionally triggering a live external
/// fingerprint test (`https://amiunique.org/fingerprint`) inside the running
/// profile's isolated, proxied browser tab via CDP.
pub async fn audit_coherence_with_options(
    service: &Service,
    launcher: &Launcher,
    id: &ProfileId,
    include_external: bool,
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

    // --- Gate G6: Workspace IP & Dedicated Proxy Collision + Fleet Seed Anti-Correlation ---
    let mut colliding = Vec::new();
    let mut shared_endpoint = None;
    let mut colliding_seed_profiles = Vec::new();
    for other in &all_profiles {
        if other.id == profile.id {
            continue;
        }
        if let (Some(seed_a), Some(seed_b)) =
            (profile.settings.noise_seed, other.settings.noise_seed)
        {
            if seed_a == seed_b {
                colliding_seed_profiles.push(other.name.clone());
            }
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

    // --- Thorough Static Browser, Network, Geo & Entropy Hygiene Audit ---
    let mut audit_findings =
        collect_profile_audit_findings(&profile, proxy.as_ref(), identity.as_ref(), host_os());
    if let Some(seed) = profile.settings.noise_seed {
        if !colliding_seed_profiles.is_empty() {
            audit_findings.push(CoherenceAuditFinding {
                id: "duplicate_noise_seed".into(),
                category: "entropy".into(),
                severity: "warning".into(),
                title: "Duplicate entropy noise seed shared with sibling profile".into(),
                detail: format!(
                    "Persistent noise_seed ({seed}) is identical to: {}. Profiles sharing a seed emit identical Canvas, Web Audio, and ClientRects noise signatures.",
                    colliding_seed_profiles.join(", ")
                ),
                auto_fixable: true,
                fix_action: Some(
                    "Assign a unique 64-bit noise_seed that does not collide with any sibling profile."
                        .into(),
                ),
            });
        }
    }
    let static_fatal_count = audit_findings
        .iter()
        .filter(|f| f.category == "browser" && f.severity == "fatal")
        .count();
    let static_warning_count = audit_findings
        .iter()
        .filter(|f| (f.category == "browser" || f.category == "entropy") && f.severity == "warning")
        .count();

    // --- Gate G3: Geo / Timezone / Locale Alignment ---
    let geo_locale_alignment = evaluate_geo_alignment(&profile, proxy.as_ref(), identity.as_ref());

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
    let debug_port = launcher.debug_port(id).await;
    if debug_port.is_some() {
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

    // --- External Test Score Sources (AmIUnique.org) ---
    let mut external_scores = launcher.cached_external_scores(id).await;
    if include_external {
        let ami = match debug_port {
            Some(port) => {
                let res = probe_amiunique_via_cdp(port, std::time::Duration::from_secs(60)).await;
                if res.status == ExternalScoreStatus::Ok {
                    launcher.store_external_score(id, res.clone()).await;
                }
                res
            }
            None => amiunique_placeholder(false),
        };
        if let Some(slot) = external_scores
            .iter_mut()
            .find(|e| e.source == AMIUNIQUE_SOURCE)
        {
            *slot = ami;
        } else {
            external_scores.push(ami);
        }
    } else if !external_scores
        .iter()
        .any(|e| e.source == AMIUNIQUE_SOURCE)
    {
        external_scores.push(amiunique_placeholder(debug_port.is_some()));
    }

    let input = CoherenceInput {
        has_proxy: profile.proxy_id.is_some(),
        proxy_required: profile.proxy_required,
        observed_egress_ip: profile.observed_egress_ip.clone(),
        transport_alignment: evaluate_transport_alignment(&profile.settings, host_os()),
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
        audit_findings,
        external_scores,
    };

    Ok(evaluate_coherence(&input))
}

/// Runs `https://amiunique.org/fingerprint` inside a temporary background tab of
/// the running profile's own browser via CDP so AmIUnique observes the profile's
/// actual proxy, TLS stack, HTTP headers, and JavaScript fingerprint overrides.
pub async fn probe_amiunique_via_cdp(
    port: u16,
    timeout: std::time::Duration,
) -> ExternalScoreResult {
    let started = std::time::Instant::now();
    let deadline = started + timeout;

    let root_target = match hollow_cdp::attach_first_page(port, std::time::Duration::from_secs(10))
        .await
    {
        Ok(t) => t,
        Err(e) => {
            return amiunique_error(
                ExternalScoreStatus::Error,
                format!("Could not attach to profile browser for AmIUnique.org: {e}"),
                Some(started.elapsed().as_millis() as u64),
            );
        }
    };
    let root_client = match hollow_cdp::CdpClient::connect(&root_target.ws_url).await {
        Ok(c) => c,
        Err(e) => {
            return amiunique_error(
                ExternalScoreStatus::Error,
                format!("Could not connect to CDP websocket for AmIUnique.org: {e}"),
                Some(started.elapsed().as_millis() as u64),
            );
        }
    };

    let created = root_client
        .send(
            "Target.createTarget",
            serde_json::json!({ "url": "about:blank", "background": true }),
        )
        .await;
    let target_id = match created
        .ok()
        .and_then(|v| v.get("targetId").and_then(|id| id.as_str()).map(str::to_string))
    {
        Some(id) => id,
        None => {
            root_client.close().await;
            return amiunique_error(
                ExternalScoreStatus::Error,
                "Could not open a background tab for AmIUnique.org check.",
                Some(started.elapsed().as_millis() as u64),
            );
        }
    };

    let result = run_amiunique_in_tab(port, &target_id, started, deadline).await;
    let _ = root_client.close_tab(&target_id).await;
    root_client.close().await;
    result
}

const AMIUNIQUE_EXTRACT_JS: &str = r#"(() => {
  try {
    const store = window.$nuxt && window.$nuxt.$store && window.$nuxt.$store.state;
    const fp = store && store.fingerprint && store.fingerprint.myFp;
    if (fp && fp.similarFingerprints && fp.similarFingerprints["0"]) {
      return {
        kind: "nuxt_store",
        fpHashed: fp.fpHashed || null,
        similarFingerprints: { "0": fp.similarFingerprints["0"] },
        summary: fp.summary && fp.summary["0"] ? { "0": fp.summary["0"] } : null,
        attributes: fp.attributes && fp.attributes["0"] ? { "0": fp.attributes["0"] } : null
      };
    }
    const skeleton = document.querySelector("main .v-skeleton-loader");
    const verdictEl = document.querySelector("main .v-card__text.title.pb-0");
    if (!skeleton && verdictEl && verdictEl.innerText && verdictEl.innerText.trim().length > 0) {
      const cards = Array.from(
        document.querySelectorAll("main .row.ma-2 .v-card.v-sheet--outlined")
      ).map(c => ({
        value: (c.querySelector(".v-card__title")?.innerText || "").trim(),
        label: (c.querySelector(".v-card__subtitle")?.innerText || "").trim(),
        pctText: (c.querySelector(".v-progress-linear__content")?.innerText || "").trim()
      }));
      return {
        kind: "dom_fallback",
        verdictText: verdictEl.innerText.trim(),
        summaryCards: cards
      };
    }
  } catch (_) {}
  return null;
})()"#;

async fn run_amiunique_in_tab(
    port: u16,
    target_id: &str,
    started: std::time::Instant,
    deadline: std::time::Instant,
) -> ExternalScoreResult {
    let tab = match hollow_cdp::attach_tab(port, target_id, std::time::Duration::from_secs(10))
        .await
    {
        Ok(c) => c,
        Err(e) => {
            return amiunique_error(
                ExternalScoreStatus::Error,
                format!("Could not attach to AmIUnique.org probe tab: {e}"),
                Some(started.elapsed().as_millis() as u64),
            );
        }
    };

    if let Err(e) = tab.setup().await {
        tab.close().await;
        return amiunique_error(
            ExternalScoreStatus::Error,
            format!("CDP setup failed for AmIUnique.org probe tab: {e}"),
            Some(started.elapsed().as_millis() as u64),
        );
    }

    // Clear any cached `myFp` in localStorage before Nuxt mounts so AmIUnique.org
    // always computes a live fingerprint against this profile's current session.
    let _ = tab
        .send(
            "Page.addScriptToEvaluateOnNewDocument",
            serde_json::json!({
                "source": "try { if (location.hostname.endsWith('amiunique.org')) { localStorage.removeItem('myFp'); } } catch (_) {}"
            }),
        )
        .await;

    let nav_budget = deadline
        .saturating_duration_since(std::time::Instant::now())
        .min(std::time::Duration::from_secs(25));
    if let Err(e) = tab.navigate(AMIUNIQUE_URL, nav_budget).await {
        // Navigation loadEventFired can time out while the SPA is still alive;
        // continue polling if the page actually reached amiunique.org.
        let landed = tab.current_url().await.unwrap_or_default();
        if !landed.contains("amiunique.org") {
            tab.close().await;
            return amiunique_error(
                ExternalScoreStatus::Error,
                format!("Could not load {AMIUNIQUE_URL}: {e}"),
                Some(started.elapsed().as_millis() as u64),
            );
        }
    }

    while std::time::Instant::now() < deadline {
        if let Ok(out) = tab
            .send(
                "Runtime.evaluate",
                serde_json::json!({
                    "expression": AMIUNIQUE_EXTRACT_JS,
                    "returnByValue": true
                }),
            )
            .await
        {
            if let Some(val) = out.get("result").and_then(|r| r.get("value")) {
                if val.is_object() {
                    let duration_ms = started.elapsed().as_millis() as u64;
                    let checked_at = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .ok()
                        .map(|d| d.as_millis() as u64);
                    tab.close().await;
                    return match parse_amiunique_payload(val, Some(duration_ms), checked_at) {
                        Ok(res) => res,
                        Err(err) => amiunique_error(
                            ExternalScoreStatus::Error,
                            format!("Could not parse AmIUnique.org response: {err}"),
                            Some(duration_ms),
                        ),
                    };
                }
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    }

    tab.close().await;
    amiunique_error(
        ExternalScoreStatus::Timeout,
        format!(
            "Timed out after {}s waiting for AmIUnique.org to finish computing the fingerprint.",
            started.elapsed().as_secs()
        ),
        Some(started.elapsed().as_millis() as u64),
    )
}

/// Result returned by `POST /profiles/{id}/coherence/fix` and
/// `POST /profiles/{id}/coherence/fix/{finding}`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CoherenceFixResult {
    pub profile: Profile,
    pub applied_fixes: Vec<String>,
    pub purged_waf_tokens: usize,
    pub before_score: f64,
    pub after_score: f64,
    pub report: CoherenceReport,
}

/// Automatically repairs all safe, deterministic browser coherence & hygiene
/// issues on a profile (`proxy_required`, `hide_automation`, geo/locale sync,
/// OS-matched UA/WebGL parity, hardware/screen normalization, deterministic
/// 64-bit entropy seed + noise defenses, and stale WAF token cleanup).
pub async fn auto_fix_coherence(
    service: &Service,
    launcher: &Launcher,
    id: &ProfileId,
) -> Result<CoherenceFixResult, ApiError> {
    fix_coherence(service, launcher, id, None).await
}

/// Finding ids that Quick Fix knows how to repair one at a time.
pub const FIXABLE_FINDINGS: &[&str] = &[
    "proxy_required_disabled",
    "geo_timezone_mismatch",
    "geo_language_mismatch",
    "proxy_geo_sync_disabled",
    "hide_automation_disabled",
    "headless_ua_leak",
    "ua_version_stale",
    "ua_os_mismatch",
    "ua_host_os_mismatch",
    "timezone_language_mismatch",
    "os_webgl_mismatch",
    "software_webgl_renderer",
    "incomplete_webgl_pair",
    "invalid_hardware_specs",
    "screen_bounds_incoherent",
    "entropy_defenses_incomplete",
    "duplicate_noise_seed",
    "stale_waf_tokens",
];

/// Repairs just one auto-fixable finding (by its stable id) and leaves every
/// other setting alone. The finding must be in the profile's current report
/// and marked auto-fixable.
pub async fn fix_coherence_finding(
    service: &Service,
    launcher: &Launcher,
    id: &ProfileId,
    finding: &str,
) -> Result<CoherenceFixResult, ApiError> {
    if !FIXABLE_FINDINGS.contains(&finding) {
        return Err(ApiError::BadRequest(format!(
            "'{finding}' is not a finding Quick Fix can repair"
        )));
    }
    fix_coherence(service, launcher, id, Some(finding)).await
}

async fn fix_coherence(
    service: &Service,
    launcher: &Launcher,
    id: &ProfileId,
    only: Option<&str>,
) -> Result<CoherenceFixResult, ApiError> {
    let before = audit_coherence(service, launcher, id).await?;
    if let Some(finding) = only {
        match before.audit_findings.iter().find(|f| f.id == finding) {
            Some(f) if f.auto_fixable => {}
            Some(_) => {
                return Err(ApiError::BadRequest(format!(
                    "'{finding}' cannot be fixed automatically on this profile"
                )))
            }
            None => {
                return Err(ApiError::Conflict {
                    message: format!(
                        "'{finding}' is not in this profile's current report; check it again"
                    ),
                    detail: None,
                })
            }
        }
    }
    // With `only`, each repair below runs just for its own finding id(s).
    let wants = |finding: &str| only.is_none_or(|o| o == finding);
    let mut profile = service.get_profile(id).await?;
    let proxy = match profile.proxy_id {
        Some(pid) => service.get_proxy(&pid).await.ok(),
        None => None,
    };
    let identity = match profile.identity_id {
        Some(iid) => service.get_identity(&iid).await.ok(),
        None => None,
    };

    let mut applied_fixes = Vec::new();
    let mut settings = profile.settings.clone();
    let mut proxy_required = profile.proxy_required;

    // 1. Proxy leak lock
    if wants("proxy_required_disabled") && profile.proxy_id.is_some() && !proxy_required {
        proxy_required = true;
        applied_fixes.push("Enabled Proxy Required leak lock".into());
    }

    // 2. Automation concealment
    if wants("hide_automation_disabled") && !settings.hide_automation {
        settings.hide_automation = true;
        applied_fixes.push("Enabled automation concealment (hide_automation)".into());
    }

    // 3. Geo / Timezone / Accept-Language alignment
    if let Some(ident) = identity.as_ref() {
        if wants("geo_timezone_mismatch")
            && settings.timezone.as_deref() != Some(ident.timezone.as_str())
        {
            settings.timezone = Some(ident.timezone.clone());
            applied_fixes.push(format!(
                "Aligned timezone to Geo Identity ({})",
                ident.timezone
            ));
        }
        let expected_accept = format_identity_accept_language(ident);
        if wants("geo_language_mismatch")
            && settings.accept_languages.as_deref() != Some(expected_accept.as_str())
        {
            settings.accept_languages = Some(expected_accept.clone());
            applied_fixes.push(format!(
                "Aligned Accept-Language to Geo Identity ({expected_accept})"
            ));
        }
    } else if wants("proxy_geo_sync_disabled")
        && proxy.is_some()
        && settings.timezone.is_none()
        && !settings.auto_adjust_from_proxy_geo
    {
        settings.auto_adjust_from_proxy_geo = true;
        applied_fixes.push("Enabled automatic timezone & language sync from proxy country".into());
    }
    if wants("timezone_language_mismatch") && identity.is_none() {
        if let Some(m) = timezone_language_mismatch(&settings) {
            settings.accept_languages = Some(m.suggested_accept_language.clone());
            applied_fixes.push(format!(
                "Set Accept-Language to {} to match the {} timezone",
                m.suggested_accept_language, m.timezone
            ));
        }
    }

    // A User-Agent for another OS than this machine: switch it to the host
    // OS, and align WebGL/screen below to the host too so they don't pull the
    // other way. Only when no Geo Identity claims a different OS.
    let host = host_os();
    let mut target_os = resolve_target_os(&profile, identity.as_ref());
    if wants("ua_host_os_mismatch") {
        if let Some(finding) = ua_host_os_finding(&settings, identity.as_ref(), host) {
            if finding.auto_fixable {
                settings.user_agent = Some(coherent_os_blueprint(host).0.into());
                target_os = host;
                applied_fixes.push(format!(
                    "Updated User-Agent to a {host} Chrome 158 string to match this machine"
                ));
            }
        }
    }

    // 4. Headless UA leak & OS <-> WebGL parity & software renderer
    let ua_lower = settings
        .user_agent
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let renderer_lower = settings
        .webgl_renderer
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let vendor_lower = settings
        .webgl_vendor
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();

    let headless_ua_leak = ua_lower.contains("headless") && !settings.headless;
    let ua_version_stale = parse_chrome_major_ua(settings.user_agent.as_deref().unwrap_or_default())
        .is_some_and(|major| major < 120);
    let ua_os_mismatch = !ua_lower.is_empty() && detect_ua_os(&ua_lower) != Some(target_os);
    let gpu_os_mismatch = is_gpu_contradicting_os(target_os, &vendor_lower, &renderer_lower);
    let software_gpu = is_software_renderer(&renderer_lower);
    let incomplete_webgl = settings.webgl_vendor.is_some() ^ settings.webgl_renderer.is_some();

    let (default_ua, default_vendor, default_renderer, default_w, default_h) =
        coherent_os_blueprint(target_os);

    if (wants("headless_ua_leak") && headless_ua_leak)
        || (wants("ua_version_stale") && ua_version_stale)
        || (wants("ua_os_mismatch") && ua_os_mismatch)
    {
        settings.user_agent = Some(default_ua.into());
        applied_fixes.push(format!(
            "Updated User-Agent to coherent {target_os} Chrome 158 string"
        ));
    }
    if (wants("os_webgl_mismatch") && gpu_os_mismatch)
        || (wants("software_webgl_renderer") && software_gpu)
        || (wants("incomplete_webgl_pair") && incomplete_webgl)
    {
        settings.webgl_vendor = Some(default_vendor.into());
        settings.webgl_renderer = Some(default_renderer.into());
        applied_fixes.push(format!(
            "Aligned WebGL vendor/renderer to coherent {target_os} hardware ({default_vendor})"
        ));
    }

    // 5. Hardware concurrency & device memory normalization
    let valid_mem = matches!(settings.device_memory, Some(1 | 2 | 4 | 8));
    let valid_cores = matches!(settings.hardware_concurrency, Some(2..=64));
    if wants("invalid_hardware_specs") && !valid_cores {
        settings.hardware_concurrency = Some(8);
        applied_fixes.push("Normalized hardware_concurrency to 8 logical cores".into());
    }
    if wants("invalid_hardware_specs") && !valid_mem {
        settings.device_memory = Some(8);
        applied_fixes
            .push("Normalized device_memory to 8 GB (Chromium power-of-two bucket)".into());
    }

    // 6. Screen geometry coherence
    let is_mobile_ua =
        matches!(detect_ua_os(&ua_lower), Some("android" | "ios")) || ua_lower.contains("mobile");
    let (floor_w, floor_h) = if is_mobile_ua { (320, 480) } else { (800, 600) };
    let min_w = profile.geometry.max_width.max(floor_w);
    let min_h = profile.geometry.max_height.max(floor_h);
    let screen_ok = match (settings.screen_width, settings.screen_height) {
        (Some(w), Some(h)) => w >= min_w && h >= min_h,
        _ => false,
    };
    if wants("screen_bounds_incoherent") && !screen_ok {
        let fixed_w = default_w.max(min_w);
        let fixed_h = default_h.max(min_h);
        settings.screen_width = Some(fixed_w);
        settings.screen_height = Some(fixed_h);
        applied_fixes.push(format!(
            "Aligned screen resolution to {fixed_w}×{fixed_h} (>= window bounds)"
        ));
    }

    // 7. Per-profile deterministic 64-bit entropy seed & fleet anti-correlation
    let any_noise = settings.canvas_noise
        || settings.audio_noise
        || settings.client_rects_noise
        || settings.media_devices_spoof;
    if wants("entropy_defenses_incomplete") && !any_noise {
        settings.canvas_noise = true;
        settings.audio_noise = true;
        settings.client_rects_noise = true;
        settings.media_devices_spoof = true;
        applied_fixes
            .push("Enabled Canvas, Web Audio, ClientRects & MediaDevices entropy defenses".into());
    }
    let used_seeds: std::collections::HashSet<u64> =
        if wants("entropy_defenses_incomplete") || wants("duplicate_noise_seed") {
            service
                .list_profiles()
                .await?
                .into_iter()
                .filter(|other| other.id != *id)
                .filter_map(|other| other.settings.noise_seed)
                .collect()
        } else {
            std::collections::HashSet::new()
        };
    if wants("entropy_defenses_incomplete") && settings.noise_seed.is_none() {
        let seed = derive_unique_noise_seed(id, &used_seeds);
        settings.noise_seed = Some(seed);
        applied_fixes.push(format!(
            "Assigned persistent 64-bit profile noise seed ({seed})"
        ));
    } else if wants("duplicate_noise_seed")
        && settings
            .noise_seed
            .is_some_and(|seed| used_seeds.contains(&seed))
    {
        let seed = derive_unique_noise_seed(id, &used_seeds);
        settings.noise_seed = Some(seed);
        applied_fixes.push(format!(
            "Reassigned unique 64-bit noise_seed ({seed}) to eliminate sibling profile collision"
        ));
    }

    // Persist profile config updates if anything changed.
    if settings != profile.settings || proxy_required != profile.proxy_required {
        let spec = ProfileSpec {
            name: profile.name.clone(),
            color: Some(profile.color.as_str().to_string()),
            geometry: Some(profile.geometry),
            settings: Some(settings),
            proxy_id: Some(profile.proxy_id),
            identity_id: Some(profile.identity_id),
            proxy_required: Some(proxy_required),
        };
        profile = service.update_profile(id, spec).await?;
    }

    // 8. Selectively purge stale cross-IP WAF clearance tokens if detected.
    let mut purged_waf_tokens = 0usize;
    if wants("stale_waf_tokens") && before.storage.stale_waf_token_count() > 0 {
        if let Ok(purge) = crate::cookies::purge_waf_tokens(launcher, id).await {
            purged_waf_tokens = purge.purged.len();
            if purged_waf_tokens > 0 {
                applied_fixes.push(format!(
                    "Purged {purged_waf_tokens} stale WAF clearance token(s) (login cookies preserved)"
                ));
            }
        }
    }

    let after = audit_coherence(service, launcher, id).await?;
    Ok(CoherenceFixResult {
        profile,
        applied_fixes,
        purged_waf_tokens,
        before_score: before.score,
        after_score: after.score,
        report: after,
    })
}

fn collect_profile_audit_findings(
    profile: &Profile,
    proxy: Option<&ProxyView>,
    identity: Option<&GeoIdentity>,
    host_os: &str,
) -> Vec<CoherenceAuditFinding> {
    let mut out = Vec::new();
    let s = &profile.settings;

    // 1. Proxy leak lock
    if profile.proxy_id.is_some() && !profile.proxy_required {
        out.push(CoherenceAuditFinding {
            id: "proxy_required_disabled".into(),
            category: "network".into(),
            severity: "warning".into(),
            title: "Proxy Required leak lock is off".into(),
            detail: "A proxy is attached, but proxy_required is disabled; a detached proxy could silently fall back to your direct IP.".into(),
            auto_fixable: true,
            fix_action: Some("Enable proxy_required on this profile.".into()),
        });
    }

    // 2. SOCKS5 remote DNS leak warning
    if let Some(px) = proxy {
        if px.kind == ProxyKind::Socks5 && !px.socks_remote_dns {
            out.push(CoherenceAuditFinding {
                id: "socks_remote_dns_disabled".into(),
                category: "network".into(),
                severity: "warning".into(),
                title: "SOCKS5 remote DNS is disabled".into(),
                detail: "DNS queries may resolve locally instead of through the SOCKS5h tunnel."
                    .into(),
                auto_fixable: false,
                fix_action: None,
            });
        }
    }

    // 3. Geo Identity timezone / language coherence
    if let Some(ident) = identity {
        if let Some(prof_tz) = s.timezone.as_deref() {
            if !prof_tz.trim().is_empty() && prof_tz != ident.timezone {
                out.push(CoherenceAuditFinding {
                    id: "geo_timezone_mismatch".into(),
                    category: "geo".into(),
                    severity: "fatal".into(),
                    title: "Timezone contradicts Geo Identity".into(),
                    detail: format!(
                        "Browser timezone is '{prof_tz}' but attached Geo Identity specifies '{}'.",
                        ident.timezone
                    ),
                    auto_fixable: true,
                    fix_action: Some(format!("Sync browser timezone to '{}'.", ident.timezone)),
                });
            }
        }
        let expected_accept = format_identity_accept_language(ident);
        if let Some(prof_lang) = s.accept_languages.as_deref() {
            if !prof_lang.trim().is_empty()
                && !prof_lang
                    .to_ascii_lowercase()
                    .starts_with(&ident.language.to_ascii_lowercase())
            {
                out.push(CoherenceAuditFinding {
                    id: "geo_language_mismatch".into(),
                    category: "geo".into(),
                    severity: "warning".into(),
                    title: "Accept-Language disagrees with Geo Identity".into(),
                    detail: format!(
                        "Accept-Language is '{prof_lang}' while Geo Identity primary language is '{}'.",
                        ident.language
                    ),
                    auto_fixable: true,
                    fix_action: Some(format!("Sync Accept-Language to '{expected_accept}'.")),
                });
            }
        }
    } else if proxy.is_some() && s.timezone.is_none() && !s.auto_adjust_from_proxy_geo {
        out.push(CoherenceAuditFinding {
            id: "proxy_geo_sync_disabled".into(),
            category: "geo".into(),
            severity: "warning".into(),
            title: "No timezone or proxy geo-sync configured".into(),
            detail: "Proxy is attached without a Geo Identity, explicit timezone, or auto_adjust_from_proxy_geo.".into(),
            auto_fixable: true,
            fix_action: Some("Enable auto_adjust_from_proxy_geo to sync timezone & locale from proxy country.".into()),
        });
    }
    // Without a Geo Identity nothing above compares the timezone with the
    // language, so a New York timezone with German Accept-Language passed.
    if identity.is_none() {
        if let Some(m) = timezone_language_mismatch(s) {
            out.push(CoherenceAuditFinding {
                id: "timezone_language_mismatch".into(),
                category: "geo".into(),
                severity: "warning".into(),
                title: "Language doesn't fit the timezone".into(),
                detail: format!(
                    "Timezone '{}' is in {}, but Accept-Language starts with '{}', which isn't a usual language there.",
                    m.timezone, m.country, m.language_tag
                ),
                auto_fixable: true,
                fix_action: Some(format!(
                    "Set Accept-Language to '{}' to match the timezone (or change the timezone yourself).",
                    m.suggested_accept_language
                )),
            });
        }
    }

    // 4. Automation concealment
    if !s.hide_automation {
        out.push(CoherenceAuditFinding {
            id: "hide_automation_disabled".into(),
            category: "browser".into(),
            severity: "warning".into(),
            title: "Automation concealment is disabled".into(),
            detail: "navigator.webdriver and Chromium AutomationControlled flags remain exposed."
                .into(),
            auto_fixable: true,
            fix_action: Some("Enable hide_automation.".into()),
        });
    }

    // 5. Headless UA leak
    let ua_lower = s
        .user_agent
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if ua_lower.contains("headless") && !s.headless {
        out.push(CoherenceAuditFinding {
            id: "headless_ua_leak".into(),
            category: "browser".into(),
            severity: "fatal".into(),
            title: "Headless token in User-Agent".into(),
            detail: "User-Agent contains 'Headless' on a headful profile.".into(),
            auto_fixable: true,
            fix_action: Some("Replace with a coherent non-headless Chrome 158 User-Agent.".into()),
        });
    }
    if let Some(major) = parse_chrome_major_ua(s.user_agent.as_deref().unwrap_or_default()) {
        if major < 120 {
            out.push(CoherenceAuditFinding {
                id: "ua_version_stale".into(),
                category: "browser".into(),
                severity: "warning".into(),
                title: "Stale Chromium major version in User-Agent".into(),
                detail: format!(
                    "User-Agent claims Chrome/{major}, which drifts far behind modern Chromium TLS/HTTP2 and JS APIs."
                ),
                auto_fixable: true,
                fix_action: Some("Update User-Agent to a modern Chrome 158 string.".into()),
            });
        }
    }

    // 6. OS <-> WebGL GPU parity & software renderer
    let target_os = resolve_target_os(profile, identity);
    let vendor_lower = s
        .webgl_vendor
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let renderer_lower = s
        .webgl_renderer
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();

    if !ua_lower.is_empty() && detect_ua_os(&ua_lower) != Some(target_os) {
        out.push(CoherenceAuditFinding {
            id: "ua_os_mismatch".into(),
            category: "browser".into(),
            severity: "fatal".into(),
            title: "User-Agent OS contradicts Geo Identity".into(),
            detail: format!("User-Agent OS disagrees with target OS '{target_os}'."),
            auto_fixable: true,
            fix_action: Some(format!(
                "Update User-Agent to a coherent {target_os} Chrome 158 string."
            )),
        });
    }
    if let Some(finding) = ua_host_os_finding(s, identity, host_os) {
        out.push(finding);
    }
    if is_gpu_contradicting_os(target_os, &vendor_lower, &renderer_lower) {
        out.push(CoherenceAuditFinding {
            id: "os_webgl_mismatch".into(),
            category: "browser".into(),
            severity: "fatal".into(),
            title: "WebGL GPU contradicts profile OS".into(),
            detail: format!(
                "WebGL renderer '{}' is impossible on '{target_os}'.",
                s.webgl_renderer.as_deref().unwrap_or_default()
            ),
            auto_fixable: true,
            fix_action: Some(format!(
                "Align WebGL vendor/renderer to a coherent {target_os} hardware GPU."
            )),
        });
    }
    if is_software_renderer(&renderer_lower) {
        out.push(CoherenceAuditFinding {
            id: "software_webgl_renderer".into(),
            category: "browser".into(),
            severity: "fatal".into(),
            title: "Software WebGL renderer configured".into(),
            detail: "SwiftShader / llvmpipe / Basic Render Driver is a high-confidence automation signal.".into(),
            auto_fixable: true,
            fix_action: Some(format!("Replace with a hardware ANGLE renderer for {target_os}.")),
        });
    }
    if s.webgl_vendor.is_some() ^ s.webgl_renderer.is_some() {
        out.push(CoherenceAuditFinding {
            id: "incomplete_webgl_pair".into(),
            category: "browser".into(),
            severity: "warning".into(),
            title: "Incomplete WebGL vendor/renderer pair".into(),
            detail:
                "Only one of webgl_vendor or webgl_renderer is set, risking mismatched GPU strings."
                    .into(),
            auto_fixable: true,
            fix_action: Some("Populate matching WebGL vendor and renderer strings.".into()),
        });
    }

    // 7. Hardware cores & Chromium power-of-two memory bucket
    if !matches!(s.hardware_concurrency, Some(2..=64))
        || !matches!(s.device_memory, Some(1 | 2 | 4 | 8))
    {
        out.push(CoherenceAuditFinding {
            id: "invalid_hardware_specs".into(),
            category: "browser".into(),
            severity: "warning".into(),
            title: "Unset or non-standard CPU / RAM spec".into(),
            detail: format!(
                "hardware_concurrency={:?}, device_memory={:?} (Chromium reports 2..64 cores and 1/2/4/8 GB buckets).",
                s.hardware_concurrency, s.device_memory
            ),
            auto_fixable: true,
            fix_action: Some("Normalize hardware_concurrency to 8 cores and device_memory to 8 GB.".into()),
        });
    }

    // 8. Screen geometry coherence
    let is_mobile_ua =
        matches!(detect_ua_os(&ua_lower), Some("android" | "ios")) || ua_lower.contains("mobile");
    let (floor_w, floor_h) = if is_mobile_ua { (320, 480) } else { (800, 600) };
    let min_w = profile.geometry.max_width.max(floor_w);
    let min_h = profile.geometry.max_height.max(floor_h);
    let screen_ok = match (s.screen_width, s.screen_height) {
        (Some(w), Some(h)) => w >= min_w && h >= min_h,
        _ => false,
    };
    if !screen_ok {
        out.push(CoherenceAuditFinding {
            id: "screen_bounds_incoherent".into(),
            category: "browser".into(),
            severity: "warning".into(),
            title: "Screen dimensions missing or smaller than window".into(),
            detail: format!(
                "screen={:?}×{:?} while window geometry requires at least {min_w}×{min_h}.",
                s.screen_width, s.screen_height
            ),
            auto_fixable: true,
            fix_action: Some(
                "Align screen_width and screen_height to coherent OS desktop dimensions.".into(),
            ),
        });
    }

    // 9. Deterministic 64-bit entropy seed & noise defenses
    let any_noise =
        s.canvas_noise || s.audio_noise || s.client_rects_noise || s.media_devices_spoof;
    if !any_noise || s.noise_seed.is_none() {
        out.push(CoherenceAuditFinding {
            id: "entropy_defenses_incomplete".into(),
            category: "entropy".into(),
            severity: "info".into(),
            title: "Per-profile entropy noise seed not configured".into(),
            detail: "Enabling Canvas, Audio, ClientRects, and MediaDevices noise with a persistent 64-bit seed isolates this profile from sibling profiles on the same host.".into(),
            auto_fixable: true,
            fix_action: Some("Assign a persistent 64-bit noise_seed and enable Canvas/Audio/ClientRects/MediaDevices noise.".into()),
        });
    }

    out
}

fn evaluate_geo_alignment(
    profile: &Profile,
    proxy: Option<&ProxyView>,
    identity: Option<&GeoIdentity>,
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
    if let (Some(ident), Some(prof_lang)) = (identity, profile.settings.accept_languages.as_deref())
    {
        if !prof_lang.trim().is_empty()
            && !prof_lang
                .to_ascii_lowercase()
                .starts_with(&ident.language.to_ascii_lowercase())
        {
            return GeoLocaleAlignment::MinorDrift;
        }
    }
    if proxy.is_some() && tz.is_none() && !profile.settings.auto_adjust_from_proxy_geo {
        return GeoLocaleAlignment::MinorDrift;
    }
    if identity.is_none() && timezone_language_mismatch(&profile.settings).is_some() {
        return GeoLocaleAlignment::MinorDrift;
    }
    GeoLocaleAlignment::Aligned
}

/// The OS family of the machine Hollow runs on: what a site sees in the
/// TCP/IP stack of a direct connection, and in OS-level signals Chrome leaks.
fn host_os() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    }
}

/// G1 input: a User-Agent that names another OS than the host is a
/// transport contradiction. An unset or unrecognised UA is Chrome's own.
fn evaluate_transport_alignment(settings: &BrowserSettings, host_os: &str) -> TransportAlignment {
    let ua = settings
        .user_agent
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match detect_ua_os(&ua) {
        Some(os) if os != host_os => TransportAlignment::TcpOsMismatch,
        _ => TransportAlignment::AlignedOrUnprobed,
    }
}

fn os_display(os: &str) -> &'static str {
    match os {
        "macos" => "macOS",
        "windows" => "Windows",
        "android" => "Android",
        "ios" => "iOS",
        _ => "Linux",
    }
}

/// `ua_host_os_mismatch`: the User-Agent claims another OS than this machine.
/// Auto-fixable unless a Geo Identity deliberately claims that other OS, in
/// which case switching the UA would just trade one contradiction for another.
fn ua_host_os_finding(
    settings: &BrowserSettings,
    identity: Option<&GeoIdentity>,
    host_os: &str,
) -> Option<CoherenceAuditFinding> {
    let ua = settings
        .user_agent
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let ua_os = detect_ua_os(&ua)?;
    if ua_os == host_os {
        return None;
    }
    let identity_claims_ua_os = identity.is_some_and(|i| i.claimed_os.as_str() == ua_os);
    let (ua_name, host_name) = (os_display(ua_os), os_display(host_os));
    Some(CoherenceAuditFinding {
        id: "ua_host_os_mismatch".into(),
        category: "network".into(),
        severity: "warning".into(),
        title: "User-Agent OS doesn't match this machine".into(),
        detail: if identity_claims_ua_os {
            format!(
                "The User-Agent says {ua_name} (as the Geo Identity claims) but this machine runs {host_name}; a direct connection's TCP/IP stack and OS-level signals can show {host_name}."
            )
        } else {
            format!(
                "The User-Agent says {ua_name} but this machine runs {host_name}; a direct connection's TCP/IP stack and OS-level signals can show {host_name}."
            )
        },
        auto_fixable: !identity_claims_ua_os,
        fix_action: (!identity_claims_ua_os).then(|| {
            format!("Switch the User-Agent (and WebGL/screen) to a {host_name} Chrome 158 profile.")
        }),
    })
}

/// A timezone whose country doesn't usually speak the Accept-Language's
/// first language (e.g. `America/New_York` with `de-DE`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct TimezoneLanguageMismatch {
    timezone: String,
    country: &'static str,
    language_tag: String,
    suggested_accept_language: String,
}

/// IANA timezone -> (ISO country, languages commonly used there, first is
/// the default). Only zones we are sure of; anything else is not judged.
const TIMEZONE_LANGUAGES: &[(&str, &str, &[&str])] = &[
    ("America/New_York", "US", &["en", "es"]),
    ("America/Chicago", "US", &["en", "es"]),
    ("America/Denver", "US", &["en", "es"]),
    ("America/Phoenix", "US", &["en", "es"]),
    ("America/Los_Angeles", "US", &["en", "es"]),
    ("America/Anchorage", "US", &["en", "es"]),
    ("America/Detroit", "US", &["en", "es"]),
    ("America/Indiana/Indianapolis", "US", &["en", "es"]),
    ("Pacific/Honolulu", "US", &["en", "es"]),
    ("America/Toronto", "CA", &["en", "fr"]),
    ("America/Montreal", "CA", &["fr", "en"]),
    ("America/Vancouver", "CA", &["en", "fr"]),
    ("America/Edmonton", "CA", &["en", "fr"]),
    ("America/Winnipeg", "CA", &["en", "fr"]),
    ("America/Halifax", "CA", &["en", "fr"]),
    ("America/Mexico_City", "MX", &["es"]),
    ("America/Monterrey", "MX", &["es"]),
    ("America/Tijuana", "MX", &["es"]),
    ("America/Cancun", "MX", &["es"]),
    ("America/Sao_Paulo", "BR", &["pt"]),
    ("America/Argentina/Buenos_Aires", "AR", &["es"]),
    ("America/Bogota", "CO", &["es"]),
    ("America/Lima", "PE", &["es"]),
    ("America/Santiago", "CL", &["es"]),
    ("America/Caracas", "VE", &["es"]),
    ("Europe/London", "GB", &["en"]),
    ("Europe/Dublin", "IE", &["en", "ga"]),
    ("Europe/Berlin", "DE", &["de"]),
    ("Europe/Vienna", "AT", &["de"]),
    ("Europe/Zurich", "CH", &["de", "fr", "it", "rm"]),
    ("Europe/Paris", "FR", &["fr"]),
    ("Europe/Brussels", "BE", &["nl", "fr", "de"]),
    ("Europe/Amsterdam", "NL", &["nl"]),
    ("Europe/Luxembourg", "LU", &["lb", "fr", "de"]),
    ("Europe/Madrid", "ES", &["es", "ca", "eu", "gl"]),
    ("Europe/Lisbon", "PT", &["pt"]),
    ("Europe/Rome", "IT", &["it"]),
    ("Europe/Stockholm", "SE", &["sv"]),
    ("Europe/Oslo", "NO", &["nb", "no", "nn"]),
    ("Europe/Copenhagen", "DK", &["da"]),
    ("Europe/Helsinki", "FI", &["fi", "sv"]),
    ("Europe/Warsaw", "PL", &["pl"]),
    ("Europe/Prague", "CZ", &["cs"]),
    ("Europe/Budapest", "HU", &["hu"]),
    ("Europe/Bucharest", "RO", &["ro"]),
    ("Europe/Athens", "GR", &["el"]),
    ("Europe/Istanbul", "TR", &["tr"]),
    ("Europe/Kyiv", "UA", &["uk", "ru"]),
    ("Europe/Kiev", "UA", &["uk", "ru"]),
    ("Europe/Moscow", "RU", &["ru"]),
    ("Europe/Sofia", "BG", &["bg"]),
    ("Europe/Belgrade", "RS", &["sr"]),
    ("Europe/Zagreb", "HR", &["hr"]),
    ("Asia/Tokyo", "JP", &["ja"]),
    ("Asia/Seoul", "KR", &["ko"]),
    ("Asia/Shanghai", "CN", &["zh"]),
    ("Asia/Hong_Kong", "HK", &["zh", "en"]),
    ("Asia/Taipei", "TW", &["zh"]),
    ("Asia/Singapore", "SG", &["en", "zh", "ms", "ta"]),
    (
        "Asia/Kolkata",
        "IN",
        &[
            "hi", "en", "bn", "ta", "te", "mr", "gu", "kn", "ml", "pa", "ur",
        ],
    ),
    (
        "Asia/Calcutta",
        "IN",
        &[
            "hi", "en", "bn", "ta", "te", "mr", "gu", "kn", "ml", "pa", "ur",
        ],
    ),
    ("Asia/Dubai", "AE", &["ar", "en"]),
    ("Asia/Riyadh", "SA", &["ar"]),
    ("Asia/Jerusalem", "IL", &["he", "ar"]),
    ("Asia/Bangkok", "TH", &["th"]),
    ("Asia/Jakarta", "ID", &["id"]),
    ("Asia/Manila", "PH", &["en", "fil", "tl"]),
    ("Asia/Ho_Chi_Minh", "VN", &["vi"]),
    ("Asia/Kuala_Lumpur", "MY", &["ms", "en", "zh"]),
    ("Asia/Karachi", "PK", &["ur", "en"]),
    ("Australia/Sydney", "AU", &["en"]),
    ("Australia/Melbourne", "AU", &["en"]),
    ("Australia/Brisbane", "AU", &["en"]),
    ("Australia/Perth", "AU", &["en"]),
    ("Australia/Adelaide", "AU", &["en"]),
    ("Australia/Hobart", "AU", &["en"]),
    ("Australia/Darwin", "AU", &["en"]),
    ("Pacific/Auckland", "NZ", &["en", "mi"]),
    ("Africa/Johannesburg", "ZA", &["en", "af", "zu", "xh"]),
    ("Africa/Cairo", "EG", &["ar"]),
    ("Africa/Lagos", "NG", &["en"]),
    ("Africa/Nairobi", "KE", &["en", "sw"]),
    ("Africa/Casablanca", "MA", &["ar", "fr"]),
];

/// Compares the explicit timezone with the first Accept-Language entry.
/// A bare `en` is tolerated anywhere (it is the commonest browser default);
/// `en-US` in Tokyo is not. Unknown zones and unset fields are not judged.
fn timezone_language_mismatch(settings: &BrowserSettings) -> Option<TimezoneLanguageMismatch> {
    let tz = settings.timezone.as_deref()?.trim();
    let first = settings
        .accept_languages
        .as_deref()?
        .split(',')
        .next()?
        .split(';')
        .next()?
        .trim();
    if tz.is_empty() || first.is_empty() || first == "*" {
        return None;
    }
    let (_, country, langs) = TIMEZONE_LANGUAGES.iter().find(|(z, _, _)| *z == tz)?;
    let mut parts = first.split(['-', '_']);
    let lang = parts.next()?.to_ascii_lowercase();
    let region = parts
        .find(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_alphabetic()))
        .map(|p| p.to_ascii_uppercase());
    if langs.contains(&lang.as_str()) {
        return None;
    }
    if lang == "en" && region.is_none() {
        return None;
    }
    let default_lang = langs[0];
    Some(TimezoneLanguageMismatch {
        timezone: tz.to_string(),
        country,
        language_tag: first.to_string(),
        suggested_accept_language: format!("{default_lang}-{country},{default_lang}"),
    })
}

fn format_identity_accept_language(ident: &GeoIdentity) -> String {
    if ident.languages.is_empty() {
        return ident.language.clone();
    }
    let mut parts = Vec::with_capacity(ident.languages.len());
    for (idx, lang) in ident.languages.iter().enumerate() {
        if idx == 0 {
            parts.push(lang.clone());
        } else {
            let q = (10usize.saturating_sub(idx)).max(1);
            parts.push(format!("{lang};q=0.{q}"));
        }
    }
    parts.join(",")
}

fn detect_ua_os(ua_lower: &str) -> Option<&'static str> {
    if ua_lower.contains("iphone") || ua_lower.contains("ipad") || ua_lower.contains("ipod") {
        Some("ios")
    } else if ua_lower.contains("android") {
        Some("android")
    } else if ua_lower.contains("windows") {
        Some("windows")
    } else if ua_lower.contains("mac os x") || ua_lower.contains("macintosh") {
        Some("macos")
    } else if ua_lower.contains("linux") || ua_lower.contains("x11") {
        Some("linux")
    } else {
        None
    }
}

fn resolve_target_os(profile: &Profile, identity: Option<&GeoIdentity>) -> &'static str {
    if let Some(ident) = identity {
        let lower = format!("{:?}", ident.claimed_os).to_ascii_lowercase();
        if lower.contains("win") {
            return "windows";
        }
        if lower.contains("mac") || lower.contains("darwin") {
            return "macos";
        }
        if lower.contains("linux") {
            return "linux";
        }
    }
    if let Some(ua) = profile.settings.user_agent.as_deref() {
        if let Some(os) = detect_ua_os(&ua.to_ascii_lowercase()) {
            return os;
        }
    }
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    }
}

fn is_gpu_contradicting_os(target_os: &str, vendor_lower: &str, renderer_lower: &str) -> bool {
    if vendor_lower.is_empty() && renderer_lower.is_empty() {
        return false;
    }
    let gpu_apple = vendor_lower.contains("apple")
        || renderer_lower.contains("apple")
        || renderer_lower.contains("metal");
    let gpu_d3d = renderer_lower.contains("direct3d") || renderer_lower.contains("d3d11");
    match target_os {
        "windows" => gpu_apple,
        "macos" | "ios" => gpu_d3d,
        "linux" | "android" => gpu_apple || gpu_d3d,
        _ => false,
    }
}

fn is_software_renderer(renderer_lower: &str) -> bool {
    renderer_lower.contains("swiftshader")
        || renderer_lower.contains("llvmpipe")
        || renderer_lower.contains("basic render driver")
}

fn coherent_os_blueprint(target_os: &str) -> (&'static str, &'static str, &'static str, u32, u32) {
    match target_os {
        "windows" => (
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            "Google Inc. (Intel)",
            "ANGLE (Intel, Intel(R) UHD Graphics (0x000046A6) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            1920,
            1080,
        ),
        "linux" => (
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            "Google Inc. (Intel)",
            "ANGLE (Intel, Mesa Intel(R) UHD Graphics 630 (CFL GT2), OpenGL 4.6)",
            1920,
            1080,
        ),
        "android" => (
            "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Mobile Safari/537.36",
            "Google Inc. (ARM)",
            "ANGLE (ARM, Mali-G715-Immortalis MC7, OpenGL ES 3.2)",
            412,
            915,
        ),
        _ => (
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
            "Google Inc. (Apple)",
            "ANGLE (Apple, ANGLE Metal Renderer: Apple M2, Unspecified Version)",
            1512,
            982,
        ),
    }
}

fn parse_chrome_major_ua(ua: &str) -> Option<u32> {
    let pos = ua.find("Chrome/")?;
    let rest = &ua[pos + 7..];
    rest.split(['.', ' ', ';', ')']).next()?.parse::<u32>().ok()
}

fn derive_stable_noise_seed(id: &ProfileId) -> u64 {
    // FNV-1a 64-bit hash of the profile UUID so each profile gets a unique,
    // deterministic, non-zero seed without needing extra RNG dependencies.
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in id.as_uuid().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    if hash == 0 {
        0x9e3779b97f4a7c15
    } else {
        hash
    }
}

fn derive_unique_noise_seed(id: &ProfileId, used: &std::collections::HashSet<u64>) -> u64 {
    let mut candidate = derive_stable_noise_seed(id);
    while candidate == 0 || used.contains(&candidate) {
        // SplitMix64 step guarantees full 64-bit period and avoids sibling collisions.
        candidate = candidate.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = candidate;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        candidate = z ^ (z >> 31);
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;
    use hollow_core::{ClaimedOs, IdentityId};

    const WIN_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36";
    const MAC_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36";

    fn settings(ua: Option<&str>, tz: Option<&str>, lang: Option<&str>) -> BrowserSettings {
        BrowserSettings {
            user_agent: ua.map(Into::into),
            timezone: tz.map(Into::into),
            accept_languages: lang.map(Into::into),
            ..BrowserSettings::default()
        }
    }

    fn identity(os: ClaimedOs) -> GeoIdentity {
        GeoIdentity {
            id: IdentityId::new(),
            timezone: "Europe/Berlin".into(),
            timezone_offset_minutes: 60,
            language: "de-DE".into(),
            languages: vec!["de-DE".into(), "de".into()],
            latitude: 52.52,
            longitude: 13.40,
            accuracy_metres: 50,
            claimed_os: os,
        }
    }

    #[test]
    fn a_windows_user_agent_on_a_mac_host_is_flagged_and_vetoes_g1() {
        let s = settings(Some(WIN_UA), None, None);
        let finding = ua_host_os_finding(&s, None, "macos").expect("finding");
        assert_eq!(finding.id, "ua_host_os_mismatch");
        assert!(finding.auto_fixable);
        assert!(finding.detail.contains("Windows") && finding.detail.contains("macOS"));
        assert!(FIXABLE_FINDINGS.contains(&"ua_host_os_mismatch"));
        assert_eq!(
            evaluate_transport_alignment(&s, "macos"),
            TransportAlignment::TcpOsMismatch
        );
    }

    #[test]
    fn a_matching_or_unset_user_agent_is_not_flagged() {
        for s in [
            settings(Some(MAC_UA), None, None),
            settings(None, None, None),
        ] {
            assert!(ua_host_os_finding(&s, None, "macos").is_none());
            assert_eq!(
                evaluate_transport_alignment(&s, "macos"),
                TransportAlignment::AlignedOrUnprobed
            );
        }
        let s = settings(Some(WIN_UA), None, None);
        assert!(ua_host_os_finding(&s, None, "windows").is_none());
    }

    #[test]
    fn an_identity_that_claims_the_ua_os_keeps_the_finding_but_not_the_auto_fix() {
        let s = settings(Some(WIN_UA), None, None);
        let ident = identity(ClaimedOs::Windows);
        let finding = ua_host_os_finding(&s, Some(&ident), "macos").expect("finding");
        assert!(
            !finding.auto_fixable,
            "switching the UA would contradict the identity"
        );
        assert!(finding.fix_action.is_none());
        // An identity claiming the host OS doesn't protect the Windows UA.
        let ident = identity(ClaimedOs::Macos);
        assert!(
            ua_host_os_finding(&s, Some(&ident), "macos")
                .unwrap()
                .auto_fixable
        );
    }

    #[test]
    fn new_york_with_german_is_a_timezone_language_mismatch() {
        let s = settings(None, Some("America/New_York"), Some("de-DE,de;q=0.9"));
        let m = timezone_language_mismatch(&s).expect("mismatch");
        assert_eq!(m.country, "US");
        assert_eq!(m.language_tag, "de-DE");
        assert_eq!(m.suggested_accept_language, "en-US,en");
        assert!(FIXABLE_FINDINGS.contains(&"timezone_language_mismatch"));
    }

    #[test]
    fn languages_spoken_in_the_timezone_country_pass() {
        for (tz, lang) in [
            ("America/New_York", "en-US,en"),
            ("America/New_York", "es-US"),
            ("Europe/Berlin", "de-DE"),
            ("Europe/Zurich", "fr-CH"),
            ("America/Toronto", "fr-CA,fr"),
            ("Australia/Melbourne", "en-AU,en"),
            // A bare "en" is the commonest default anywhere.
            ("Asia/Tokyo", "en"),
            // Zones we don't know are not judged.
            ("Antarctica/Troll", "de-DE"),
        ] {
            let s = settings(None, Some(tz), Some(lang));
            assert_eq!(timezone_language_mismatch(&s), None, "{tz} + {lang}");
        }
        assert_eq!(
            timezone_language_mismatch(&settings(None, None, Some("de-DE"))),
            None
        );
        assert_eq!(
            timezone_language_mismatch(&settings(None, Some("Europe/Berlin"), None)),
            None
        );
    }

    #[test]
    fn a_regional_english_far_from_home_is_flagged() {
        let s = settings(None, Some("Asia/Tokyo"), Some("en-US,en;q=0.9"));
        let m = timezone_language_mismatch(&s).expect("mismatch");
        assert_eq!(m.suggested_accept_language, "ja-JP,ja");
    }

    #[test]
    fn host_matched_premade_stack_scores_ready_with_zero_findings() {
        let mut profile = Profile::new("mac-stack".into()).unwrap();
        profile.geometry = hollow_core::WindowGeometry {
            max_width: 1440,
            max_height: 900,
            min_width: Some(1440),
            min_height: Some(900),
        };
        profile.settings = BrowserSettings {
            headless: false,
            hide_automation: true,
            user_agent: Some(MAC_UA.into()),
            accept_languages: Some("en-US,en;q=0.9".into()),
            hardware_concurrency: Some(8),
            device_memory: Some(8),
            webgl_vendor: Some("Google Inc. (Apple)".into()),
            webgl_renderer: Some(
                "ANGLE (Apple, ANGLE Metal Renderer: Apple M2, Unspecified Version)".into(),
            ),
            screen_width: Some(1440),
            screen_height: Some(900),
            canvas_noise: true,
            audio_noise: true,
            client_rects_noise: true,
            media_devices_spoof: true,
            noise_seed: Some(0x1234_5678_9ABC_DEF0),
            ..BrowserSettings::default()
        };

        let findings = collect_profile_audit_findings(&profile, None, None, "macos");
        assert!(
            findings.is_empty(),
            "expected zero findings for host-matched pre-made stack, got: {findings:?}"
        );

        let transport = evaluate_transport_alignment(&profile.settings, "macos");
        assert_eq!(transport, TransportAlignment::AlignedOrUnprobed);
        let geo = evaluate_geo_alignment(&profile, None, None);
        assert_eq!(geo, GeoLocaleAlignment::Aligned);

        let report = evaluate_coherence(&CoherenceInput {
            has_proxy: false,
            proxy_required: false,
            observed_egress_ip: None,
            transport_alignment: transport,
            anonymizer_status: AnonymizerStatus::CleanOrUnprobed,
            geo_locale_alignment: geo,
            live_report: None,
            static_fatal_count: 0,
            static_warning_count: 0,
            storage: hollow_validator::coherence::StorageForensics {
                is_day_zero_cold: true,
                ..Default::default()
            },
            workspace_collision: WorkspaceIpCollision::default(),
            dbsc_cross_host_warning: false,
            billing_geo_aligned: None,
            recent_failed_attempts: None,
            human_cadence_or_3ds: None,
            card_term_override: None,
            audit_findings: findings,
            external_scores: Vec::new(),
        });
        assert_eq!(report.band, hollow_validator::coherence::CoherenceBand::Ready);
        assert!(
            report.score >= 75.0,
            "expected Ready score >= 75.0 even on Day-0 cold without proxy, got {}",
            report.score
        );
    }

    #[test]
    fn android_mobile_premade_stack_allows_mobile_screen_bounds_and_identifies_android() {
        let mut profile = Profile::new("pixel-stack".into()).unwrap();
        profile.geometry = hollow_core::WindowGeometry {
            max_width: 412,
            max_height: 915,
            min_width: None,
            min_height: None,
        };
        profile.settings = BrowserSettings {
            headless: false,
            hide_automation: true,
            user_agent: Some(
                "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Mobile Safari/537.36"
                    .into(),
            ),
            accept_languages: Some("en-US,en;q=0.9".into()),
            hardware_concurrency: Some(8),
            device_memory: Some(8),
            webgl_vendor: Some("Google Inc. (ARM)".into()),
            webgl_renderer: Some("ANGLE (ARM, Mali-G715-Immortalis MC7, OpenGL ES 3.2)".into()),
            screen_width: Some(412),
            screen_height: Some(915),
            canvas_noise: true,
            audio_noise: true,
            client_rects_noise: true,
            media_devices_spoof: true,
            noise_seed: Some(0x9E37_79B9_7F4A_7C15),
            ..BrowserSettings::default()
        };

        assert_eq!(
            detect_ua_os(&profile.settings.user_agent.as_deref().unwrap().to_ascii_lowercase()),
            Some("android")
        );
        let findings = collect_profile_audit_findings(&profile, None, None, "macos");
        assert!(
            !findings.iter().any(|f| f.id == "screen_bounds_incoherent"),
            "mobile 412x915 screen should not trigger desktop 800x600 screen_bounds_incoherent: {findings:?}"
        );
        assert!(
            !findings.iter().any(|f| f.id == "os_webgl_mismatch"),
            "Android Mali ANGLE GPU should not trigger os_webgl_mismatch: {findings:?}"
        );
        let host_mismatch = findings
            .iter()
            .find(|f| f.id == "ua_host_os_mismatch")
            .expect("expected cross-OS notice on macOS host");
        assert!(
            host_mismatch.detail.contains("Android"),
            "expected Android label, got: {}",
            host_mismatch.detail
        );
    }

    #[test]
    fn stale_chrome_user_agent_is_flagged_as_auto_fixable() {
        let mut profile = Profile::new("stale-ua".into()).unwrap();
        profile.settings.user_agent = Some(
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/98.0.4758.102 Safari/537.36"
                .into(),
        );
        let findings = collect_profile_audit_findings(&profile, None, None, "macos");
        let stale = findings
            .iter()
            .find(|f| f.id == "ua_version_stale")
            .expect("expected ua_version_stale finding for Chrome/98");
        assert!(stale.auto_fixable);
        assert!(FIXABLE_FINDINGS.contains(&"ua_version_stale"));
    }

    #[tokio::test]
    async fn duplicate_noise_seed_across_sibling_profiles_is_detected_and_auto_fixed() {
        let tmp = std::env::temp_dir().join(format!(
            "hollow-fleet-seed-{}-{}",
            std::process::id(),
            ProfileId::new()
        ));
        std::fs::create_dir_all(&tmp).unwrap();
        let secrets = std::sync::Arc::new(hollow_store::SecretBox::new(
            &hollow_store::MasterKey::from_bytes([5u8; 32]),
        ));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        let service = Service::new(
            conn,
            secrets,
            std::sync::Arc::new(crate::appearance::Appearance::transient()),
        );
        let launcher = Launcher::new(tmp.clone());

        let shared_seed = 0x5555_AAAA_1234_5678u64;
        let mut s_a = BrowserSettings::default();
        s_a.canvas_noise = true;
        s_a.noise_seed = Some(shared_seed);
        let a = service.create_profile("alpha".into()).await.unwrap();
        let a = service
            .update_profile(
                &a.id,
                ProfileSpec {
                    name: a.name.clone(),
                    color: None,
                    geometry: None,
                    settings: Some(s_a.clone()),
                    proxy_id: None,
                    identity_id: None,
                    proxy_required: None,
                },
            )
            .await
            .unwrap();
        let b = service.create_profile("beta".into()).await.unwrap();
        let b = service
            .update_profile(
                &b.id,
                ProfileSpec {
                    name: b.name.clone(),
                    color: None,
                    geometry: None,
                    settings: Some(s_a),
                    proxy_id: None,
                    identity_id: None,
                    proxy_required: None,
                },
            )
            .await
            .unwrap();

        let before = audit_coherence(&service, &launcher, &b.id).await.unwrap();
        let dup = before
            .audit_findings
            .iter()
            .find(|f| f.id == "duplicate_noise_seed")
            .expect("expected duplicate_noise_seed finding");
        assert!(dup.auto_fixable);
        assert!(dup.detail.contains("alpha"));

        let fixed = fix_coherence_finding(&service, &launcher, &b.id, "duplicate_noise_seed")
            .await
            .unwrap();
        let new_seed = fixed
            .profile
            .settings
            .noise_seed
            .expect("reassigned seed");
        assert_ne!(new_seed, shared_seed);
        assert_ne!(new_seed, a.settings.noise_seed.unwrap());
        assert!(
            !fixed
                .report
                .audit_findings
                .iter()
                .any(|f| f.id == "duplicate_noise_seed"),
            "finding must clear after reassigning unique seed"
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
