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

use hollow_core::{GeoIdentity, Profile, ProfileId, ProxyKind};
use hollow_validator::coherence::{
    accept_language_missing_base_tag, evaluate_coherence, inspect_storage, waf_clearance_vendor,
    AmiUniqueSnapshot, AnonymizerStatus, CoherenceAuditFinding, CoherenceInput, CoherenceReport,
    GeoLocaleAlignment, TransportAlignment, WafTokenFinding, WorkspaceIpCollision,
};
use hollow_validator::{collect::collect, Expectation, Report, Severity};

use crate::launch::Launcher;
use crate::service::{ApiError, ProfileSpec, ProxyView, Service};

/// Canonical public fingerprint test URL probed inside the profile's own browser.
pub const AMIUNIQUE_FINGERPRINT_URL: &str = "https://amiunique.org/fingerprint";

/// Options controlling [`audit_coherence_with_options`].
#[derive(Debug, Clone)]
pub struct CoherenceAuditOptions {
    /// When `true` (default), includes `https://amiunique.org/fingerprint`
    /// verification inside the profile's own browser when running (traversing
    /// the profile's proxy and overrides) and records offline AmIUnique
    /// status when stopped.
    pub include_amiunique: bool,
    /// Optional explicit payment card preset ID or alias to evaluate against
    /// this profile for gates `G8`–`G10` and `CardTerm` (when omitted, any card
    /// bound to `profile_id` or used in recent `card_transactions` is evaluated).
    pub card_preset_id: Option<String>,
}

impl Default for CoherenceAuditOptions {
    fn default() -> Self {
        Self {
            include_amiunique: true,
            card_preset_id: None,
        }
    }
}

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
    /// cleanip.io reading of the profile's exit IP, when the health check ran it.
    /// Omitted when this report was built without that lookup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanip: Option<hollow_validator::cleanip::CleanIpAssessment>,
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
    inspect_with_profile(launcher, id, None, None).await
}

/// Like [`inspect`], using `profile` and `identity` to supply target OS,
/// headless expectation, and proxy status when inspecting cross-process leased
/// browsers that were started before the current server process booted.
pub async fn inspect_with_profile(
    launcher: &Launcher,
    id: &ProfileId,
    profile: Option<&Profile>,
    identity: Option<&GeoIdentity>,
) -> Result<FingerprintReport, FingerprintError> {
    let port = launcher
        .debug_port(id)
        .await
        .ok_or(FingerprintError::NotRunning)?;

    let target = crate::agent::attach_active_with_backoff(port)
        .await
        .map_err(|e| FingerprintError::Attach(e.to_string()))?;
    let client = hollow_cdp::CdpClient::connect(&target.ws_url)
        .await
        .map_err(|e| FingerprintError::Attach(e.to_string()))?;

    let pinned_major = crate::launch::pinned_engine_major(launcher.data_root());
    let live_major = if pinned_major.is_none() {
        detect_live_engine_major(&client).await
    } else {
        None
    };
    let mut snapshot = collect(&client).await;
    if snapshot.is_err() {
        // Retry once if the active tab was mid-navigation (`Execution context was destroyed`).
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        snapshot = collect(&client).await;
    }
    client.close().await;
    let mut snapshot = snapshot.map_err(|e| FingerprintError::Collect(e.to_string()))?;
    if snapshot.is_secure_context == Some(false) {
        if let Some(secure_snap) = collect_in_ephemeral_secure_context(port).await {
            // Preserve the active tab's visual viewport width if one was measured on a
            // real window while upgrading SecureContext-only fields (`userAgentData`,
            // `deviceMemory`, `navigator.gpu`).
            let orig_vw = snapshot.visual_viewport_width;
            snapshot = secure_snap;
            if snapshot.visual_viewport_width.is_none() {
                snapshot.visual_viewport_width = orig_vw;
            }
        }
    }

    let mut expectation = Expectation::default();
    if let Some((expected_os, headless_expected)) = launcher.expected_environment(id).await {
        expectation.host_os = expected_os;
        expectation.headless_expected = headless_expected;
    } else if let Some(prof) = profile {
        expectation.host_os = resolve_target_os(prof, identity).to_string();
        expectation.headless_expected = prof.settings.headless;
    }
    expectation.engine_major = pinned_major.or(live_major);
    expectation.proxied =
        launcher.has_live_proxy(*id) || profile.is_some_and(|p| p.proxy_id.is_some());
    let report = hollow_validator::check(&snapshot, &expectation);

    Ok(FingerprintReport {
        fatal_count: report.count_at(Severity::Fatal),
        warning_count: report.count_at(Severity::Warning),
        info_count: report.count_at(Severity::Info),
        worst_severity: report.worst(),
        cleanip: None,
        verified: true,
        report,
    })
}

async fn detect_live_engine_major(client: &hollow_cdp::CdpClient) -> Option<u32> {
    let v = client
        .send("Browser.getVersion", serde_json::json!({}))
        .await
        .ok()?;
    if let Some(prod) = v.get("product").and_then(|p| p.as_str()) {
        if let Some((_, ver)) = prod.split_once('/') {
            if let Ok(major) = ver.split('.').next().unwrap_or("").trim().parse::<u32>() {
                if major > 0 {
                    return Some(major);
                }
            }
        }
    }
    if let Some(ua) = v.get("userAgent").and_then(|u| u.as_str()) {
        return parse_chrome_major_from_ua(&ua.to_ascii_lowercase());
    }
    None
}

async fn probe_live_engine_major_on_port(port: u16) -> Option<u32> {
    let target = hollow_cdp::attach_first_page(port, std::time::Duration::from_millis(500))
        .await
        .ok()?;
    let client = hollow_cdp::CdpClient::connect(&target.ws_url).await.ok()?;
    let major = detect_live_engine_major(&client).await;
    client.close().await;
    major
}

/// Evaluates [`hollow_validator::collect::collect`] inside an ephemeral background
/// `https://fp-probe.hollow.invalid/` target fulfilled locally via CDP `Fetch`
/// interception (zero DNS or external network/proxy traffic) when the user's
/// currently active tab is a non-`[SecureContext]` document such as `about:blank`
/// or plain `http://`.
///
/// Without a `SecureContext`, Blink hides `[SecureContext]` IDL attributes
/// (`navigator.userAgentData`, `navigator.deviceMemory`, `navigator.gpu`), which
/// would otherwise leave Client Hints, memory, and WebGPU checks unevaluated.
async fn collect_in_ephemeral_secure_context(port: u16) -> Option<hollow_validator::Snapshot> {
    let info = hollow_cdp::browser_endpoint(port).await.ok()?;
    let browser_client = hollow_cdp::CdpClient::connect(&info.websocket_url)
        .await
        .ok()?;
    let created = browser_client
        .send(
            "Target.createTarget",
            serde_json::json!({ "url": "about:blank", "background": true }),
        )
        .await
        .ok()?;
    let Some(target_id) = created
        .get("targetId")
        .and_then(|v| v.as_str())
        .map(str::to_string)
    else {
        browser_client.close().await;
        return None;
    };

    // Give `OverrideWatch` (if active) a brief window to finish its initial
    // `Target.setAutoAttach` pass on the background target before navigating.
    tokio::time::sleep(std::time::Duration::from_millis(45)).await;

    let snap_opt = async {
        let targets = hollow_cdp::list_targets(port).await.ok()?;
        let ws_url = targets
            .into_iter()
            .find(|t| t.id == target_id)
            .map(|t| t.websocket_url)?;
        let page_client = hollow_cdp::CdpClient::connect(&ws_url).await.ok()?;
        let mut paused_rx = page_client.subscribe("Fetch.requestPaused").await;
        let _ = page_client.send("Page.enable", serde_json::json!({})).await;
        if page_client
            .send(
                "Fetch.enable",
                serde_json::json!({
                    "patterns": [{ "urlPattern": "https://fp-probe.hollow.invalid/*" }]
                }),
            )
            .await
            .is_err()
        {
            page_client.close().await;
            return None;
        }
        let fulfill_client = page_client.clone();
        let fulfill_task = tokio::spawn(async move {
            while let Ok(Some(ev)) =
                tokio::time::timeout(std::time::Duration::from_millis(1200), paused_rx.recv()).await
            {
                let Some(req_id) = ev.params.get("requestId").and_then(|v| v.as_str()) else {
                    continue;
                };
                let _ = fulfill_client
                    .send(
                        "Fetch.fulfillRequest",
                        serde_json::json!({
                            "requestId": req_id,
                            "responseCode": 200,
                            "responseHeaders": [
                                { "name": "Content-Type", "value": "text/html; charset=utf-8" }
                            ],
                            "body": "PCFkb2N0eXBlIGh0bWw+PGh0bWw+PGhlYWQ+PG1ldGEgbmFtZT0idmlld3BvcnQiIGNvbnRlbnQ9IndpZHRoPWRldmljZS13aWR0aCwgaW5pdGlhbC1zY2FsZT0xIj48L2hlYWQ+PGJvZHk+PC9ib2R5PjwvaHRtbD4="
                        }),
                    )
                    .await;
                break;
            }
        });
        let nav_ok = tokio::time::timeout(
            std::time::Duration::from_millis(1500),
            page_client.send(
                "Page.navigate",
                serde_json::json!({ "url": "https://fp-probe.hollow.invalid/" }),
            ),
        )
        .await
        .is_ok_and(|r| r.is_ok());
        let _ = fulfill_task.await;
        let res = if nav_ok {
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            collect(&page_client).await.ok()
        } else {
            None
        };
        let _ = page_client
            .send("Fetch.disable", serde_json::json!({}))
            .await;
        page_client.close().await;
        res
    }
    .await;

    let _ = browser_client
        .send(
            "Target.closeTarget",
            serde_json::json!({ "targetId": target_id }),
        )
        .await;
    browser_client.close().await;
    snap_opt
}

/// Runs the 4-Pillar, 10-Gate Multiplicative Coherence & Hygiene Audit for a profile,
/// including `amiunique.org/fingerprint` verification by default.
pub async fn audit_coherence(
    service: &Service,
    launcher: &Launcher,
    id: &ProfileId,
) -> Result<CoherenceReport, ApiError> {
    audit_coherence_with_options(service, launcher, id, CoherenceAuditOptions::default()).await
}

/// Runs the 4-Pillar, 10-Gate Multiplicative Coherence & Hygiene Audit with explicit options.
///
/// Works offline (pre-launch) without requiring the browser to be running, and
/// automatically folds in live CDP validator findings, live jar WAF cookies, and
/// (when `opts.include_amiunique` is `true`) live browser-routed
/// `https://amiunique.org/fingerprint` verification when the profile is running.
pub async fn audit_coherence_with_options(
    service: &Service,
    launcher: &Launcher,
    id: &ProfileId,
    opts: CoherenceAuditOptions,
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
    let mut workspace_collision = WorkspaceIpCollision {
        shared_endpoint,
        colliding_profiles: colliding,
        is_cgnat: false,
    };

    // --- Stage-0 IP Class & Persisted Wire Echo Telemetry (L1 / L2 / G2 / G6) ---
    let mut transport_alignment = TransportAlignment::AlignedOrUnprobed;
    let mut anonymizer_status = AnonymizerStatus::CleanOrUnprobed;
    let mut extra_findings: Vec<CoherenceAuditFinding> = Vec::new();

    let mut saved_probe = match profile.proxy_id {
        Some(pid) => service.get_proxy_probe(&pid).await.ok().flatten(),
        None => None,
    };
    if opts.include_amiunique {
        if let Some(pid) = profile.proxy_id {
            let has_tz =
                extract_probed_iana_timezone(saved_probe.as_ref().and_then(|r| r.egress.as_ref()))
                    .is_some();
            if !has_tz {
                if let Ok(Ok(fresh)) = tokio::time::timeout(
                    std::time::Duration::from_secs(5),
                    service.test_proxy(&pid, None),
                )
                .await
                {
                    if let Some(eg) = fresh.egress.as_ref() {
                        launcher.set_running_observed_egress(id, eg.clone()).await;
                        saved_probe = Some(fresh);
                    }
                }
            }
        }
    }
    let probed_egress = saved_probe.as_ref().and_then(|r| r.egress.as_ref());
    let effective_ip_class = saved_probe
        .as_ref()
        .and_then(|r| r.ip_class.or_else(|| r.egress.as_ref().map(|e| e.ip_class)))
        .or_else(|| {
            profile
                .observed_egress_ip
                .as_deref()
                .map(|ip| hollow_proxy::classify_egress(ip, None).ip_class)
        });
    if let Some(ip_class) = effective_ip_class {
        if ip_class.is_shared_carrier_nat() {
            workspace_collision.is_cgnat = true;
            anonymizer_status = AnonymizerStatus::LowConfidenceCgnat;
        } else if ip_class.is_high_risk_anonymizer_or_hosting() {
            anonymizer_status = AnonymizerStatus::HighRiskProxyOrDatacenter;
            extra_findings.push(CoherenceAuditFinding {
                id: "egress_hosting_or_anonymizer".into(),
                category: "network".into(),
                severity: "warning".into(),
                title: format!("Exit IP classified as {}", ip_class.label()),
                detail: format!(
                    "Stage-0 offline IP/ASN classification marked this exit as {}. Strict anti-bot surfaces score datacenter, VPN, and Tor ASNs lower than residential or mobile exits.",
                    ip_class.label()
                ),
                auto_fixable: false,
                fix_action: None,
            });
        }
    }
    if let Some(wire) = saved_probe.as_ref().and_then(|r| r.wire.as_ref()) {
        if wire.tls_version.as_deref() == Some("TLSv1_2") {
            transport_alignment = TransportAlignment::TlsOrPqSpoofFail;
            extra_findings.push(CoherenceAuditFinding {
                id: "wire_legacy_tls12".into(),
                category: "network".into(),
                severity: "fatal".into(),
                title: "Proxy tunnel negotiated legacy TLS 1.2".into(),
                detail: "Modern desktop Chrome negotiates TLS 1.3 + post-quantum key shares; TLS 1.2 on the tunnel indicates proxy TLS interception or downgrade.".into(),
                auto_fixable: false,
                fix_action: None,
            });
        }
        if let Some(ja4) = wire
            .echo_ja4
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let ja4_lower = ja4.to_ascii_lowercase();
            if ja4_lower.starts_with("t12")
                || ja4_lower.starts_with("t11")
                || ja4_lower.starts_with("t10")
                || ja4_lower.contains("_00_")
            {
                transport_alignment = TransportAlignment::TlsOrPqSpoofFail;
                extra_findings.push(CoherenceAuditFinding {
                    id: "wire_ja4_mismatch".into(),
                    category: "network".into(),
                    severity: "fatal".into(),
                    title: "Echo JA4 wire fingerprint contradicts modern Chromium".into(),
                    detail: format!(
                        "Observed echo JA4 '{ja4}' lacks TLS 1.3 or ALPN framing expected for desktop Chrome."
                    ),
                    auto_fixable: false,
                    fix_action: None,
                });
            }
        }
        if let Some(cipher) = wire.tls_cipher.as_deref().filter(|s| !s.is_empty()) {
            let cu = cipher.to_ascii_uppercase();
            if !cu.contains("AES") && !cu.contains("CHACHA20") {
                extra_findings.push(CoherenceAuditFinding {
                    id: "wire_non_aead_cipher".into(),
                    category: "network".into(),
                    severity: "warning".into(),
                    title: "Non-AEAD TLS cipher observed on proxy probe".into(),
                    detail: format!("Observed cipher '{cipher}' differs from BoringSSL AES-GCM / ChaCha20-Poly1305 suites."),
                    auto_fixable: false,
                    fix_action: None,
                });
            }
        }
        if wire.multi_hop_rtt_suspect {
            extra_findings.push(CoherenceAuditFinding {
                id: "multi_hop_rtt_suspect".into(),
                category: "network".into(),
                severity: "warning".into(),
                title: "Elevated tunnel round-trip latency ratio".into(),
                detail: format!(
                    "Tunnel round-trip ({:?} ms) is disproportionately higher than proxy connect ({:?} ms), characteristic of slow multi-hop backconnect relays.",
                    wire.round_trip_ms, wire.connect_ms
                ),
                auto_fixable: false,
                fix_action: None,
            });
        }
    }

    if let (Some(exp_ip), Some(obs_ip)) = (
        proxy
            .as_ref()
            .and_then(|p| p.expected_ip.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        profile
            .observed_egress_ip
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
    ) {
        if exp_ip != obs_ip {
            extra_findings.push(CoherenceAuditFinding {
                id: "egress_ip_rotated".into(),
                category: "network".into(),
                severity: "warning".into(),
                title: "Observed egress IP rotated from expected proxy IP".into(),
                detail: format!(
                    "Last observed exit IP ({obs_ip}) differs from proxy expected_ip ({exp_ip}); ensure stale WAF tokens are purged."
                ),
                auto_fixable: !profile.settings.auto_purge_waf_on_egress_change,
                fix_action: (!profile.settings.auto_purge_waf_on_egress_change)
                    .then(|| "Enable automatic WAF purge on egress IP rotation.".into()),
            });
        }
    }

    if profile.proxy_id.is_some() && !profile.settings.auto_purge_waf_on_egress_change {
        extra_findings.push(CoherenceAuditFinding {
            id: "auto_waf_purge_disabled".into(),
            category: "storage".into(),
            severity: "info".into(),
            title: "Auto WAF purge on IP rotation is off".into(),
            detail: "Enabling automatic WAF token purge clears stale Cloudflare/DataDome/Akamai clearance cookies whenever the proxy exit IP changes on launch.".into(),
            auto_fixable: true,
            fix_action: Some("Enable auto_purge_waf_on_egress_change".into()),
        });
    }

    // --- Lifecycle State & Live G9 Velocity / Cooldown Wiring ---
    let velocity = service
        .summarize_profile_velocity(id)
        .await
        .unwrap_or_default();
    let in_active_cooldown = profile.lifecycle_state
        == hollow_core::ProfileLifecycleState::Cooldown
        && profile
            .cooldown_until
            .as_deref()
            .and_then(|s| {
                time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).ok()
            })
            .is_some_and(|until| until > time::OffsetDateTime::now_utc());
    let unrecovered_failures = velocity.consecutive_failed_events_1h;
    let mut card_term_override = None;
    if profile.lifecycle_state == hollow_core::ProfileLifecycleState::Burned {
        card_term_override = Some(0.0);
        extra_findings.push(CoherenceAuditFinding {
            id: "profile_lifecycle_burned".into(),
            category: "storage".into(),
            severity: "fatal".into(),
            title: "Profile is marked Burned".into(),
            detail: "This profile's lifecycle state is Burned; retire or replace it rather than reusing its session jar.".into(),
            auto_fixable: false,
            fix_action: None,
        });
    } else if in_active_cooldown {
        extra_findings.push(CoherenceAuditFinding {
            id: "profile_in_cooldown".into(),
            category: "storage".into(),
            severity: "warning".into(),
            title: "Profile is in active velocity cooldown".into(),
            detail: format!(
                "Cooldown active until {}. Run Auto-Fix Coherence to clear the cooldown early or wait for expiry.",
                profile.cooldown_until.as_deref().unwrap_or("soon")
            ),
            auto_fixable: true,
            fix_action: Some(
                "Clear velocity cooldown window and reset transient failure streak".into(),
            ),
        });
    } else if unrecovered_failures > 0 {
        extra_findings.push(CoherenceAuditFinding {
            id: "attempt_velocity_cooldown".into(),
            category: "network".into(),
            severity: if unrecovered_failures >= 3 {
                "fatal".into()
            } else {
                "warning".into()
            },
            title: format!(
                "Attempt velocity cooldown ({unrecovered_failures} unrecovered failed attempt{})",
                if unrecovered_failures == 1 { "" } else { "s" }
            ),
            detail: "Recent consecutive launch or browser failures triggered Gate G9 velocity dampening. Launch cleanly or run Auto-Fix Coherence to clear the flag.".into(),
            auto_fixable: true,
            fix_action: Some(
                "Clear attempt velocity cooldown flag and reset transient failure counter".into(),
            ),
        });
    }
    let recent_profile_failures = if in_active_cooldown {
        Some(unrecovered_failures.max(3))
    } else if unrecovered_failures > 0 {
        Some(unrecovered_failures)
    } else {
        None
    };

    // --- Card Layer Gates G8 (Billing Geo), G9 (Card Velocity), G10 (3DS/Cadence) & CardTerm ---
    let card_eval = evaluate_card_layer_for_profile(
        service,
        &profile,
        proxy.as_ref(),
        identity.as_ref(),
        probed_egress,
        opts.card_preset_id.as_deref(),
    )
    .await;
    extra_findings.extend(card_eval.findings);
    if let Some(ct) = card_eval.card_term_override {
        card_term_override = Some(card_term_override.map_or(ct, |prev: f64| prev.min(ct)));
    }
    let recent_failed_attempts = match (recent_profile_failures, card_eval.recent_failed_attempts) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    let billing_geo_aligned = card_eval.billing_geo_aligned;
    let human_cadence_or_3ds = card_eval.human_cadence_or_3ds;

    // --- Thorough Static Browser, Network, Geo & Entropy Hygiene Audit ---
    let live_port = launcher.debug_port(id).await;
    let engine_major = match crate::launch::pinned_engine_major(launcher.data_root()) {
        Some(m) => Some(m),
        None => match live_port {
            Some(port) => probe_live_engine_major_on_port(port).await,
            None => None,
        },
    };
    let mut audit_findings = collect_profile_audit_findings(
        &profile,
        proxy.as_ref(),
        identity.as_ref(),
        probed_egress,
        engine_major,
    );
    let crowd_similarity_pct = estimate_crowd_similarity(&profile, identity.as_ref());
    if crowd_similarity_pct < 25.0 {
        extra_findings.push(CoherenceAuditFinding {
            id: "rare_blueprint_combo".into(),
            category: "entropy".into(),
            severity: "warning".into(),
            title: format!(
                "Rare hardware/screen combination ({crowd_similarity_pct:.0}% crowd blend)"
            ),
            detail: "Uncommon CPU core count, memory bucket, or non-standard screen resolution places this profile in the rarest <25% tier.".into(),
            auto_fixable: true,
            fix_action: Some(
                "Normalize CPU cores, RAM bucket, and screen resolution to a mainstream OS blueprint."
                    .into(),
            ),
        });
    }
    audit_findings.extend(extra_findings);
    let static_fatal_count = audit_findings
        .iter()
        .filter(|f| f.category == "browser" && f.severity == "fatal")
        .count();
    let static_warning_count = audit_findings
        .iter()
        .filter(|f| (f.category == "browser" || f.category == "entropy") && f.severity == "warning")
        .count();

    // If the profile is running, collect live CDP validator snapshot first so
    // Gate G3 can also verify the effective browser timezone against proxy/locale
    // even when `profile.settings.timezone` is unset.
    let mut live_report = None;
    if live_port.is_some() {
        if let Ok(fp) = inspect_with_profile(launcher, id, Some(&profile), identity.as_ref()).await
        {
            live_report = Some(fp.report);
        }
    }
    let live_observed_tz = live_report
        .as_ref()
        .and_then(|r| r.snapshot.timezone.as_deref())
        .map(str::trim)
        .filter(|t| !t.is_empty());

    // --- Gate G3: Geo / Timezone / Locale Alignment ---
    let mut geo_locale_alignment = evaluate_geo_alignment(
        &profile,
        proxy.as_ref(),
        identity.as_ref(),
        probed_egress,
        live_observed_tz,
    );
    if profile.settings.timezone.is_none() && identity.is_none() {
        if let Some(live_tz) = live_observed_tz {
            if let Some(want_tz) = extract_probed_iana_timezone(probed_egress) {
                if !live_tz.eq_ignore_ascii_case(&want_tz)
                    && !audit_findings
                        .iter()
                        .any(|f| f.id == "proxy_timezone_city_mismatch")
                {
                    let place = format_egress_place(probed_egress);
                    audit_findings.push(CoherenceAuditFinding {
                        id: "proxy_timezone_city_mismatch".into(),
                        category: "geo".into(),
                        severity: "fatal".into(),
                        title: format!(
                            "Live browser timezone '{live_tz}' disagrees with proxy exit timezone '{want_tz}'"
                        ),
                        detail: format!(
                            "Profile timezone is unset, leaking host timezone '{live_tz}' while proxy exit resolves to {place} ({want_tz})."
                        ),
                        auto_fixable: true,
                        fix_action: Some(format!(
                            "Pin browser timezone to proxy exit IANA zone '{want_tz}'."
                        )),
                    });
                }
            } else if let (Some(tz_cc), Some(lang_cc)) = (
                infer_country_from_iana_timezone(live_tz),
                extract_primary_accept_language_country(
                    profile.settings.accept_languages.as_deref(),
                ),
            ) {
                if !tz_cc.eq_ignore_ascii_case(&lang_cc) {
                    if geo_locale_alignment == GeoLocaleAlignment::Aligned {
                        geo_locale_alignment = GeoLocaleAlignment::MinorDrift;
                    }
                    audit_findings.push(CoherenceAuditFinding {
                        id: "live_timezone_locale_mismatch".into(),
                        category: "geo".into(),
                        severity: "warning".into(),
                        title: format!(
                            "Unpinned timezone leaks '{live_tz}' ({tz_cc}) under '{lang_cc}' Accept-Language"
                        ),
                        detail: format!(
                            "Profile timezone is unset, exposing host timezone '{live_tz}' ({tz_cc}) while Accept-Language claims region '{lang_cc}'."
                        ),
                        auto_fixable: true,
                        fix_action: Some(
                            "Pin an IANA timezone matching the profile's configured language region."
                                .into(),
                        ),
                    });
                }
            }
        }
    }

    // --- Gate G5: Read-Only Offline SQLite/LevelDB & WAF Token Forensics ---
    let user_data_dir = launcher
        .data_root()
        .join("profiles")
        .join(id.to_string())
        .join("data");
    let expected_ip = proxy.as_ref().and_then(|p| p.expected_ip.as_deref());
    let observed_ip = profile.observed_egress_ip.as_deref();
    let mut storage = inspect_storage(&user_data_dir, expected_ip, observed_ip);

    let mut amiunique = None;
    if let Some(port) = live_port {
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
        if opts.include_amiunique {
            amiunique = Some(probe_amiunique_via_browser(port, &profile.settings).await);
        }
    } else if opts.include_amiunique {
        amiunique = Some(AmiUniqueSnapshot {
            checked: false,
            reachable: false,
            url: AMIUNIQUE_FINGERPRINT_URL.into(),
            error: Some(
                "Browser is stopped — offline AmIUnique header/JS parity rules were evaluated; launch the profile to run live amiunique.org verification through its proxy route."
                    .into(),
            ),
            ..Default::default()
        });
    }

    let known_exit = probed_egress
        .map(|e| e.ip.clone())
        .or_else(|| profile.observed_egress_ip.clone());
    let cleanip_assessment = crate::cleanip::assess_profile(service, &profile, known_exit).await;

    let input = CoherenceInput {
        has_proxy: profile.proxy_id.is_some(),
        proxy_required: profile.proxy_required,
        observed_egress_ip: profile.observed_egress_ip.clone(),
        transport_alignment,
        anonymizer_status,
        geo_locale_alignment,
        live_report,
        amiunique,
        static_fatal_count,
        static_warning_count,
        storage,
        workspace_collision,
        dbsc_cross_host_warning: false,
        billing_geo_aligned,
        recent_failed_attempts,
        human_cadence_or_3ds,
        card_term_override,
        crowd_similarity_pct: Some(crowd_similarity_pct),
        audit_findings,
    };

    let mut report = evaluate_coherence(&input);
    attach_cleanip(&mut report, cleanip_assessment);
    let _ = service.record_matrix_run(id, &report).await;
    if report.band == hollow_validator::coherence::CoherenceBand::Ready
        && matches!(
            profile.lifecycle_state,
            hollow_core::ProfileLifecycleState::Quarantined
                | hollow_core::ProfileLifecycleState::Cooldown
        )
    {
        let _ = service
            .set_profile_lifecycle_state(id, hollow_core::ProfileLifecycleState::Ready)
            .await;
    }
    Ok(report)
}

/// Attaches the cleanip.io reading without changing the coherence score.
/// Warn and fail also appear in `audit_findings`. Pass and unknown do not,
/// so a missed lookup cannot veto the profile.
fn attach_cleanip(
    report: &mut CoherenceReport,
    assessment: hollow_validator::cleanip::CleanIpAssessment,
) {
    if let Some(finding) = assessment.finding() {
        let detail = if assessment.flags_summary.is_empty() {
            finding.summary.clone()
        } else {
            format!("{} {}", finding.summary, assessment.flags_summary)
        };
        report.audit_findings.push(CoherenceAuditFinding {
            id: finding.check,
            category: "network".into(),
            severity: finding.severity.as_str().into(),
            title: "cleanip.io IP assessment".into(),
            detail,
            auto_fixable: false,
            fix_action: None,
        });
    }
    report.cleanip = Some(assessment);
}

/// Stateless offline coherence evaluator for portable diagnostics (`POST /diagnostics/coherence/evaluate`)
/// — evaluates an arbitrary `(Profile, Option<ProxyView>, Option<GeoIdentity>, Option<Egress>)`
/// payload without requiring the profile to already exist in `hollow.db`.
pub fn evaluate_stateless_coherence(
    profile: &Profile,
    proxy: Option<&ProxyView>,
    identity: Option<&GeoIdentity>,
    probed_egress: Option<&hollow_proxy::Egress>,
    sibling_profiles: &[Profile],
) -> CoherenceReport {
    let mut audit_findings =
        collect_profile_audit_findings(profile, proxy, identity, probed_egress, None);
    let crowd_similarity_pct = estimate_crowd_similarity(profile, identity);
    if crowd_similarity_pct < 25.0 {
        audit_findings.push(CoherenceAuditFinding {
            id: "rare_blueprint_combo".into(),
            category: "entropy".into(),
            severity: "warning".into(),
            title: format!(
                "Rare hardware/screen combination ({crowd_similarity_pct:.0}% crowd blend)"
            ),
            detail: "Uncommon CPU core count, memory bucket, or non-standard screen resolution places this profile in the rarest <25% tier.".into(),
            auto_fixable: true,
            fix_action: Some(
                "Normalize CPU cores, RAM bucket, and screen resolution to a mainstream OS blueprint."
                    .into(),
            ),
        });
    }
    if profile.proxy_id.is_some() && !profile.settings.auto_purge_waf_on_egress_change {
        audit_findings.push(CoherenceAuditFinding {
            id: "auto_waf_purge_disabled".into(),
            category: "storage".into(),
            severity: "info".into(),
            title: "Auto WAF purge on IP rotation is off".into(),
            detail: "Enabling automatic WAF token purge clears stale Cloudflare/DataDome/Akamai clearance cookies whenever the proxy exit IP changes on launch.".into(),
            auto_fixable: true,
            fix_action: Some("Enable auto_purge_waf_on_egress_change".into()),
        });
    }

    let mut colliding = Vec::new();
    let shared_ep = proxy.map(|p| format!("{}:{}", p.host, p.port)).or_else(|| {
        profile
            .observed_egress_ip
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    });
    for sib in sibling_profiles {
        if sib.id == profile.id {
            continue;
        }
        let same_proxy = profile.proxy_id.is_some() && sib.proxy_id == profile.proxy_id;
        let same_ip = match (
            profile.observed_egress_ip.as_deref(),
            sib.observed_egress_ip.as_deref(),
        ) {
            (Some(a), Some(b)) if !a.is_empty() => a == b,
            _ => false,
        };
        if same_proxy || same_ip {
            colliding.push(sib.name.clone());
        }
    }
    let workspace_collision = WorkspaceIpCollision {
        shared_endpoint: if colliding.is_empty() {
            None
        } else {
            shared_ep
        },
        colliding_profiles: colliding,
        is_cgnat: false,
    };

    let static_fatal_count = audit_findings
        .iter()
        .filter(|f| f.severity == "fatal")
        .count();
    let static_warning_count = audit_findings
        .iter()
        .filter(|f| f.severity == "warning")
        .count();
    let geo_locale_alignment =
        evaluate_geo_alignment(profile, proxy, identity, probed_egress, None);

    let input = CoherenceInput {
        has_proxy: profile.proxy_id.is_some() || proxy.is_some(),
        proxy_required: profile.proxy_required,
        observed_egress_ip: probed_egress
            .map(|e| e.ip.clone())
            .or_else(|| profile.observed_egress_ip.clone()),
        transport_alignment: TransportAlignment::AlignedOrUnprobed,
        anonymizer_status: AnonymizerStatus::CleanOrUnprobed,
        geo_locale_alignment,
        live_report: None,
        amiunique: None,
        static_fatal_count,
        static_warning_count,
        storage: hollow_validator::coherence::StorageForensics {
            is_day_zero_cold: true,
            ..Default::default()
        },
        workspace_collision,
        dbsc_cross_host_warning: false,
        billing_geo_aligned: None,
        recent_failed_attempts: None,
        human_cadence_or_3ds: None,
        card_term_override: (profile.lifecycle_state == hollow_core::ProfileLifecycleState::Burned)
            .then_some(0.0),
        crowd_similarity_pct: Some(crowd_similarity_pct),
        audit_findings,
    };
    evaluate_coherence(&input)
}

/// Fail-closed pre-launch gate (`BrowserSettings::require_coherence_ready`).
///
/// When enabled on a profile, runs the fast offline Coherence Audit before
/// spawning Chrome and refuses launch (`409 Conflict`) if the profile is not in
/// the `ready` band (`score >= 75.0`).
pub async fn enforce_prelaunch_coherence_gate(
    service: &Service,
    launcher: &Launcher,
    profile: &Profile,
) -> Result<(), ApiError> {
    if !profile.settings.require_coherence_ready {
        return Ok(());
    }
    let report = audit_coherence_with_options(
        service,
        launcher,
        &profile.id,
        CoherenceAuditOptions {
            include_amiunique: false,
            card_preset_id: None,
        },
    )
    .await?;
    if report.band != hollow_validator::coherence::CoherenceBand::Ready {
        let top_issues: Vec<String> = report
            .audit_findings
            .iter()
            .take(3)
            .map(|f| f.title.clone())
            .collect();
        let issue_suffix = if top_issues.is_empty() {
            String::new()
        } else {
            format!(" — issues: {}", top_issues.join("; "))
        };
        return Err(ApiError::Conflict {
            message: format!(
                "launch blocked by pre-launch coherence gate ({:.1}/100 < 75.0); run Coherence Autofix or resolve flagged issues first{issue_suffix}",
                report.score
            ),
            detail: None,
        });
    }
    Ok(())
}

/// Result returned by `POST /profiles/{id}/coherence/fix`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CoherenceFixResult {
    pub profile: Profile,
    pub applied_fixes: Vec<String>,
    pub purged_waf_tokens: usize,
    pub before_score: f64,
    pub after_score: f64,
    pub report: CoherenceReport,
}

/// Automatically repairs all safe, deterministic browser & AmIUnique coherence
/// issues on a profile (`proxy_required`, `hide_automation`, geo/locale sync,
/// AmIUnique base-tag `Accept-Language` normalization, OS-matched UA/Client-Hints/WebGL
/// parity, hardware/screen normalization, deterministic 64-bit entropy seed +
/// noise defenses, stale WAF token cleanup, and live browser override hot-sync).
pub async fn auto_fix_coherence(
    service: &Service,
    launcher: &Launcher,
    id: &ProfileId,
) -> Result<CoherenceFixResult, ApiError> {
    auto_fix_coherence_with_options(service, launcher, id, CoherenceAuditOptions::default()).await
}

/// Runs [`auto_fix_coherence`] with explicit [`CoherenceAuditOptions`].
pub async fn auto_fix_coherence_with_options(
    service: &Service,
    launcher: &Launcher,
    id: &ProfileId,
    opts: CoherenceAuditOptions,
) -> Result<CoherenceFixResult, ApiError> {
    let before = audit_coherence_with_options(service, launcher, id, opts.clone()).await?;
    let mut profile = service.get_profile(id).await?;
    let proxy = match profile.proxy_id {
        Some(pid) => service.get_proxy(&pid).await.ok(),
        None => None,
    };
    let mut identity = match profile.identity_id {
        Some(iid) => service.get_identity(&iid).await.ok(),
        None => None,
    };
    let mut saved_probe = match profile.proxy_id {
        Some(pid) => service.get_proxy_probe(&pid).await.ok().flatten(),
        None => None,
    };
    if let Some(pid) = profile.proxy_id {
        let has_tz =
            extract_probed_iana_timezone(saved_probe.as_ref().and_then(|r| r.egress.as_ref()))
                .is_some();
        if !has_tz {
            if let Ok(Ok(fresh)) = tokio::time::timeout(
                std::time::Duration::from_secs(6),
                service.test_proxy(&pid, None),
            )
            .await
            {
                if fresh.egress.is_some() {
                    saved_probe = Some(fresh);
                }
            }
        }
    }
    let probed_egress = saved_probe.as_ref().and_then(|r| r.egress.as_ref());
    if let Some(eg) = probed_egress {
        launcher.set_running_observed_egress(id, eg.clone()).await;
        if profile.observed_egress_ip.is_none() {
            let _ = service
                .record_observed_egress_ip(id, Some(eg.ip.clone()))
                .await;
        }
    }

    let mut applied_fixes = Vec::new();
    let mut settings = profile.settings.clone();
    let mut geometry = profile.geometry;
    let mut proxy_required = profile.proxy_required;

    // 1. Proxy leak lock & automatic WAF purge on egress change
    if profile.proxy_id.is_some() && !proxy_required {
        proxy_required = true;
        applied_fixes.push("Enabled Proxy Required leak lock".into());
    }
    if profile.proxy_id.is_some() && !settings.auto_purge_waf_on_egress_change {
        settings.auto_purge_waf_on_egress_change = true;
        applied_fixes.push("Enabled automatic WAF token purge on proxy egress IP rotation".into());
    }

    // 2. Automation concealment & humanized input cadence
    if !settings.hide_automation {
        settings.hide_automation = true;
        applied_fixes.push("Enabled automation concealment (hide_automation)".into());
    }
    if !settings.humanize_input {
        settings.humanize_input = true;
        applied_fixes.push("Enabled profile-seeded human input cadence (humanize_input)".into());
    }

    // 3. Geo / Exact City-Level IANA Timezone / AmIUnique-normalized Accept-Language alignment
    let probed_hint = hollow_core::ProxyGeoHint {
        country: probed_egress
            .and_then(|e| e.country.as_deref())
            .or_else(|| proxy.as_ref().and_then(|p| p.expected_country.as_deref())),
        timezone: probed_egress.and_then(|e| e.timezone.as_deref()),
        region: probed_egress.and_then(|e| e.region.as_deref()),
        city: probed_egress.and_then(|e| e.city.as_deref()),
    };
    let resolved_proxy_locale = hollow_core::resolve_proxy_geo_locale(probed_hint);

    if let Some(mut ident) = identity.clone() {
        if let Some(want_tz) = extract_probed_iana_timezone(probed_egress) {
            if !ident.timezone.eq_ignore_ascii_case(&want_tz) {
                let shared_by_other = service
                    .list_profiles()
                    .await
                    .unwrap_or_default()
                    .iter()
                    .any(|p| p.id != profile.id && p.identity_id == Some(ident.id));
                if !shared_by_other {
                    let prev_tz = ident.timezone.clone();
                    let updated_input = crate::service::IdentityInput {
                        timezone: want_tz.clone(),
                        timezone_offset_minutes: ident.timezone_offset_minutes,
                        language: ident.language.clone(),
                        languages: ident.languages.clone(),
                        latitude: ident.latitude,
                        longitude: ident.longitude,
                        accuracy_metres: ident.accuracy_metres,
                        claimed_os: ident.claimed_os,
                    };
                    if let Ok(saved_ident) = service.update_identity(&ident.id, updated_input).await
                    {
                        ident = saved_ident.clone();
                        identity = Some(saved_ident);
                        applied_fixes.push(format!(
                            "Aligned Geo Identity timezone to exact proxy exit IANA zone ({prev_tz} → {want_tz})"
                        ));
                    }
                }
            }
        }
        if settings.timezone.as_deref() != Some(ident.timezone.as_str()) {
            settings.timezone = Some(ident.timezone.clone());
            applied_fixes.push(format!(
                "Aligned timezone to Geo Identity ({})",
                ident.timezone
            ));
        }
        let expected_accept = format_identity_accept_language(&ident);
        if settings.accept_languages.as_deref() != Some(expected_accept.as_str()) {
            settings.accept_languages = Some(expected_accept.clone());
            applied_fixes.push(format!(
                "Aligned Accept-Language with Chromium base tags ({expected_accept})"
            ));
        }
    } else {
        if proxy.is_some()
            && !settings.auto_adjust_from_proxy_geo
            && (settings.timezone.is_none() || resolved_proxy_locale.is_some())
        {
            settings.auto_adjust_from_proxy_geo = true;
            applied_fixes.push(
                "Enabled automatic city-level timezone & language sync from proxy geo".into(),
            );
        }
        if let Some((exact_tz, _)) = &resolved_proxy_locale {
            if settings.timezone.as_deref() != Some(exact_tz.as_str()) {
                let prev = settings.timezone.as_deref().unwrap_or("unset");
                applied_fixes.push(format!(
                    "Aligned timezone to exact proxy exit IANA zone ({prev} → {exact_tz})"
                ));
                settings.timezone = Some(exact_tz.clone());
            }
        }
        let desired_accept = match (
            resolved_proxy_locale.as_ref().and_then(|(_, lang)| *lang),
            settings
                .accept_languages
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
        ) {
            (Some(proxy_lang), Some(existing)) => {
                let want_primary = proxy_lang.split([',', ';']).next().unwrap_or(proxy_lang);
                let curr_primary = existing.split([',', ';']).next().unwrap_or(existing);
                if curr_primary.eq_ignore_ascii_case(want_primary) {
                    normalize_amiunique_accept_language(existing)
                } else {
                    normalize_amiunique_accept_language(proxy_lang)
                }
            }
            (Some(proxy_lang), None) => normalize_amiunique_accept_language(proxy_lang),
            (None, Some(existing)) => normalize_amiunique_accept_language(existing),
            (None, None) => {
                default_accept_language_for_timezone(settings.timezone.as_deref()).to_string()
            }
        };
        if settings.accept_languages.as_deref() != Some(desired_accept.as_str()) {
            settings.accept_languages = Some(desired_accept.clone());
            applied_fixes.push(format!(
                "Normalized Accept-Language for HTTP/JS & proxy geo parity ({desired_accept})"
            ));
        }
        if settings.timezone.is_none() {
            if let Some(inferred_tz) =
                default_timezone_for_accept_language(settings.accept_languages.as_deref())
            {
                settings.timezone = Some(inferred_tz.to_string());
                applied_fixes.push(format!(
                    "Pinned timezone to '{inferred_tz}' matching Accept-Language region"
                ));
            }
        }
    }

    // Determine coherent target OS family ("macos", "windows", "linux", "android", "ios")
    let target_os = resolve_target_os(&profile, identity.as_ref());

    // Keep an unshared GeoIdentity's `claimed_os` aligned when the profile uses a desktop OS.
    if let Some(mut ident) = identity.clone() {
        let desired_claimed = match target_os {
            "windows" => Some(hollow_core::ClaimedOs::Windows),
            "macos" => Some(hollow_core::ClaimedOs::Macos),
            "linux" => Some(hollow_core::ClaimedOs::Linux),
            _ => None,
        };
        if let Some(want_os) = desired_claimed {
            if ident.claimed_os != want_os {
                let shared_by_other = service
                    .list_profiles()
                    .await
                    .unwrap_or_default()
                    .iter()
                    .any(|p| p.id != profile.id && p.identity_id == Some(ident.id));
                if !shared_by_other {
                    let prev_os = ident.claimed_os.as_str();
                    let updated_input = crate::service::IdentityInput {
                        timezone: ident.timezone.clone(),
                        timezone_offset_minutes: ident.timezone_offset_minutes,
                        language: ident.language.clone(),
                        languages: ident.languages.clone(),
                        latitude: ident.latitude,
                        longitude: ident.longitude,
                        accuracy_metres: ident.accuracy_metres,
                        claimed_os: want_os,
                    };
                    if let Ok(saved_ident) = service.update_identity(&ident.id, updated_input).await
                    {
                        ident = saved_ident.clone();
                        identity = Some(saved_ident);
                        let _ = &ident;
                        applied_fixes.push(format!(
                            "Aligned Geo Identity OS to profile target OS ({prev_os} → {})",
                            want_os.as_str()
                        ));
                    }
                }
            }
        }
    }

    // 4. Headless UA leak, AmIUnique HTTP/JS/Client-Hints parity & OS <-> WebGL parity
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

    let has_finding = |id_match: &str| before.audit_findings.iter().any(|f| f.id == id_match);

    let amiu_ua_drift = before.audit_findings.iter().any(|f| {
        matches!(
            f.id.as_str(),
            "amiunique_ua_header_js_mismatch"
                | "amiunique_client_hints_mismatch"
                | "amiunique_js_platform_mismatch"
        )
    });
    let live_ua_or_platform_drift = before.audit_findings.iter().any(|f| {
        matches!(
            f.id.as_str(),
            "live_os.platform_ua_mismatch"
                | "live_os.client_hints_ua_mismatch"
                | "live_os.ios_client_hints_leak"
                | "live_os.unexpected_platform"
                | "live_os.ua_brand_version_mismatch"
                | "live_os.app_version_mismatch"
                | "live_os.touch_points_mismatch"
                | "live_os.mobile_pointer_mismatch"
                | "live_os.mobile_pdf_plugins_leak"
                | "live_os.mobile_pdf_viewer_enabled"
                | "live_locale.intl_navigator_mismatch"
                | "live_browser.kernel_lag"
                | "live_browser.missing_google_chrome_brand"
                | "live_realm.iframe_platform_mismatch"
                | "live_entropy.font_os_mismatch"
        )
    });
    let amiu_gpu_drift = before.audit_findings.iter().any(|f| {
        matches!(
            f.id.as_str(),
            "amiunique_software_webgl" | "amiunique_webgl_os_mismatch"
        )
    });
    let live_gpu_drift = before.audit_findings.iter().any(|f| {
        matches!(
            f.id.as_str(),
            "live_gpu.os_renderer_mismatch"
                | "live_gpu.software_renderer"
                | "live_entropy.webgpu_leak"
                | "live_gpu.param_model_mismatch"
        )
    });

    let headless_ua_leak = ua_lower.contains("headless") && !settings.headless;
    let ua_missing = ua_lower.trim().is_empty();
    let ua_os_mismatch = !ua_missing && detect_ua_os(&ua_lower) != Some(target_os);
    let engine_major = match crate::launch::pinned_engine_major(launcher.data_root()) {
        Some(m) => Some(m),
        None => match launcher.debug_port(id).await {
            Some(port) => probe_live_engine_major_on_port(port).await,
            None => None,
        },
    };
    let ua_version_lag = match (engine_major, parse_chrome_major_from_ua(&ua_lower)) {
        (Some(actual), Some(claimed)) => claimed.abs_diff(actual) > 4,
        _ => false,
    };
    let gpu_os_mismatch = is_gpu_contradicting_os(target_os, &vendor_lower, &renderer_lower)
        || is_mobile_gpu_on_desktop(target_os, &renderer_lower)
        || is_webgl_vendor_renderer_contradicting(&vendor_lower, &renderer_lower);
    let software_gpu = is_software_renderer(&renderer_lower);
    let missing_or_incomplete_webgl =
        settings.webgl_vendor.is_none() || settings.webgl_renderer.is_none();

    let (
        default_ua,
        default_vendor,
        default_renderer,
        default_w,
        default_h,
        default_cores,
        default_mem,
    ) = coherent_os_blueprint_with_version(target_os, engine_major);

    let mut blueprint_repaired = false;
    if headless_ua_leak
        || ua_missing
        || ua_os_mismatch
        || ua_version_lag
        || amiu_ua_drift
        || live_ua_or_platform_drift
    {
        let updated_ua = if !headless_ua_leak && !ua_missing && !ua_os_mismatch && !amiu_ua_drift {
            if let (Some(actual), Some(existing)) = (engine_major, settings.user_agent.as_deref()) {
                rewrite_ua_chrome_major(existing, actual).unwrap_or_else(|| default_ua.clone())
            } else {
                settings
                    .user_agent
                    .clone()
                    .unwrap_or_else(|| default_ua.clone())
            }
        } else {
            default_ua.clone()
        };
        if settings.user_agent.as_deref() != Some(updated_ua.as_str()) {
            settings.user_agent = Some(updated_ua);
            blueprint_repaired = true;
            if target_os == "ios" {
                applied_fixes.push("Aligned User-Agent to coherent iOS 18 Safari blueprint".into());
            } else {
                applied_fixes.push(format!(
                    "Aligned User-Agent & Client Hints to installed engine ({target_os} Chrome {})",
                    engine_major.unwrap_or(146)
                ));
            }
        }
    }
    if (gpu_os_mismatch
        || software_gpu
        || missing_or_incomplete_webgl
        || amiu_gpu_drift
        || live_gpu_drift)
        && (settings.webgl_vendor.as_deref() != Some(default_vendor)
            || settings.webgl_renderer.as_deref() != Some(default_renderer))
    {
        settings.webgl_vendor = Some(default_vendor.into());
        settings.webgl_renderer = Some(default_renderer.into());
        blueprint_repaired = true;
        applied_fixes.push(format!(
            "Aligned WebGL vendor/renderer to coherent {target_os} hardware ({default_vendor})"
        ));
    }

    // 5. Hardware concurrency & device memory normalization (including rare <15% combo & live drift)
    let rare_combo = has_finding("rare_blueprint_combo");
    let live_cpu_drift = has_finding("live_os.hardware_concurrency_zero")
        || has_finding("live_os.hardware_concurrency_absurd")
        || has_finding("live_realm.iframe_hardware_mismatch");
    let live_mem_drift = has_finding("live_os.device_memory");
    let valid_mem = matches!(settings.device_memory, Some(1 | 2 | 4 | 8))
        && (!rare_combo || matches!(settings.device_memory, Some(4 | 8)));
    let valid_cores = matches!(settings.hardware_concurrency, Some(2..=64))
        && (!rare_combo
            || matches!(
                settings.hardware_concurrency,
                Some(4 | 6 | 8 | 10 | 12 | 14 | 16)
            ));
    if !valid_cores || (live_cpu_drift && settings.hardware_concurrency != Some(default_cores)) {
        settings.hardware_concurrency = Some(default_cores);
        applied_fixes.push(format!(
            "Normalized hardware_concurrency to {default_cores} logical cores"
        ));
    }
    if !valid_mem || (live_mem_drift && settings.device_memory != Some(default_mem)) {
        settings.device_memory = Some(default_mem);
        applied_fixes.push(format!(
            "Normalized device_memory to {default_mem} GB (Chromium power-of-two bucket)"
        ));
    }

    // 6. Screen geometry coherence (preserving portrait mobile viewports on Android/iOS)
    let is_mobile_os = matches!(target_os, "android" | "ios");
    let (min_w, min_h) = if is_mobile_os {
        if geometry.max_width > 600 {
            (320, 568)
        } else {
            (
                geometry.max_width.clamp(320, 600),
                geometry.max_height.clamp(568, 1200),
            )
        }
    } else {
        (1024, 600)
    };
    let live_screen_drift = has_finding("live_os.dpr_mismatch")
        || has_finding("live_os.viewport_exceeds_screen")
        || has_finding("live_realm.css_screen_mismatch")
        || has_finding("live_os.no_screen")
        || has_finding("live_os.zero_screen")
        || has_finding("live_os.avail_wider_than_screen");
    let dims_ok = match (settings.screen_width, settings.screen_height) {
        (Some(w), Some(h)) => {
            w >= min_w && h >= min_h && (!rare_combo || is_mainstream_screen_resolution(w, h))
        }
        _ => false,
    };
    let geom_ok = is_mobile_os || geometry.max_width >= 600;
    let mut bounds_repaired = false;
    if !dims_ok
        || (live_screen_drift
            && (settings.screen_width != Some(default_w)
                || settings.screen_height != Some(default_h)))
    {
        let fixed_w = default_w.max(min_w);
        let fixed_h = default_h.max(min_h);
        settings.screen_width = Some(fixed_w);
        settings.screen_height = Some(fixed_h);
        bounds_repaired = true;
        applied_fixes.push(format!(
            "Aligned screen resolution to {fixed_w}×{fixed_h} (>= window bounds)"
        ));
    } else if !geom_ok {
        bounds_repaired = true;
    }
    if blueprint_repaired || bounds_repaired {
        if let (Some(sw), Some(sh)) = (settings.screen_width, settings.screen_height) {
            if geometry.max_width != sw || geometry.max_height != sh {
                geometry.max_width = sw;
                geometry.max_height = sh;
                applied_fixes.push(format!("Aligned window geometry bounds to {sw}×{sh}"));
            }
        }
    }

    // 7. Per-profile deterministic 64-bit entropy seed & noise defenses
    let any_noise = settings.canvas_noise
        || settings.audio_noise
        || settings.client_rects_noise
        || settings.media_devices_spoof;
    if !any_noise {
        settings.canvas_noise = true;
        settings.audio_noise = true;
        settings.client_rects_noise = true;
        settings.media_devices_spoof = true;
        applied_fixes
            .push("Enabled Canvas, Web Audio, ClientRects & MediaDevices entropy defenses".into());
    }
    if settings.noise_seed.is_none() {
        let seed = derive_stable_noise_seed(id);
        settings.noise_seed = Some(seed);
        applied_fixes.push(format!(
            "Assigned persistent 64-bit profile noise seed ({seed})"
        ));
    }

    // Persist profile config updates if anything changed, and hot-sync live browser tabs!
    let config_updated = settings != profile.settings
        || geometry != profile.geometry
        || proxy_required != profile.proxy_required;
    if config_updated {
        let spec = ProfileSpec {
            name: profile.name.clone(),
            color: Some(profile.color.as_str().to_string()),
            geometry: Some(geometry),
            settings: Some(settings),
            proxy_id: Some(profile.proxy_id),
            identity_id: Some(profile.identity_id),
            proxy_required: Some(proxy_required),
            engine: None,
            tags: None,
            folder: None,
        };
        profile = service.update_profile(id, spec).await?;
    }

    let live_cdp_drift = before
        .audit_findings
        .iter()
        .any(|f| f.auto_fixable && (f.id.starts_with("live_") || f.id.starts_with("amiunique_")));
    if (config_updated || amiu_ua_drift || amiu_gpu_drift || live_cdp_drift)
        && launcher.debug_port(id).await.is_some()
    {
        let upstream = service.profile_proxy(id).await.ok().flatten();
        launcher
            .refresh_running_profile(&profile, upstream.as_ref(), identity.as_ref())
            .await;
        applied_fixes.push(
            "Hot-applied updated overrides to running browser and cleanly refreshed active tabs"
                .into(),
        );
    }

    // 8. Selectively purge stale cross-IP WAF clearance tokens if detected.
    let mut purged_waf_tokens = 0usize;
    if before.storage.stale_waf_token_count() > 0 {
        if let Ok(purge) = crate::cookies::purge_waf_tokens(launcher, id).await {
            purged_waf_tokens = purge.purged.len();
            if purged_waf_tokens > 0 {
                applied_fixes.push(format!(
                    "Purged {purged_waf_tokens} stale WAF clearance token(s) (login cookies preserved)"
                ));
            }
        }
    }

    // 9. Clear Gate G9 Attempt Velocity / Cooldown dampening & reset transient failure streak.
    let g9_flagged = before
        .gates
        .iter()
        .any(|g| g.id == "G9" && g.status != hollow_validator::coherence::GateStatus::Pass);
    let cooldown_state_set = profile.lifecycle_state
        == hollow_core::ProfileLifecycleState::Cooldown
        || profile.cooldown_until.is_some();
    if g9_flagged || cooldown_state_set {
        let _ = service.clear_profile_velocity(id).await;
        if let Some(ref explicit_cid) = opts.card_preset_id {
            let _ = service.reset_card_cooldown(explicit_cid, Some(*id)).await;
        }
        if let Ok((bound_cards, _)) = service.list_card_presets_for_profile(id).await {
            for card in bound_cards {
                if card.metadata.card_status.as_deref() != Some("burned") {
                    let _ = service.reset_card_cooldown(&card.id, Some(*id)).await;
                }
            }
        }
        if cooldown_state_set {
            if let Ok(cleared_prof) = service
                .set_profile_lifecycle(id, hollow_core::ProfileLifecycleState::Ready, None)
                .await
            {
                profile = cleared_prof;
            }
        }
        applied_fixes.push(
            "Cleared Attempt Velocity / Cooldown flag (G9) and reset transient failure streak"
                .into(),
        );
    }

    let after = audit_coherence_with_options(service, launcher, id, opts).await?;
    if after.band == hollow_validator::coherence::CoherenceBand::Ready
        && matches!(
            profile.lifecycle_state,
            hollow_core::ProfileLifecycleState::Quarantined
                | hollow_core::ProfileLifecycleState::Cooldown
        )
    {
        let prev_state = profile.lifecycle_state;
        if let Ok(promoted) = service
            .set_profile_lifecycle_state(id, hollow_core::ProfileLifecycleState::Ready)
            .await
        {
            profile = promoted;
            applied_fixes.push(format!(
                "Promoted profile lifecycle state from {} to Ready",
                prev_state.as_str()
            ));
        }
    }
    Ok(CoherenceFixResult {
        profile,
        applied_fixes,
        purged_waf_tokens,
        before_score: before.score,
        after_score: after.score,
        report: after,
    })
}

fn extract_probed_iana_timezone(egress: Option<&hollow_proxy::Egress>) -> Option<String> {
    let eg = egress?;
    if let Some(tz) = eg
        .timezone
        .as_deref()
        .map(str::trim)
        .filter(|t| hollow_core::is_valid_iana_timezone(t))
    {
        return Some(tz.to_string());
    }
    hollow_core::infer_iana_timezone_from_city_region(
        eg.country.as_deref(),
        eg.region.as_deref(),
        eg.city.as_deref(),
    )
    .map(str::to_string)
}

fn format_egress_place(egress: Option<&hollow_proxy::Egress>) -> String {
    let Some(eg) = egress else {
        return "proxy exit".into();
    };
    match (
        eg.city.as_deref(),
        eg.region.as_deref(),
        eg.country.as_deref(),
    ) {
        (Some(city), Some(reg), Some(cc)) => format!("{city}, {reg}, {cc}"),
        (Some(city), None, Some(cc)) => format!("{city}, {cc}"),
        (None, Some(reg), Some(cc)) => format!("{reg}, {cc}"),
        (None, None, Some(cc)) => cc.to_string(),
        _ => eg.ip.clone(),
    }
}

fn collect_profile_audit_findings(
    profile: &Profile,
    proxy: Option<&ProxyView>,
    identity: Option<&GeoIdentity>,
    probed_egress: Option<&hollow_proxy::Egress>,
    engine_major: Option<u32>,
) -> Vec<CoherenceAuditFinding> {
    let mut out = Vec::new();
    let s = &profile.settings;
    let probed_tz = extract_probed_iana_timezone(probed_egress);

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

    // 3. Geo Identity & Exact City-Level Proxy Egress Timezone / Language coherence
    let effective_tz = identity
        .map(|i| i.timezone.as_str())
        .or(s.timezone.as_deref())
        .map(str::trim)
        .filter(|t| !t.is_empty());
    if let (Some(want_tz), Some(curr_tz)) = (probed_tz.as_deref(), effective_tz) {
        if !curr_tz.eq_ignore_ascii_case(want_tz) {
            let place = format_egress_place(probed_egress);
            out.push(CoherenceAuditFinding {
                id: "proxy_timezone_city_mismatch".into(),
                category: "geo".into(),
                severity: "fatal".into(),
                title: format!(
                    "Timezone '{curr_tz}' disagrees with proxy exit timezone '{want_tz}'"
                ),
                detail: format!(
                    "Proxy exit resolves to {place} ({want_tz}), whereas browser timezone is '{curr_tz}'. Fraud and anonymity engines (including Whoer.net) penalize intra-country timezone skew."
                ),
                auto_fixable: true,
                fix_action: Some(format!(
                    "Align browser timezone to exact proxy exit IANA zone '{want_tz}'."
                )),
            });
        }
    }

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
            fix_action: Some("Enable auto_adjust_from_proxy_geo to sync city-level IANA timezone & locale from proxy geo.".into()),
        });
    }

    // 4. Automation concealment & humanized cadence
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
    if !s.humanize_input {
        out.push(CoherenceAuditFinding {
            id: "humanize_input_disabled".into(),
            category: "entropy".into(),
            severity: "info".into(),
            title: "Humanized pointer & keystroke cadence is off".into(),
            detail: "Enabling humanize_input applies profile-seeded pointer trajectories and keystroke timing to agent actions.".into(),
            auto_fixable: true,
            fix_action: Some("Enable humanize_input.".into()),
        });
    }

    // 5. Headless UA leak & kernel version lag
    let ua_lower = s
        .user_agent
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if let (Some(actual), Some(claimed)) = (engine_major, parse_chrome_major_from_ua(&ua_lower)) {
        let delta = claimed.abs_diff(actual);
        if delta > 4 {
            out.push(CoherenceAuditFinding {
                id: "browser_kernel_version_lag".into(),
                category: "browser".into(),
                severity: if delta > 8 { "fatal".into() } else { "warning".into() },
                title: format!("User-Agent Chrome/{claimed} diverges from engine Chrome/{actual}"),
                detail: format!(
                    "Claiming Chrome/{claimed} on a Chrome/{actual} V8/Blink binary creates detectable JS/CSS feature-table skew."
                ),
                auto_fixable: true,
                fix_action: Some(format!(
                    "Align User-Agent to installed engine version Chrome/{actual}.0.0.0."
                )),
            });
        }
    }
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
            title: "User-Agent has no recognizable OS token".into(),
            detail: format!(
                "User-Agent does not identify a valid operating system token for target OS '{target_os}'."
            ),
            auto_fixable: true,
            fix_action: Some(format!(
                "Update User-Agent to a coherent {target_os} Chrome {} string.",
                engine_major.unwrap_or(146)
            )),
        });
    }
    if is_mobile_gpu_on_desktop(target_os, &renderer_lower) {
        out.push(CoherenceAuditFinding {
            id: "gpu_os_mismatch".into(),
            category: "browser".into(),
            severity: "fatal".into(),
            title: "Mobile WebGL GPU configured on desktop OS".into(),
            detail: format!(
                "Mobile WebGL renderer '{}' contradicts desktop OS '{target_os}'.",
                s.webgl_renderer.as_deref().unwrap_or_default()
            ),
            auto_fixable: true,
            fix_action: Some(format!(
                "Align WebGL vendor/renderer to a coherent {target_os} desktop GPU."
            )),
        });
    } else if is_gpu_contradicting_os(target_os, &vendor_lower, &renderer_lower) {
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
    } else if is_webgl_vendor_renderer_contradicting(&vendor_lower, &renderer_lower) {
        out.push(CoherenceAuditFinding {
            id: "webgl_vendor_renderer_mismatch".into(),
            category: "browser".into(),
            severity: "fatal".into(),
            title: "WebGL vendor contradicts WebGL renderer".into(),
            detail: format!(
                "WebGL vendor '{}' disagrees with renderer '{}'.",
                s.webgl_vendor.as_deref().unwrap_or_default(),
                s.webgl_renderer.as_deref().unwrap_or_default()
            ),
            auto_fixable: true,
            fix_action: Some(format!(
                "Align WebGL vendor and renderer to a matching {target_os} GPU blueprint."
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
    } else if s.user_agent.is_none() || s.webgl_vendor.is_none() || s.webgl_renderer.is_none() {
        out.push(CoherenceAuditFinding {
            id: "amiunique_incomplete_blueprint".into(),
            category: "amiunique".into(),
            severity: "info".into(),
            title: "AmIUnique: Explicit UA / WebGL blueprint not pinned".into(),
            detail: format!(
                "Pinning a matching {target_os} User-Agent, Client Hints, and WebGL GPU pair prevents host/engine version drift on amiunique.org."
            ),
            auto_fixable: true,
            fix_action: Some(format!(
                "Pin coherent {target_os} Chrome User-Agent and hardware WebGL vendor/renderer."
            )),
        });
    }

    // 6b. AmIUnique Accept-Language base-tag & HTTP/JS locale parity
    match s
        .accept_languages
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        Some(accept) if accept_language_missing_base_tag(accept) => {
            out.push(CoherenceAuditFinding {
                id: "amiunique_accept_language_missing_base".into(),
                category: "amiunique".into(),
                severity: "warning".into(),
                title: "AmIUnique: Accept-Language missing base language tag".into(),
                detail: format!(
                    "Accept-Language '{accept}' lists a regional BCP-47 tag without its base language (e.g. 'en' after 'en-US'), which triggers <0.01% similarity on amiunique.org."
                ),
                auto_fixable: true,
                fix_action: Some(
                    "Normalize Accept-Language to include Chromium base language tags and weights."
                        .into(),
                ),
            });
        }
        None => {
            out.push(CoherenceAuditFinding {
                id: "amiunique_accept_language_unset".into(),
                category: "amiunique".into(),
                severity: "info".into(),
                title: "AmIUnique: Accept-Language not explicitly pinned".into(),
                detail: "Unpinned Accept-Language exposes the host OS locale on amiunique.org instead of a normalized profile locale.".into(),
                auto_fixable: true,
                fix_action: Some(
                    "Pin normalized Accept-Language matching the profile timezone or Geo Identity."
                        .into(),
                ),
            });
        }
        Some(_) => {}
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

    // 8. Screen geometry coherence (respecting portrait mobile viewports on Android/iOS)
    let is_mobile_os = matches!(target_os, "android" | "ios");
    let (min_w, min_h) = if is_mobile_os {
        if profile.geometry.max_width > 600 {
            (320, 568)
        } else {
            (
                profile.geometry.max_width.clamp(320, 600),
                profile.geometry.max_height.clamp(568, 1200),
            )
        }
    } else {
        (1024, 600)
    };
    let geom_ok = is_mobile_os || profile.geometry.max_width >= 600;
    let screen_ok = geom_ok
        && match (s.screen_width, s.screen_height) {
            (Some(w), Some(h)) => w >= min_w && h >= min_h,
            _ => false,
        };
    if !screen_ok {
        out.push(CoherenceAuditFinding {
            id: "screen_bounds_incoherent".into(),
            category: "browser".into(),
            severity: "warning".into(),
            title: "Screen or window geometry dimensions incoherent".into(),
            detail: format!(
                "screen={:?}×{:?}, window_max={}×{} (requires at least {min_w}×{min_h} for {target_os}).",
                s.screen_width,
                s.screen_height,
                profile.geometry.max_width,
                profile.geometry.max_height
            ),
            auto_fixable: true,
            fix_action: Some(format!(
                "Align screen_width, screen_height, and window geometry to coherent {target_os} dimensions."
            )),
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

fn extract_primary_accept_language_country(accept_languages: Option<&str>) -> Option<String> {
    let raw = accept_languages?.trim();
    if raw.is_empty() {
        return None;
    }
    let first = raw.split([',', ';']).next()?.trim();
    let (_, region) = first.split_once(['-', '_'])?;
    let cc = region.trim();
    (cc.len() == 2 && cc.chars().all(|c| c.is_ascii_alphabetic())).then(|| cc.to_ascii_uppercase())
}

fn default_timezone_for_accept_language(accept_languages: Option<&str>) -> Option<&'static str> {
    match extract_primary_accept_language_country(accept_languages)?.as_str() {
        "US" => Some("America/New_York"),
        "GB" => Some("Europe/London"),
        "AU" => Some("Australia/Sydney"),
        "CA" => Some("America/Toronto"),
        "NZ" => Some("Pacific/Auckland"),
        "DE" => Some("Europe/Berlin"),
        "FR" => Some("Europe/Paris"),
        "ES" => Some("Europe/Madrid"),
        "IT" => Some("Europe/Rome"),
        "NL" => Some("Europe/Amsterdam"),
        "SE" => Some("Europe/Stockholm"),
        "CH" => Some("Europe/Zurich"),
        "AT" => Some("Europe/Vienna"),
        "PL" => Some("Europe/Warsaw"),
        "JP" => Some("Asia/Tokyo"),
        "KR" => Some("Asia/Seoul"),
        "SG" => Some("Asia/Singapore"),
        "HK" => Some("Asia/Hong_Kong"),
        "BR" => Some("America/Sao_Paulo"),
        "MX" => Some("America/Mexico_City"),
        _ => None,
    }
}

fn evaluate_geo_alignment(
    profile: &Profile,
    proxy: Option<&ProxyView>,
    identity: Option<&GeoIdentity>,
    probed_egress: Option<&hollow_proxy::Egress>,
    live_observed_tz: Option<&str>,
) -> GeoLocaleAlignment {
    let tz = profile
        .settings
        .timezone
        .as_deref()
        .or_else(|| identity.map(|i| i.timezone.as_str()))
        .or(live_observed_tz);
    if let (Some(want_tz), Some(curr_tz)) = (
        extract_probed_iana_timezone(probed_egress),
        tz.map(str::trim).filter(|t| !t.is_empty()),
    ) {
        if !curr_tz.eq_ignore_ascii_case(&want_tz) {
            return GeoLocaleAlignment::MismatchOrLeak;
        }
    }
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
    if proxy.is_some()
        && profile.settings.timezone.is_none()
        && identity.is_none()
        && !profile.settings.auto_adjust_from_proxy_geo
    {
        return GeoLocaleAlignment::MinorDrift;
    }
    if profile.settings.timezone.is_none() && identity.is_none() && proxy.is_none() {
        if let (Some(live_tz), Some(lang_cc)) = (
            live_observed_tz,
            extract_primary_accept_language_country(profile.settings.accept_languages.as_deref()),
        ) {
            if let Some(tz_cc) = infer_country_from_iana_timezone(live_tz) {
                if !tz_cc.eq_ignore_ascii_case(&lang_cc) {
                    return GeoLocaleAlignment::MinorDrift;
                }
            }
        }
    }
    GeoLocaleAlignment::Aligned
}

fn format_identity_accept_language(ident: &GeoIdentity) -> String {
    if ident.languages.is_empty() {
        return normalize_amiunique_accept_language(&ident.language);
    }
    normalize_amiunique_accept_language(&ident.languages.join(","))
}

struct CardLayerEvaluation {
    billing_geo_aligned: Option<bool>,
    recent_failed_attempts: Option<u32>,
    human_cadence_or_3ds: Option<bool>,
    card_term_override: Option<f64>,
    findings: Vec<CoherenceAuditFinding>,
}

async fn evaluate_card_layer_for_profile(
    service: &Service,
    profile: &Profile,
    proxy: Option<&ProxyView>,
    identity: Option<&GeoIdentity>,
    probed_egress: Option<&hollow_proxy::Egress>,
    explicit_card_id: Option<&str>,
) -> CardLayerEvaluation {
    let mut findings = Vec::new();
    let (bound_cards, fallback_billing_cc) = service
        .list_card_presets_for_profile(&profile.id)
        .await
        .unwrap_or_default();

    let mut target_cards: Vec<hollow_store::AutofillPresetRecord> = Vec::new();
    if let Some(cid) = explicit_card_id.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(c) = service.resolve_card_preset(cid).await {
            target_cards.push(c);
        }
    }
    if target_cards.is_empty() {
        target_cards = bound_cards;
    }
    let profile_card_vel = service
        .summarize_card_velocity(None, Some(&profile.id), None)
        .await
        .unwrap_or_default();

    if target_cards.is_empty() && profile_card_vel.total_transactions == 0 {
        return CardLayerEvaluation {
            billing_geo_aligned: None,
            recent_failed_attempts: None,
            human_cadence_or_3ds: None,
            card_term_override: None,
            findings,
        };
    }

    let egress_country = probed_egress
        .and_then(|e| e.country.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_uppercase())
        .or_else(|| {
            proxy
                .and_then(|p| p.expected_country.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_ascii_uppercase())
        })
        .or_else(|| {
            profile
                .settings
                .timezone
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| identity.map(|i| i.timezone.as_str()))
                .and_then(infer_country_from_iana_timezone)
                .map(str::to_string)
        });
    let egress_region = probed_egress
        .and_then(|e| e.region.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let now_utc = time::OffsetDateTime::now_utc();
    let curr_year = now_utc.year() as u16;
    let curr_month = now_utc.month() as u8;

    let mut billing_geo_aligned: Option<bool> = None;
    let mut max_failed_attempts: u32 = profile_card_vel.effective_failed_attempts_for_g9();
    let mut has_card_context = profile_card_vel.total_transactions > 0;
    let mut g10_cadence = profile_card_vel.evaluate_g10_cadence();
    let mut card_term_override: Option<f64> = profile_card_vel.hard_decline_seen.then_some(0.0);

    for card in &target_cards {
        has_card_context = true;
        let last4_tag = card
            .metadata
            .last4
            .as_deref()
            .map(|l| format!("•••• {l}"))
            .unwrap_or_else(|| card.alias.clone());

        if card.metadata.card_status.as_deref() == Some("burned") {
            card_term_override = Some(0.0);
            findings.push(CoherenceAuditFinding {
                id: "card_status_burned".into(),
                category: "storage".into(),
                severity: "fatal".into(),
                title: format!("Card '{}' ({last4_tag}) is marked Burned", card.label),
                detail: "Card recorded an unrecoverable hard decline or was retired; CardTerm=0.0 blocks submission.".into(),
                auto_fixable: false,
                fix_action: None,
            });
        }
        if let (Some(ey), Some(em)) = (card.metadata.exp_year, card.metadata.exp_month) {
            if ey < curr_year || (ey == curr_year && em < curr_month) {
                card_term_override = Some(0.0);
                findings.push(CoherenceAuditFinding {
                    id: "card_expired".into(),
                    category: "storage".into(),
                    severity: "fatal".into(),
                    title: format!(
                        "Card '{}' ({last4_tag}) expired {:02}/{ey}",
                        card.label, em
                    ),
                    detail: "Expired cards trigger deterministic issuer declines; CardTerm=0.0 blocks submission.".into(),
                    auto_fixable: false,
                    fix_action: None,
                });
            }
        }

        let card_cc = card
            .metadata
            .billing_country
            .as_deref()
            .or(card.country_code.as_deref())
            .or(fallback_billing_cc.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let (Some(bcc), Some(ref ecc)) = (card_cc, &egress_country) {
            let country_ok = bcc.eq_ignore_ascii_case(ecc);
            let region_ok = match (
                card.metadata
                    .billing_region
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
                egress_region,
            ) {
                (Some(breg), Some(ereg)) if country_ok => regions_compatible(breg, ereg),
                _ => true,
            };
            if !country_ok || !region_ok {
                billing_geo_aligned = Some(false);
                let detail = if !country_ok {
                    format!(
                        "Card '{}' ({last4_tag}) billing country ({}) contradicts current egress country ({ecc}).",
                        card.label,
                        bcc.to_ascii_uppercase()
                    )
                } else {
                    format!(
                        "Card '{}' ({last4_tag}) billing region ({}) contradicts current egress region ({}).",
                        card.label,
                        card.metadata.billing_region.as_deref().unwrap_or(""),
                        egress_region.unwrap_or("")
                    )
                };
                findings.push(CoherenceAuditFinding {
                    id: "card_billing_geo_mismatch".into(),
                    category: "network".into(),
                    severity: "fatal".into(),
                    title: "Card billing geo mismatches egress region (G8)".into(),
                    detail,
                    auto_fixable: false,
                    fix_action: Some(
                        "Attach a proxy in the cardholder's billing country/region before checkout."
                            .into(),
                    ),
                });
            } else if billing_geo_aligned != Some(false) {
                billing_geo_aligned = Some(true);
            }
        }
        if let (Some(icc), Some(bcc)) = (
            card.metadata
                .issuer_country
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
            card_cc,
        ) {
            if !icc.eq_ignore_ascii_case(bcc) {
                findings.push(CoherenceAuditFinding {
                    id: "card_bin_billing_divergence".into(),
                    category: "entropy".into(),
                    severity: "warning".into(),
                    title: format!(
                        "Card BIN issuer country ({}) differs from billing country ({})",
                        icc.to_ascii_uppercase(),
                        bcc.to_ascii_uppercase()
                    ),
                    detail: "Cross-border issuer BIN vs billing address increases 3DS step-up probability.".into(),
                    auto_fixable: false,
                    fix_action: None,
                });
            }
        }

        let vel = service
            .summarize_card_velocity(
                Some(&card.id),
                None,
                card.metadata.cooldown_until.as_deref(),
            )
            .await
            .unwrap_or_default();
        if vel.hard_decline_seen && card_term_override.is_none() {
            card_term_override = Some(0.0);
        }
        let g9_cnt = vel.effective_failed_attempts_for_g9();
        if g9_cnt > max_failed_attempts {
            max_failed_attempts = g9_cnt;
        }
        if g9_cnt > 0 {
            findings.push(CoherenceAuditFinding {
                id: "card_velocity_cooldown".into(),
                category: "storage".into(),
                severity: if g9_cnt >= 3 {
                    "fatal".into()
                } else {
                    "warning".into()
                },
                title: format!(
                    "Card '{}' ({last4_tag}) attempt velocity cooldown ({} consecutive declines, {} in 15m)",
                    card.label, vel.consecutive_declines, vel.attempts_15m
                ),
                detail: "Gate G9 dampens repeated card retries inside the cooldown window to prevent issuer velocity lockouts.".into(),
                auto_fixable: card.metadata.card_status.as_deref() != Some("burned")
                    && !vel.hard_decline_seen,
                fix_action: Some("Reset transient card velocity cooldown".into()),
            });
        }
        match vel.evaluate_g10_cadence() {
            Some(false) => {
                g10_cadence = Some(false);
                findings.push(CoherenceAuditFinding {
                    id: "card_3ds_or_cadence_risk".into(),
                    category: "browser".into(),
                    severity: "warning".into(),
                    title: format!(
                        "Card '{}' ({last4_tag}) flagged for 3DS failure or <1.5s submit cadence (G10)",
                        card.label
                    ),
                    detail: "Recent transaction failed a 3D Secure challenge or submitted faster than human review cadence (<1500 ms).".into(),
                    auto_fixable: false,
                    fix_action: None,
                });
            }
            Some(true) if g10_cadence.is_none() => {
                g10_cadence = Some(true);
            }
            _ => {}
        }
    }

    CardLayerEvaluation {
        billing_geo_aligned,
        recent_failed_attempts: has_card_context.then_some(max_failed_attempts),
        human_cadence_or_3ds: g10_cadence,
        card_term_override,
        findings,
    }
}

pub(crate) fn infer_country_from_iana_timezone(tz: &str) -> Option<&'static str> {
    let t = tz.trim();
    if t.starts_with("Australia/") {
        return Some("AU");
    }
    match t {
        "America/New_York"
        | "America/Detroit"
        | "America/Chicago"
        | "America/Denver"
        | "America/Phoenix"
        | "America/Los_Angeles"
        | "America/Anchorage"
        | "Pacific/Honolulu"
        | "America/Boise"
        | "America/Indiana/Indianapolis" => Some("US"),
        "America/Toronto" | "America/Vancouver" | "America/Edmonton" | "America/Winnipeg"
        | "America/Halifax" | "America/St_Johns" => Some("CA"),
        "America/Mexico_City" | "America/Cancun" | "America/Tijuana" => Some("MX"),
        "America/Sao_Paulo" => Some("BR"),
        "America/Argentina/Buenos_Aires" => Some("AR"),
        "Europe/London" => Some("GB"),
        "Europe/Dublin" => Some("IE"),
        "Europe/Paris" => Some("FR"),
        "Europe/Berlin" => Some("DE"),
        "Europe/Amsterdam" => Some("NL"),
        "Europe/Brussels" => Some("BE"),
        "Europe/Madrid" => Some("ES"),
        "Europe/Rome" => Some("IT"),
        "Europe/Zurich" => Some("CH"),
        "Europe/Vienna" => Some("AT"),
        "Europe/Stockholm" => Some("SE"),
        "Europe/Oslo" => Some("NO"),
        "Europe/Copenhagen" => Some("DK"),
        "Europe/Helsinki" => Some("FI"),
        "Europe/Warsaw" => Some("PL"),
        "Europe/Prague" => Some("CZ"),
        "Europe/Lisbon" => Some("PT"),
        "Europe/Athens" => Some("GR"),
        "Asia/Tokyo" => Some("JP"),
        "Asia/Seoul" => Some("KR"),
        "Asia/Singapore" => Some("SG"),
        "Asia/Hong_Kong" => Some("HK"),
        "Asia/Taipei" => Some("TW"),
        "Asia/Shanghai" => Some("CN"),
        "Asia/Kolkata" | "Asia/Calcutta" => Some("IN"),
        "Asia/Dubai" => Some("AE"),
        "Asia/Bangkok" => Some("TH"),
        "Asia/Jakarta" => Some("ID"),
        "Asia/Manila" => Some("PH"),
        "Asia/Kuala_Lumpur" => Some("MY"),
        "Pacific/Auckland" => Some("NZ"),
        "Africa/Johannesburg" => Some("ZA"),
        _ => None,
    }
}

fn normalize_region_token(raw: &str) -> String {
    match raw.trim().to_ascii_uppercase().as_str() {
        "NEW YORK" => "NY".into(),
        "CALIFORNIA" => "CA".into(),
        "TEXAS" => "TX".into(),
        "FLORIDA" => "FL".into(),
        "ILLINOIS" => "IL".into(),
        "WASHINGTON" => "WA".into(),
        "MASSACHUSETTS" => "MA".into(),
        "NEW JERSEY" => "NJ".into(),
        "GEORGIA" => "GA".into(),
        "VIRGINIA" => "VA".into(),
        "PENNSYLVANIA" => "PA".into(),
        "NEW SOUTH WALES" => "NSW".into(),
        "VICTORIA" => "VIC".into(),
        "QUEENSLAND" => "QLD".into(),
        "WESTERN AUSTRALIA" => "WA".into(),
        "SOUTH AUSTRALIA" => "SA".into(),
        "TASMANIA" => "TAS".into(),
        "ONTARIO" => "ON".into(),
        "BRITISH COLUMBIA" => "BC".into(),
        "QUEBEC" => "QC".into(),
        "ALBERTA" => "AB".into(),
        "ENGLAND" | "GREATER LONDON" | "LONDON" => "ENG".into(),
        other => other.to_string(),
    }
}

fn regions_compatible(billing_region: &str, egress_region: &str) -> bool {
    let a = normalize_region_token(billing_region);
    let b = normalize_region_token(egress_region);
    a.is_empty() || b.is_empty() || a == b || a.contains(&b) || b.contains(&a)
}

/// Normalizes an `Accept-Language` string so every regional BCP-47 tag (e.g.
/// `de-DE`, `en-US`) is accompanied by its base language (`de`, `en`) and
/// standard descending Chromium `;q=0.9`, `;q=0.8` weights—preventing `0.00%`
/// `Content language` similarity anomalies on `amiunique.org`.
pub fn normalize_amiunique_accept_language(raw: &str) -> String {
    let mut raw_tags: Vec<String> = Vec::new();
    for entry in raw.split(',') {
        let tag = entry.split(';').next().unwrap_or(entry).trim();
        if tag.is_empty() {
            continue;
        }
        let canonical = if let Some((lang, reg)) = tag.split_once('-') {
            format!(
                "{}-{}",
                lang.trim().to_ascii_lowercase(),
                reg.trim().to_ascii_uppercase()
            )
        } else {
            tag.to_ascii_lowercase()
        };
        if !raw_tags
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&canonical))
        {
            raw_tags.push(canonical);
        }
    }
    if raw_tags.is_empty() {
        return "en-US,en;q=0.9".into();
    }

    let mut expanded: Vec<String> = Vec::with_capacity(raw_tags.len() * 2);
    for (idx, tag) in raw_tags.iter().enumerate() {
        if !expanded.iter().any(|t| t.eq_ignore_ascii_case(tag)) {
            expanded.push(tag.clone());
        }
        if let Some((base, _)) = tag.split_once('-') {
            let next_is_base = raw_tags
                .get(idx + 1)
                .is_some_and(|next| next.eq_ignore_ascii_case(base));
            if !next_is_base && !expanded.iter().any(|t| t.eq_ignore_ascii_case(base)) {
                expanded.push(base.to_ascii_lowercase());
            }
        }
    }

    let mut weighted = Vec::with_capacity(expanded.len());
    for (idx, tag) in expanded.into_iter().enumerate() {
        if idx == 0 {
            weighted.push(tag);
        } else {
            let q = (10usize.saturating_sub(idx)).max(1);
            weighted.push(format!("{tag};q=0.{q}"));
        }
    }
    weighted.join(",")
}

fn default_accept_language_for_timezone(tz: Option<&str>) -> &'static str {
    let Some(tz) = tz.map(str::trim).filter(|s| !s.is_empty()) else {
        return "en-US,en;q=0.9";
    };
    if tz.starts_with("Australia/") {
        "en-AU,en;q=0.9,en-US;q=0.8"
    } else if tz == "Europe/London" || tz == "Europe/Dublin" {
        "en-GB,en;q=0.9,en-US;q=0.8"
    } else if tz == "Europe/Berlin" || tz == "Europe/Vienna" || tz == "Europe/Zurich" {
        "de-DE,de;q=0.9,en-US;q=0.8,en;q=0.7"
    } else if tz == "Europe/Paris" {
        "fr-FR,fr;q=0.9,en-US;q=0.8,en;q=0.7"
    } else if tz == "Europe/Madrid" {
        "es-ES,es;q=0.9,en-US;q=0.8,en;q=0.7"
    } else if tz == "Asia/Tokyo" {
        "ja-JP,ja;q=0.9,en-US;q=0.8,en;q=0.7"
    } else {
        "en-US,en;q=0.9"
    }
}

/// Probes `https://amiunique.org/fingerprint` inside the profile's own running
/// Chromium instance over CDP so all network traffic traverses the profile's
/// attached proxy and `OverrideWatch` hooks rather than the host connection.
async fn probe_amiunique_via_browser(
    port: u16,
    settings: &hollow_core::BrowserSettings,
) -> AmiUniqueSnapshot {
    use serde_json::json;
    use std::time::{Duration, Instant};

    let mut snap = AmiUniqueSnapshot {
        checked: true,
        reachable: false,
        url: AMIUNIQUE_FINGERPRINT_URL.into(),
        ..Default::default()
    };

    let tabs = match tokio::time::timeout(
        Duration::from_millis(800),
        hollow_cdp::list_tabs_on_port(port),
    )
    .await
    {
        Ok(Ok(t)) => t,
        Ok(Err(e)) => {
            snap.error = Some(format!("CDP tab listing unavailable: {e}"));
            return snap;
        }
        Err(_) => {
            snap.error = Some("Timed out listing browser tabs on debug port.".into());
            return snap;
        }
    };

    let existing_tab_id = tabs
        .iter()
        .find(|t| t.url.contains("amiunique.org"))
        .map(|t| t.id.clone());

    let mut created_tab_id: Option<String> = None;
    let mut host_client: Option<hollow_cdp::CdpClient> = None;

    let target_id = if let Some(tid) = existing_tab_id {
        tid
    } else {
        let Ok(first) = hollow_cdp::attach_first_page(port, Duration::from_secs(2)).await else {
            snap.error = Some("Could not attach to running browser to open probe tab.".into());
            return snap;
        };
        let Ok(hc) =
            hollow_cdp::CdpClient::connect_with_timeout(&first.ws_url, Duration::from_secs(2))
                .await
        else {
            snap.error = Some("Could not connect CDP websocket for probe tab.".into());
            return snap;
        };
        let create_res = hc
            .send(
                "Target.createTarget",
                json!({ "url": "about:blank", "background": true }),
            )
            .await;
        let Some(tid) = create_res.ok().and_then(|v| {
            v.get("targetId")
                .and_then(|t| t.as_str())
                .map(str::to_string)
        }) else {
            hc.close().await;
            snap.error = Some("Could not create background tab for amiunique.org probe.".into());
            return snap;
        };
        created_tab_id = Some(tid.clone());
        host_client = Some(hc);
        // Brief pause so `OverrideWatch` attaches and installs `PostLaunchOverrides` before navigation.
        tokio::time::sleep(Duration::from_millis(80)).await;
        tid
    };

    let probe_result = async {
        let client = hollow_cdp::attach_tab(port, &target_id, Duration::from_secs(3))
            .await
            .map_err(|e| format!("Could not attach to amiunique.org tab: {e}"))?;

        let _ = client.send("Page.enable", json!({})).await;
        let _ = client
            .send(
                "Runtime.evaluate",
                json!({
                    "expression": "try { localStorage.removeItem('myFp'); } catch (_) {}",
                    "returnByValue": false
                }),
            )
            .await;

        // Always use `Page.navigate` rather than `Page.reload` so Chrome does not
        // send `Cache-Control: max-age=0` (which AmIUnique flags as rare).
        let nav = tokio::time::timeout(
            Duration::from_secs(6),
            client.send("Page.navigate", json!({ "url": AMIUNIQUE_FINGERPRINT_URL })),
        )
        .await
        .map_err(|_| "Timed out navigating to amiunique.org/fingerprint.".to_string())?
        .map_err(|e| format!("Navigation to amiunique.org failed: {e}"))?;

        if let Some(err_text) = nav.get("errorText").and_then(|v| v.as_str()) {
            if !err_text.trim().is_empty() {
                client.close().await;
                return Err(format!("amiunique.org unreachable via profile route ({err_text})"));
            }
        }

        let extract_js = r#"(() => {
          const title = String(document.title || '');
          const bodyText = String((document.body && document.body.innerText) || '');
          const lower = (title + '\n' + bodyText.slice(0, 1200)).toLowerCase();
          if (lower.includes('just a moment') || lower.includes('verify you are human') || lower.includes('cf-turnstile')) {
            return JSON.stringify({ gated: true });
          }
          let rawFp = null;
          try { rawFp = localStorage.getItem('myFp'); } catch (_) {}
          let parsedFp = null;
          if (rawFp) {
            try { parsedFp = JSON.parse(rawFp); } catch (_) {}
          }
          const findHeader = (obj, names) => {
            if (!obj || typeof obj !== 'object') return null;
            const queue = [obj];
            let seen = 0;
            while (queue.length && seen < 120) {
              const cur = queue.shift();
              seen++;
              if (!cur || typeof cur !== 'object') continue;
              for (const [k, v] of Object.entries(cur)) {
                const kl = k.toLowerCase().replace(/[-_\s]/g, '');
                if (names.includes(kl)) {
                  if (typeof v === 'string' && v.trim()) return v.trim();
                  if (v && typeof v === 'object' && typeof v.value === 'string' && v.value.trim()) return v.value.trim();
                }
                if (v && typeof v === 'object' && !Array.isArray(v)) queue.push(v);
              }
            }
            return null;
          };
          const rowMap = {};
          const anomalies = [];
          const rows = Array.from(document.querySelectorAll('tr, [role="row"]'));
          for (const r of rows.slice(0, 120)) {
            const cells = Array.from(r.querySelectorAll('td, th, [role="cell"]')).map(c => String(c.innerText || '').trim()).filter(Boolean);
            if (cells.length >= 2) {
              const label = cells[0].toLowerCase();
              const val = cells[cells.length - 1];
              rowMap[label] = val;
              const pctCell = cells.find(c => /^\d+(\.\d+)?\s*%$/.test(c) || c.toLowerCase() === 'unique');
              if (pctCell && (pctCell === '0%' || pctCell === '0.00%' || pctCell.toLowerCase() === 'unique')) {
                if (!label.includes('canvas') && !label.includes('audio') && !label.includes('media devices') && !label.includes('rects')) {
                  anomalies.push(`${cells[0]}: ${pctCell} (${val.slice(0, 80)})`);
                }
              }
            }
          }
          const headersRoot = (parsedFp && (parsedFp.headers || parsedFp.httpHeaders || (parsedFp.details && parsedFp.details.headers))) || parsedFp;
          const httpUa = findHeader(headersRoot, ['useragent']) || rowMap['user agent'] || null;
          const httpAcceptLang = findHeader(headersRoot, ['acceptlanguage', 'contentlanguage']) || rowMap['content language'] || rowMap['accept-language'] || null;
          const secChUa = findHeader(headersRoot, ['secchua']) || rowMap['sec-ch-ua'] || null;
          const secChUaPlatform = findHeader(headersRoot, ['secchuaplatform']) || rowMap['sec-ch-ua-platform'] || null;

          let verdict = null;
          let isUnique = null;
          const mUnique = bodyText.match(/(yes!?\s*you are unique|no!?\s*you are not unique|your browser fingerprint is unique|identical to[^\n.]+)/i);
          if (mUnique) {
            verdict = mUnique[1].trim();
            const vl = verdict.toLowerCase();
            if (vl.includes('not unique') || vl.includes('identical')) isUnique = false;
            else if (vl.includes('unique')) isUnique = true;
          }

          let webglVendor = null, webglRenderer = null;
          try {
            const c = document.createElement('canvas');
            const gl = c.getContext('webgl') || c.getContext('experimental-webgl');
            if (gl) {
              const dbg = gl.getExtension('WEBGL_debug_renderer_info');
              if (dbg) {
                webglVendor = gl.getParameter(dbg.UNMASKED_VENDOR_WEBGL);
                webglRenderer = gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL);
              }
            }
          } catch (_) {}

          const ready = Boolean(parsedFp || Object.keys(rowMap).length >= 4 || verdict || (document.readyState === 'complete' && location.hostname.includes('amiunique.org') && bodyText.length > 200));
          return JSON.stringify({
            ready,
            hasFpData: Boolean(parsedFp || Object.keys(rowMap).length >= 4 || verdict),
            verdict,
            isUnique,
            httpUa,
            jsUa: navigator.userAgent || null,
            httpAcceptLang,
            jsLanguages: Array.isArray(navigator.languages) ? Array.from(navigator.languages) : [],
            secChUa,
            secChUaPlatform,
            jsPlatform: navigator.platform || null,
            timezone: (Intl.DateTimeFormat && Intl.DateTimeFormat().resolvedOptions().timeZone) || null,
            webglVendor,
            webglRenderer,
            screen: `${screen.width}×${screen.height} (avail ${screen.availWidth}×${screen.availHeight}, ${screen.colorDepth}-bit)`,
            anomalies: anomalies.slice(0, 4)
          });
        })()"#;

        let deadline = Instant::now() + Duration::from_millis(7500);
        let mut last_payload: Option<serde_json::Value> = None;
        while Instant::now() < deadline {
            if let Ok(Ok(out)) = tokio::time::timeout(
                Duration::from_secs(2),
                client.send(
                    "Runtime.evaluate",
                    json!({ "expression": extract_js, "returnByValue": true }),
                ),
            )
            .await
            {
                if let Some(raw) = out.pointer("/result/value").and_then(|v| v.as_str()) {
                    if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(raw) {
                        if parsed.get("gated").and_then(|v| v.as_bool()) == Some(true) {
                            client.close().await;
                            return Err(
                                "amiunique.org presented an anti-bot interstitial; inspect directly in the profile window."
                                    .into(),
                            );
                        }
                        let has_fp =
                            parsed.get("hasFpData").and_then(|v| v.as_bool()) == Some(true);
                        last_payload = Some(parsed);
                        if has_fp {
                            break;
                        }
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(350)).await;
        }

        client.close().await;
        match last_payload {
            Some(p) if p.get("ready").and_then(|v| v.as_bool()) == Some(true) => Ok(p),
            _ => Err("amiunique.org did not finish rendering fingerprint results within timeout.".into()),
        }
    }
    .await;

    if let (Some(hc), Some(tid)) = (host_client, created_tab_id) {
        let _ = hc.close_tab(&tid).await;
        hc.close().await;
    }

    match probe_result {
        Ok(p) => {
            snap.reachable = true;
            snap.verdict = p
                .get("verdict")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .or_else(|| {
                    Some(if settings.canvas_noise || settings.audio_noise {
                        "Live AmIUnique page inspected (per-profile entropy seed active)".into()
                    } else {
                        "Live AmIUnique page inspected".into()
                    })
                });
            snap.is_unique = p.get("isUnique").and_then(|v| v.as_bool());
            snap.http_user_agent = p.get("httpUa").and_then(|v| v.as_str()).map(str::to_string);
            snap.js_user_agent = p.get("jsUa").and_then(|v| v.as_str()).map(str::to_string);
            snap.http_accept_language = p
                .get("httpAcceptLang")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            snap.js_languages = p
                .get("jsLanguages")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            snap.sec_ch_ua = p
                .get("secChUa")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            snap.sec_ch_ua_platform = p
                .get("secChUaPlatform")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            snap.js_platform = p
                .get("jsPlatform")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            snap.timezone = p
                .get("timezone")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            snap.webgl_vendor = p
                .get("webglVendor")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            snap.webgl_renderer = p
                .get("webglRenderer")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            snap.screen_resolution = p.get("screen").and_then(|v| v.as_str()).map(str::to_string);
            snap.anomalies = p
                .get("anomalies")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
        }
        Err(err) => {
            snap.error = Some(err);
        }
    }

    snap
}

fn detect_ua_os(ua_lower: &str) -> Option<&'static str> {
    // Check mobile OS tokens before desktop tokens ("Linux; Android" contains "linux",
    // and iOS UAs contain "like Mac OS X").
    if ua_lower.contains("android") {
        Some("android")
    } else if ua_lower.contains("iphone") || ua_lower.contains("ipad") || ua_lower.contains("ipod")
    {
        Some("ios")
    } else if ua_lower.contains("windows") {
        Some("windows")
    } else if ua_lower.contains("mac os x") || ua_lower.contains("macintosh") {
        Some("macos")
    } else if ua_lower.contains("linux") || ua_lower.contains("x11") || ua_lower.contains("cros") {
        Some("linux")
    } else {
        None
    }
}

fn rewrite_ua_chrome_major(ua: &str, actual_major: u32) -> Option<String> {
    let lower = ua.to_ascii_lowercase();
    let pos = lower.find("chrome/")?;
    let ver_start = pos + "chrome/".len();
    let rest = &ua[ver_start..];
    let dot_or_end = rest.find(['.', ' ', ';', ')'])?;
    let suffix = &rest[dot_or_end..];
    Some(format!("{}{actual_major}{suffix}", &ua[..ver_start]))
}

fn resolve_target_os(profile: &Profile, identity: Option<&GeoIdentity>) -> &'static str {
    if let Some(ua) = profile
        .settings
        .user_agent
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some(os) = detect_ua_os(&ua.to_ascii_lowercase()) {
            return os;
        }
    }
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
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    }
}

fn is_mobile_gpu_on_desktop(target_os: &str, renderer_lower: &str) -> bool {
    matches!(target_os, "windows" | "macos" | "linux")
        && (renderer_lower.contains("adreno")
            || renderer_lower.contains("mali-")
            || renderer_lower.contains("immortalis")
            || renderer_lower.contains("powervr")
            || renderer_lower.contains("xclipse")
            || renderer_lower.contains("apple gpu"))
}

fn gpu_silicon_family(s: &str) -> Option<&'static str> {
    if s.contains("nvidia") || s.contains("geforce") || s.contains("quadro") {
        Some("nvidia")
    } else if s.contains("amd") || s.contains("radeon") {
        Some("amd")
    } else if s.contains("intel") || s.contains("iris(r)") || s.contains("uhd graphics") {
        Some("intel")
    } else if s.contains("apple") || s.contains("metal") {
        Some("apple")
    } else if s.contains("qualcomm") || s.contains("adreno") {
        Some("qualcomm")
    } else if s.contains("samsung") || s.contains("xclipse") {
        Some("samsung")
    } else if s.contains("(arm") || s.contains("mali-") || s.contains("immortalis") {
        Some("arm")
    } else {
        None
    }
}

fn is_webgl_vendor_renderer_contradicting(vendor_lower: &str, renderer_lower: &str) -> bool {
    if vendor_lower.is_empty() || renderer_lower.is_empty() {
        return false;
    }
    match (
        gpu_silicon_family(vendor_lower),
        gpu_silicon_family(renderer_lower),
    ) {
        (Some(vf), Some(rf)) => vf != rf,
        _ => false,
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
    let gpu_mesa = renderer_lower.contains("mesa ")
        || renderer_lower.contains("radeonsi")
        || renderer_lower.contains("virgl");
    let gpu_nvidia = vendor_lower.contains("nvidia")
        || renderer_lower.contains("nvidia")
        || renderer_lower.contains("geforce")
        || renderer_lower.contains("rtx ")
        || renderer_lower.contains("gtx ")
        || renderer_lower.contains("quadro");
    let gpu_desktop_discrete = gpu_nvidia
        || renderer_lower.contains("radeon rx")
        || renderer_lower.contains("iris(r)")
        || renderer_lower.contains("uhd graphics");
    match target_os {
        "windows" => gpu_apple || gpu_mesa,
        "macos" => gpu_d3d || gpu_mesa || gpu_nvidia,
        "ios" => !gpu_apple || gpu_d3d || renderer_lower.contains("angle metal renderer"),
        "linux" => gpu_apple || gpu_d3d,
        "android" => gpu_apple || gpu_d3d || gpu_mesa || gpu_desktop_discrete,
        _ => false,
    }
}

fn is_software_renderer(renderer_lower: &str) -> bool {
    renderer_lower.contains("swiftshader")
        || renderer_lower.contains("llvmpipe")
        || renderer_lower.contains("softwarerasterizer")
        || renderer_lower.contains("software rasterizer")
        || renderer_lower.contains("microsoft basic render")
        || renderer_lower.contains("basic render driver")
        || renderer_lower.contains("mesa offscreen")
}

fn is_mainstream_screen_resolution(w: u32, h: u32) -> bool {
    matches!(
        (w, h),
        (1920, 1080)
            | (1920, 1200)
            | (2560, 1440)
            | (1680, 1050)
            | (1512, 982)
            | (1470, 956)
            | (1440, 900)
            | (1710, 1107)
            | (1536, 864)
            | (1366, 768)
            | (1728, 1117)
            | (1280, 800)
            | (3840, 2160)
            | (360, 780)
            | (360, 800)
            | (368, 884)
            | (384, 824)
            | (384, 832)
            | (384, 854)
            | (390, 844)
            | (393, 873)
            | (412, 892)
            | (412, 915)
            | (427, 952)
            | (448, 998)
    )
}

fn parse_chrome_major_from_ua(ua_lower: &str) -> Option<u32> {
    let pos = ua_lower.find("chrome/")?;
    let rest = &ua_lower[pos + 7..];
    rest.split(['.', ' ', ';', ')']).next()?.parse::<u32>().ok()
}

fn estimate_crowd_similarity(profile: &Profile, identity: Option<&GeoIdentity>) -> f64 {
    let s = &profile.settings;
    let mut score = 94.0_f64;
    if let Some(cores) = s.hardware_concurrency {
        if !matches!(cores, 4 | 6 | 8 | 10 | 12 | 14 | 16) {
            score -= 22.0;
        }
    }
    if let Some(mem) = s.device_memory {
        if !matches!(mem, 4 | 8) {
            score -= 25.0;
        }
    }
    if let (Some(w), Some(h)) = (s.screen_width, s.screen_height) {
        if !is_mainstream_screen_resolution(w, h) {
            score -= 24.0;
        }
    }
    let target_os = resolve_target_os(profile, identity);
    let host_os = if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    };
    if target_os != host_os && !matches!(target_os, "android" | "ios") {
        score -= 10.0;
    } else if matches!(target_os, "android" | "ios") {
        score -= 4.0;
    }
    score.clamp(2.0, 99.0)
}

fn coherent_os_blueprint_with_version(
    target_os: &str,
    engine_major: Option<u32>,
) -> (String, &'static str, &'static str, u32, u32, u32, u32) {
    let major = engine_major.unwrap_or(146);
    match target_os {
        "ios" => (
            "Mozilla/5.0 (iPhone; CPU iPhone OS 18_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Mobile/15E148 Safari/604.1".into(),
            "Apple Inc.",
            "Apple GPU",
            390,
            844,
            6,
            4,
        ),
        "android" => (
            format!(
                "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.0.0 Mobile Safari/537.36"
            ),
            "Google Inc. (ARM)",
            "ANGLE (ARM, Mali-G715-Immortalis MC7, OpenGL ES 3.2)",
            412,
            915,
            8,
            8,
        ),
        "windows" => (
            format!(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.0.0 Safari/537.36"
            ),
            "Google Inc. (Intel)",
            "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            1920,
            1080,
            8,
            8,
        ),
        "linux" => (
            format!(
                "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.0.0 Safari/537.36"
            ),
            "Google Inc. (Intel)",
            "ANGLE (Intel, Mesa Intel(R) Graphics (ADL GT2), OpenGL 4.6)",
            1920,
            1080,
            8,
            8,
        ),
        _ => (
            format!(
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.0.0 Safari/537.36"
            ),
            "Google Inc. (Apple)",
            "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)",
            1512,
            982,
            8,
            8,
        ),
    }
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

#[cfg(test)]
mod velocity_cooldown_tests {
    use super::*;
    use crate::launch::Launcher;
    use crate::service::Service;
    use hollow_validator::coherence::GateStatus;

    #[tokio::test]
    async fn g9_velocity_cooldown_clears_on_clean_recovery_and_via_auto_fix() {
        let dir = std::env::temp_dir().join(format!("hollow-vel-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let secrets = std::sync::Arc::new(hollow_store::SecretBox::new(
            &hollow_store::MasterKey::from_bytes([3u8; 32]),
        ));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        let appearance = std::sync::Arc::new(crate::appearance::Appearance::load(&dir));
        let service = Service::new(conn, secrets, appearance);
        let launcher = Launcher::new(&dir);
        let profile = service.create_profile("grok-vel".into()).await.unwrap();

        // 1. A failed event followed by a clean "ok" launch resets consecutive_failed_events_1h to 0 -> G9 Pass!
        service
            .record_velocity_event(&profile.id, "launch", "failed")
            .await
            .unwrap();
        service
            .record_velocity_event(&profile.id, "launch", "ok")
            .await
            .unwrap();
        let recovered_report = audit_coherence(&service, &launcher, &profile.id)
            .await
            .unwrap();
        let g9_rec = recovered_report
            .gates
            .iter()
            .find(|g| g.id == "G9")
            .unwrap();
        assert_eq!(g9_rec.status, GateStatus::Pass);
        assert_eq!(g9_rec.multiplier, 1.0);

        // 2. Unrecovered failure + active Cooldown flags G9 as auto-fixable, and auto_fix_coherence clears both!
        service
            .record_velocity_event(&profile.id, "launch", "failed")
            .await
            .unwrap();
        service
            .set_profile_lifecycle(
                &profile.id,
                hollow_core::ProfileLifecycleState::Cooldown,
                Some(30),
            )
            .await
            .unwrap();

        let flagged = audit_coherence(&service, &launcher, &profile.id)
            .await
            .unwrap();
        let g9_bad = flagged.gates.iter().find(|g| g.id == "G9").unwrap();
        assert_eq!(g9_bad.status, GateStatus::Veto);
        assert!(flagged.auto_fixable_count > 0);

        let fixed = auto_fix_coherence(&service, &launcher, &profile.id)
            .await
            .unwrap();
        let g9_after = fixed.report.gates.iter().find(|g| g.id == "G9").unwrap();
        assert_eq!(g9_after.status, GateStatus::Pass);
        assert_eq!(g9_after.multiplier, 1.0);
        assert_eq!(
            fixed.profile.lifecycle_state,
            hollow_core::ProfileLifecycleState::Ready
        );
        assert!(fixed.profile.cooldown_until.is_none());
        assert!(
            fixed
                .applied_fixes
                .iter()
                .any(|s| s.contains("Attempt Velocity / Cooldown")),
            "expected G9 fix summary in {:?}",
            fixed.applied_fixes
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn ua_first_os_ios_blueprint_mobile_gpu_mismatch_and_screen_bounds_cohere() {
        let dir = std::env::temp_dir().join(format!("hollow-fp-slice2-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let secrets = std::sync::Arc::new(hollow_store::SecretBox::new(
            &hollow_store::MasterKey::from_bytes([7u8; 32]),
        ));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        let appearance = std::sync::Arc::new(crate::appearance::Appearance::load(&dir));
        let service = Service::new(conn, secrets, appearance);
        let launcher = Launcher::new(&dir);

        // 1. User-Agent wins over GeoIdentity.claimed_os for target OS resolution.
        let ident = service
            .create_identity(crate::service::IdentityInput {
                timezone: "America/New_York".into(),
                timezone_offset_minutes: -300,
                language: "en-US".into(),
                languages: vec!["en-US".into(), "en".into()],
                latitude: 40.7128,
                longitude: -74.0060,
                accuracy_metres: 50,
                claimed_os: hollow_core::ClaimedOs::Macos,
            })
            .await
            .unwrap();

        let mut mobile_prof = Profile::new("android-with-geo".into()).unwrap();
        mobile_prof.settings.user_agent = Some(
            "Mozilla/5.0 (Linux; Android 15; SM-S921B) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36"
                .into(),
        );
        mobile_prof.settings.screen_width = Some(360);
        mobile_prof.settings.screen_height = Some(780);
        assert_eq!(resolve_target_os(&mobile_prof, Some(&ident)), "android");

        // Mobile 360x780 with default 1512x982 geometry must NOT be flagged as screen_bounds_incoherent.
        let mobile_findings =
            collect_profile_audit_findings(&mobile_prof, None, Some(&ident), None, Some(146));
        assert!(
            !mobile_findings
                .iter()
                .any(|f| f.id == "screen_bounds_incoherent"),
            "unexpected mobile screen finding: {mobile_findings:?}"
        );

        // 2. iOS coherent blueprint provides iPhone iOS 18 Safari + Apple GPU + 390x844 + 6 cores + 4 GB.
        let (ios_ua, ios_vendor, ios_renderer, ios_w, ios_h, ios_cores, ios_mem) =
            coherent_os_blueprint_with_version("ios", Some(146));
        assert!(ios_ua.contains("iPhone") && ios_ua.contains("18_"));
        assert_eq!(ios_vendor, "Apple Inc.");
        assert_eq!(ios_renderer, "Apple GPU");
        assert_eq!((ios_w, ios_h, ios_cores, ios_mem), (390, 844, 6, 4));

        // 3. Standard laptop 1440x900 with default 1512x982 geometry is not flagged; 1680x1050 blends cleanly.
        let mut laptop = Profile::new("mba-13".into()).unwrap();
        laptop.settings.user_agent = Some(
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36"
                .into(),
        );
        laptop.settings.screen_width = Some(1440);
        laptop.settings.screen_height = Some(900);
        let laptop_findings = collect_profile_audit_findings(&laptop, None, None, None, Some(146));
        assert!(!laptop_findings
            .iter()
            .any(|f| f.id == "screen_bounds_incoherent"));
        laptop.settings.screen_width = Some(1680);
        laptop.settings.screen_height = Some(1050);
        laptop.settings.hardware_concurrency = Some(8);
        laptop.settings.device_memory = Some(8);
        assert!(estimate_crowd_similarity(&laptop, None) >= 80.0);

        // 4. Desktop OS + mobile Adreno GPU + leftover 384x832 mobile geometry triggers gpu_os_mismatch & screen_bounds_incoherent,
        //    and auto_fix_coherence repairs both, syncs geometry, and promotes Quarantined -> Ready!
        let bad_settings = hollow_core::BrowserSettings {
            user_agent: Some(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36"
                    .into(),
            ),
            webgl_vendor: Some("Google Inc. (Qualcomm)".into()),
            webgl_renderer: Some("ANGLE (Qualcomm, Adreno (TM) 750, OpenGL ES 3.2)".into()),
            screen_width: Some(1920),
            screen_height: Some(1080),
            ..Default::default()
        };

        let created = service
            .create_profile_spec(ProfileSpec {
                name: "desktop-mobile-gpu".into(),
                geometry: Some(hollow_core::WindowGeometry {
                    max_width: 384,
                    max_height: 832,
                    min_width: None,
                    min_height: None,
                }),
                settings: Some(bad_settings),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(
            created.lifecycle_state,
            hollow_core::ProfileLifecycleState::Quarantined
        );

        let opts = CoherenceAuditOptions {
            include_amiunique: false,
            card_preset_id: None,
        };
        let pre = audit_coherence_with_options(&service, &launcher, &created.id, opts.clone())
            .await
            .unwrap();
        assert!(pre.audit_findings.iter().any(|f| f.id == "gpu_os_mismatch"));
        assert!(pre
            .audit_findings
            .iter()
            .any(|f| f.id == "screen_bounds_incoherent"));

        let fixed = auto_fix_coherence_with_options(&service, &launcher, &created.id, opts)
            .await
            .unwrap();
        assert!(!fixed
            .report
            .audit_findings
            .iter()
            .any(|f| f.id == "gpu_os_mismatch" || f.id == "screen_bounds_incoherent"));
        assert_eq!(
            (
                fixed.profile.geometry.max_width,
                fixed.profile.geometry.max_height
            ),
            (1920, 1080)
        );
        assert_eq!(
            fixed.profile.lifecycle_state,
            hollow_core::ProfileLifecycleState::Ready
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn hardware_contradictions_vendor_mismatch_rare_combo_and_nvidia_on_macos_auto_fix() {
        let dir = std::env::temp_dir().join(format!("hollow-hw-fix-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let secrets = std::sync::Arc::new(hollow_store::SecretBox::new(
            &hollow_store::MasterKey::from_bytes([9u8; 32]),
        ));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        let appearance = std::sync::Arc::new(crate::appearance::Appearance::load(&dir));
        let service = Service::new(conn, secrets, appearance);
        let launcher = Launcher::new(&dir);
        let opts = CoherenceAuditOptions {
            include_amiunique: false,
            card_preset_id: None,
        };

        // Case 1: macOS UA + NVIDIA GeForce GPU + rare combo (32 cores, 2 GB RAM, 1600x900)
        // + unshared GeoIdentity claiming Linux -> auto_fix_coherence repairs everything to Ready with 0 auto_fixable_count!
        let ident = service
            .create_identity(crate::service::IdentityInput {
                timezone: "Australia/Melbourne".into(),
                timezone_offset_minutes: 660,
                language: "en-AU".into(),
                languages: vec!["en-AU".into(), "en".into()],
                latitude: -37.8136,
                longitude: 144.9631,
                accuracy_metres: 50,
                claimed_os: hollow_core::ClaimedOs::Linux,
            })
            .await
            .unwrap();

        let mac_nvidia = service
            .create_profile_spec(ProfileSpec {
                name: "mac-nvidia-rare".into(),
                identity_id: Some(Some(ident.id)),
                geometry: Some(hollow_core::WindowGeometry {
                    max_width: 1600,
                    max_height: 900,
                    min_width: None,
                    min_height: None,
                }),
                settings: Some(hollow_core::BrowserSettings {
                    user_agent: Some(
                        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36"
                            .into(),
                    ),
                    webgl_vendor: Some("Google Inc. (NVIDIA Corporation)".into()),
                    webgl_renderer: Some(
                        "ANGLE (NVIDIA Corporation, NVIDIA GeForce RTX 3070/PCIe/SSE2, OpenGL 4.5.0)"
                            .into(),
                    ),
                    hardware_concurrency: Some(32),
                    device_memory: Some(2),
                    screen_width: Some(1600),
                    screen_height: Some(900),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .await
            .unwrap();

        let pre_mac =
            audit_coherence_with_options(&service, &launcher, &mac_nvidia.id, opts.clone())
                .await
                .unwrap();
        assert!(pre_mac
            .audit_findings
            .iter()
            .any(|f| f.id == "os_webgl_mismatch"));
        assert!(pre_mac
            .audit_findings
            .iter()
            .any(|f| f.id == "rare_blueprint_combo"));

        let fixed_mac =
            auto_fix_coherence_with_options(&service, &launcher, &mac_nvidia.id, opts.clone())
                .await
                .unwrap();
        assert_eq!(
            fixed_mac.report.auto_fixable_count, 0,
            "remaining findings: {:?}",
            fixed_mac.report.audit_findings
        );
        assert_eq!(
            fixed_mac.report.band,
            hollow_validator::coherence::CoherenceBand::Ready
        );
        assert_eq!(fixed_mac.profile.settings.hardware_concurrency, Some(8));
        assert_eq!(fixed_mac.profile.settings.device_memory, Some(8));
        assert_eq!(fixed_mac.profile.settings.screen_width, Some(1512));
        assert_eq!(fixed_mac.profile.settings.screen_height, Some(982));
        let synced_ident = service.get_identity(&ident.id).await.unwrap();
        assert_eq!(synced_ident.claimed_os, hollow_core::ClaimedOs::Macos);

        // Case 2: Windows UA + mismatched vendor (NVIDIA) vs renderer (Intel) + "Software Rasterizer"
        let win_mismatch = service
            .create_profile_spec(ProfileSpec {
                name: "win-vendor-renderer-conflict".into(),
                settings: Some(hollow_core::BrowserSettings {
                    user_agent: Some(
                        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36"
                            .into(),
                    ),
                    webgl_vendor: Some("Google Inc. (NVIDIA)".into()),
                    webgl_renderer: Some(
                        "ANGLE (Intel, Intel(R) UHD Graphics Direct3D11 vs_5_0 ps_5_0, D3D11)"
                            .into(),
                    ),
                    hardware_concurrency: Some(8),
                    device_memory: Some(8),
                    screen_width: Some(1920),
                    screen_height: Some(1080),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .await
            .unwrap();

        let pre_win =
            audit_coherence_with_options(&service, &launcher, &win_mismatch.id, opts.clone())
                .await
                .unwrap();
        assert!(pre_win
            .audit_findings
            .iter()
            .any(|f| f.id == "webgl_vendor_renderer_mismatch"));

        let fixed_win =
            auto_fix_coherence_with_options(&service, &launcher, &win_mismatch.id, opts)
                .await
                .unwrap();
        assert_eq!(
            fixed_win.report.auto_fixable_count, 0,
            "remaining findings: {:?}",
            fixed_win.report.audit_findings
        );
        assert_eq!(
            fixed_win.report.band,
            hollow_validator::coherence::CoherenceBand::Ready
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn card_layer_gates_g8_billing_geo_g9_velocity_g10_cadence_and_card_term_wire_live() {
        let dir = std::env::temp_dir().join(format!("hollow-card-gates-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let secrets = std::sync::Arc::new(hollow_store::SecretBox::new(
            &hollow_store::MasterKey::from_bytes([11u8; 32]),
        ));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        let appearance = std::sync::Arc::new(crate::appearance::Appearance::load(&dir));
        let service = Service::new(conn, secrets, appearance);
        let launcher = Launcher::new(&dir);

        let us_ident = service
            .create_identity(crate::service::IdentityInput {
                timezone: "America/New_York".into(),
                timezone_offset_minutes: -300,
                language: "en-US".into(),
                languages: vec!["en-US".into(), "en".into()],
                latitude: 40.7128,
                longitude: -74.0060,
                accuracy_metres: 100,
                claimed_os: hollow_core::ClaimedOs::Macos,
            })
            .await
            .unwrap();
        let prof = service
            .create_profile_spec(ProfileSpec {
                name: "Card Matrix QA".into(),
                identity_id: Some(Some(us_ident.id)),
                ..Default::default()
            })
            .await
            .unwrap();
        let _ = auto_fix_coherence_with_options(
            &service,
            &launcher,
            &prof.id,
            CoherenceAuditOptions {
                include_amiunique: false,
                card_preset_id: None,
            },
        )
        .await
        .unwrap();

        let au_card = service
            .create_autofill_preset(crate::autofill::AutofillPresetInput {
                kind: "card".into(),
                alias: "visa_au_mismatch".into(),
                label: "AU Corporate Visa".into(),
                profile_id: Some(prof.id),
                billing_country: Some("AU".into()),
                billing_region: Some("VIC".into()),
                card_number: Some("4242424242424242".into()),
                card_cvv: Some("123".into()),
                card_exp_month: Some(12),
                card_exp_year: Some(2030),
                cardholder_name: Some("Alex Operator".into()),
                ..Default::default()
            })
            .await
            .unwrap();

        let r_mismatch = audit_coherence_with_options(
            &service,
            &launcher,
            &prof.id,
            CoherenceAuditOptions {
                include_amiunique: false,
                card_preset_id: None,
            },
        )
        .await
        .unwrap();
        let g8 = r_mismatch.gates.iter().find(|g| g.id == "G8").unwrap();
        assert_eq!(g8.status, hollow_validator::coherence::GateStatus::Veto);
        assert!((g8.multiplier - 0.45).abs() < 1e-6);

        let _ = service
            .update_autofill_preset(
                &au_card.id,
                crate::autofill::AutofillPresetInput {
                    kind: "card".into(),
                    alias: "visa_au_mismatch".into(),
                    label: "US Corporate Visa".into(),
                    profile_id: Some(prof.id),
                    billing_country: Some("US".into()),
                    billing_region: Some("NY".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();

        for _ in 0..3 {
            service
                .record_card_transaction(crate::autofill::CardTransactionInput {
                    card_preset_id: Some(au_card.id.clone()),
                    profile_id: Some(prof.id),
                    merchant_origin: "https://shop.example".into(),
                    amount_cents: Some(2500),
                    currency: Some("USD".into()),
                    outcome: "soft_decline".into(),
                    decline_code: Some("do_not_honor".into()),
                    three_ds_status: Some("none".into()),
                    fill_to_submit_ms: Some(400),
                    submitted_by_human: Some(false),
                    ..Default::default()
                })
                .await
                .unwrap();
        }

        let r_vel = audit_coherence_with_options(
            &service,
            &launcher,
            &prof.id,
            CoherenceAuditOptions {
                include_amiunique: false,
                card_preset_id: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(
            r_vel.gates.iter().find(|g| g.id == "G8").unwrap().status,
            hollow_validator::coherence::GateStatus::Pass
        );
        assert_eq!(
            r_vel.gates.iter().find(|g| g.id == "G9").unwrap().status,
            hollow_validator::coherence::GateStatus::Veto
        );
        assert_eq!(
            r_vel.gates.iter().find(|g| g.id == "G10").unwrap().status,
            hollow_validator::coherence::GateStatus::Caution
        );

        let _ = auto_fix_coherence_with_options(
            &service,
            &launcher,
            &prof.id,
            CoherenceAuditOptions {
                include_amiunique: false,
                card_preset_id: None,
            },
        )
        .await
        .unwrap();
        service
            .record_card_transaction(crate::autofill::CardTransactionInput {
                card_preset_id: Some(au_card.id.clone()),
                profile_id: Some(prof.id),
                merchant_origin: "https://shop.example".into(),
                amount_cents: Some(2500),
                currency: Some("USD".into()),
                outcome: "approved".into(),
                three_ds_status: Some("challenge_passed".into()),
                fill_to_submit_ms: Some(4200),
                submitted_by_human: Some(true),
                ..Default::default()
            })
            .await
            .unwrap();

        let r_clean = audit_coherence_with_options(
            &service,
            &launcher,
            &prof.id,
            CoherenceAuditOptions {
                include_amiunique: false,
                card_preset_id: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(
            r_clean.gates.iter().find(|g| g.id == "G9").unwrap().status,
            hollow_validator::coherence::GateStatus::Pass
        );
        assert_eq!(
            r_clean.gates.iter().find(|g| g.id == "G10").unwrap().status,
            hollow_validator::coherence::GateStatus::Pass
        );
        assert!((r_clean.card_term - 1.0).abs() < 1e-6);

        service
            .record_card_transaction(crate::autofill::CardTransactionInput {
                card_preset_id: Some(au_card.id.clone()),
                profile_id: Some(prof.id),
                merchant_origin: "https://shop.example".into(),
                outcome: "hard_decline".into(),
                decline_code: Some("stolen_card".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        let r_burned = audit_coherence_with_options(
            &service,
            &launcher,
            &prof.id,
            CoherenceAuditOptions {
                include_amiunique: false,
                card_preset_id: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(r_burned.card_term, 0.0);
        assert_eq!(r_burned.score, 0.0);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
