//! 4-Pillar, 10-Gate Multiplicative Profile Coherence Engine & Offline Storage Forensics.
//!
//! # Architecture
//!
//! Flat additive averages mask fatal cross-layer contradictions (for example, a
//! profile with clean static settings sharing a dedicated static exit IP with
//! three other profiles, or replaying a stale `cf_clearance` token after a
//! proxy change). This module computes four normalized 0–100 pillars:
//!
//! - `L1` (`ip_network`, weight `0.30`): proxy configuration, leak lock, IP isolation
//! - `L2` (`transport_wire`, weight `0.20`): OS/TLS/proxy transport alignment
//! - `L3` (`browser_hardware`, weight `0.25`): static & live browser/GPU/UA coherence
//! - `L4` (`storage_maturity`, weight `0.25`): cookie age dispersion, DOM storage parity, WAF hygiene
//!
//! and multiplies their weighted sum by ten deterministic coherence gates
//! (`G1`–`G10`, each bounded to `0.15..=1.00`), then by an optional `CardTerm`
//! multiplier in `0.0..=1.0` (1.0 outside a card context):
//!
//! ```text
//! score = (0.30*L1 + 0.20*L2 + 0.25*L3 + 0.25*L4) * (G1 * G2 * ... * G10) * CardTerm
//! ```
//!
//! Results are presented in three honest operational bands:
//! - `ready` (`>= 75.0`): coherent configuration, no blocking contradictions
//! - `caution` (`50.0..75.0`): fixable drift or cold-profile warning
//! - `veto` (`< 50.0`): high friction risk; remediate before launch
//!
//! This is a diagnostic hygiene auditor—never a stealth certification or ban-proof guarantee.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Report, Severity};

/// Honest operational readiness band derived from the multiplicative score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CoherenceBand {
    /// Score >= 75.0 — coherent across checked layers.
    Ready,
    /// Score 50.0..75.0 — fixable drift or advisory caution.
    Caution,
    /// Score < 50.0 — high friction risk; fix contradictions before launch.
    Veto,
}

impl CoherenceBand {
    pub fn from_score(score: f64) -> Self {
        if score >= 75.0 {
            Self::Ready
        } else if score >= 50.0 {
            Self::Caution
        } else {
            Self::Veto
        }
    }
}

/// Pass/caution/veto status for an individual coherence gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GateStatus {
    Pass,
    Caution,
    Veto,
}

/// One of the ten deterministic cross-layer coherence gates (`G1`–`G10`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CoherenceGate {
    /// Stable gate identifier (`G1`..`G10`).
    pub id: String,
    /// Human-readable gate title.
    pub name: String,
    /// Multiplicative factor in `0.15..=1.00`.
    pub multiplier: f64,
    pub status: GateStatus,
    /// Machine-readable remediation code (e.g. `ok`, `workspace_ip_collision`, `stale_waf_tokens`).
    pub remediation_code: String,
    /// Short explanation of what the gate observed.
    pub summary: String,
    /// Concrete operator fix when `status != Pass`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remedy: Option<String>,
}

/// Normalized 0–100 scores for the four diagnostic pillars plus their weighted baseline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PillarScores {
    pub ip_network: f64,
    pub transport_wire: f64,
    pub browser_hardware: f64,
    pub storage_maturity: f64,
    pub additive_baseline: f64,
}

/// One WAF clearance or bot-management cookie detected on disk or in a live jar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WafTokenFinding {
    pub name: String,
    pub host_key: String,
    pub vendor: String,
    /// True when the profile's current egress IP differs from its previous launch IP
    /// (or a proxy route change makes an IP/TLS-bound clearance token likely stale).
    pub stale_cross_ip: bool,
}

/// Thermodynamic lifecycle stage of a profile's browser storage.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StorageLifecycleStage {
    /// No cookies, LocalStorage, or IndexedDB exist yet.
    #[default]
    DayZeroCold,
    /// Early organic browsing state (< 48h span or < 15 cookies).
    Warming,
    /// Aged multi-day state with organic revisits and coupled DOM storage.
    Mature,
    /// Synthetic cookie burst (many hosts in < 30 min with near-zero revisits).
    SyntheticBurst,
    /// Large cookie jar decoupled from empty LocalStorage and IndexedDB.
    StorageDecoupled,
    /// Egress IP rotated while IP/TLS-bound WAF clearance tokens remain in jar.
    RouteRotatedStaleWaf,
}

/// Read-only on-disk storage maturity & WAF cookie forensics for a profile's `user_data_dir`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StorageForensics {
    /// Whether a Chromium `Cookies` SQLite database was found and inspected.
    pub cookies_db_found: bool,
    pub total_cookies: usize,
    pub distinct_hosts: usize,
    /// Hours between the oldest and newest `creation_utc` cookie timestamps.
    pub cookie_age_span_hours: f64,
    /// Cookies whose `last_update_utc > creation_utc` (schema v18+), indicating organic revisits.
    pub updated_cookie_count: usize,
    /// CHIPS partitioned cookies (`top_frame_site_key != ''`).
    pub partitioned_cookie_count: usize,
    /// Cookies encrypted with Windows App-Bound Encryption (`v20` prefix) that cannot be
    /// decrypted across machines or non-elevated binaries.
    pub v20_abe_cookie_count: usize,
    /// True when >= 25 cookies across >= 10 hosts were created within 30 minutes with
    /// minimal revisit updates (synthetic Cookie Robot burst pattern).
    pub cookie_robot_burst_detected: bool,
    pub local_storage_present: bool,
    pub indexed_db_present: bool,
    /// True when a large cookie jar (>= 20 cookies) exists alongside empty Local Storage
    /// and empty IndexedDB (classic offline JSON cookie import decoupling).
    pub storage_decoupled: bool,
    /// Detected WAF clearance / bot-management tokens.
    pub waf_tokens: Vec<WafTokenFinding>,
    /// True when no cookies or storage exist yet (Day-0 cold profile).
    pub is_day_zero_cold: bool,
    /// Lifecycle state classification derived from storage age, coupling, and WAF freshness.
    #[serde(default)]
    pub lifecycle_stage: StorageLifecycleStage,
}

impl StorageForensics {
    pub fn stale_waf_token_count(&self) -> usize {
        self.waf_tokens.iter().filter(|t| t.stale_cross_ip).count()
    }

    /// Classifies the current storage forensics into a deterministic lifecycle stage.
    pub fn classify_lifecycle(&self) -> StorageLifecycleStage {
        if self.stale_waf_token_count() > 0 {
            StorageLifecycleStage::RouteRotatedStaleWaf
        } else if self.cookie_robot_burst_detected {
            StorageLifecycleStage::SyntheticBurst
        } else if self.storage_decoupled {
            StorageLifecycleStage::StorageDecoupled
        } else if self.is_day_zero_cold {
            StorageLifecycleStage::DayZeroCold
        } else if self.cookie_age_span_hours >= 48.0
            && self.total_cookies >= 15
            && self.updated_cookie_count >= 3
            && (self.local_storage_present || self.indexed_db_present)
        {
            StorageLifecycleStage::Mature
        } else {
            StorageLifecycleStage::Warming
        }
    }
}

/// Workspace-level IP collision details for Gate G6.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorkspaceIpCollision {
    /// Observed exit IP or shared proxy endpoint that collides.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_endpoint: Option<String>,
    /// Names of other profiles in the same workspace sharing that exit IP / proxy endpoint.
    pub colliding_profiles: Vec<String>,
    /// True when the shared IP is known CGNAT/mobile where sharing is expected.
    pub is_cgnat: bool,
}

impl WorkspaceIpCollision {
    pub fn has_collision(&self) -> bool {
        !self.is_cgnat && !self.colliding_profiles.is_empty()
    }
}

/// Transport-layer alignment state for Gate G1 (populated when wire/echo data is known).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TransportAlignment {
    #[default]
    AlignedOrUnprobed,
    TcpOsMismatch,
    TlsOrPqSpoofFail,
}

/// IP reputation / anonymizer classification for Gate G2 (populated when IP intel is known).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AnonymizerStatus {
    #[default]
    CleanOrUnprobed,
    LowConfidenceCgnat,
    HighRiskProxyOrDatacenter,
}

/// Geo / locale / WebRTC alignment state for Gate G3.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GeoLocaleAlignment {
    #[default]
    Aligned,
    MinorDrift,
    MismatchOrLeak,
}

/// One concrete configuration or hygiene finding surfaced in the short audit report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CoherenceAuditFinding {
    /// Stable finding identifier (e.g. `proxy_required_disabled`, `os_webgl_mismatch`).
    pub id: String,
    /// Domain category: `network`, `geo`, `browser`, `entropy`, `storage`.
    pub category: String,
    /// Severity level: `fatal`, `warning`, or `info`.
    pub severity: String,
    /// Short title for scannable audit reports.
    pub title: String,
    /// Concise explanation of what was observed.
    pub detail: String,
    /// True when Hollow's Quick Fix can automatically repair this setting safely.
    pub auto_fixable: bool,
    /// Human-readable description of the automatic fix that will be applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix_action: Option<String>,
}

/// Live browser-routed telemetry observed on `https://amiunique.org/fingerprint`
/// inside the profile's own Chromium instance (traversing its attached proxy and
/// post-launch overrides).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AmiUniqueSnapshot {
    /// Whether an AmIUnique live browser check was attempted during this audit.
    pub checked: bool,
    /// Whether `amiunique.org` was reachable and returned fingerprint attributes.
    pub reachable: bool,
    /// Canonical probe URL (`https://amiunique.org/fingerprint`).
    pub url: String,
    /// Human-readable uniqueness or similarity headline extracted from AmIUnique.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<String>,
    /// Whether AmIUnique classified the browser fingerprint as unique in its dataset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_unique: Option<bool>,
    /// HTTP `User-Agent` header echoed by AmIUnique's backend (`myFp` / HTTP table).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_user_agent: Option<String>,
    /// JavaScript `navigator.userAgent` observed on the AmIUnique page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub js_user_agent: Option<String>,
    /// HTTP `Accept-Language` header echoed by AmIUnique's backend.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_accept_language: Option<String>,
    /// JavaScript `navigator.languages` array observed on the AmIUnique page.
    #[serde(default)]
    pub js_languages: Vec<String>,
    /// HTTP `Sec-CH-UA` Client Hints header echoed by AmIUnique, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sec_ch_ua: Option<String>,
    /// HTTP `Sec-CH-UA-Platform` Client Hints header echoed by AmIUnique, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sec_ch_ua_platform: Option<String>,
    /// JavaScript `navigator.platform` observed on the AmIUnique page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub js_platform: Option<String>,
    /// JavaScript IANA timezone observed on the AmIUnique page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    /// Unmasked WebGL vendor observed on the AmIUnique page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webgl_vendor: Option<String>,
    /// Unmasked WebGL renderer observed on the AmIUnique page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webgl_renderer: Option<String>,
    /// Screen geometry summary (`WxH · avail WxH · 24-bit`) observed on AmIUnique.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_resolution: Option<String>,
    /// Rare/anomalous (<0.1% similarity or contradictory) attribute notes spotted on AmIUnique.
    #[serde(default)]
    pub anomalies: Vec<String>,
    /// Diagnostic reason when `checked` is true (or skipped because stopped) and `reachable` is false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Complete input to the pure [`evaluate_coherence`] scorer.
#[derive(Debug, Clone, Default)]
pub struct CoherenceInput {
    pub has_proxy: bool,
    pub proxy_required: bool,
    pub observed_egress_ip: Option<String>,
    pub transport_alignment: TransportAlignment,
    pub anonymizer_status: AnonymizerStatus,
    pub geo_locale_alignment: GeoLocaleAlignment,
    /// Optional live CDP validator report (when the profile is running).
    pub live_report: Option<Report>,
    /// Optional live `amiunique.org/fingerprint` snapshot (when probed in the profile's browser).
    pub amiunique: Option<AmiUniqueSnapshot>,
    /// Static configuration fatal/warning counts when running offline pre-launch.
    pub static_fatal_count: usize,
    pub static_warning_count: usize,
    pub storage: StorageForensics,
    pub workspace_collision: WorkspaceIpCollision,
    /// True when a DBSC hardware-bound session is launched on a different host.
    pub dbsc_cross_host_warning: bool,
    // --- Card-layer inputs (G8–G10 + CardTerm). Optional; defaults are neutral. ---
    /// Billing-address country/region vs. proxy egress geo, when a card is in play.
    /// `None` = not a card context (gates read neutral). Divergence fires G8.
    pub billing_geo_aligned: Option<bool>,
    /// Recent failed attempts on this card within the cooldown window (velocity).
    /// `None` = no card context. `Some(0)` = card context, no recent failures.
    pub recent_failed_attempts: Option<u32>,
    /// Whether the transaction was completed under a human-looking 3DS/step-up cadence.
    /// `None` = not a card context / no 3DS in play. `Some(false)` = machine-like cadence or 3DS failure.
    pub human_cadence_or_3ds: Option<bool>,
    /// Card-term multiplier already resolved upstream (e.g. `0.0` if a red-banded
    /// card must not be submitted at all). `None` = derive internally from the gates.
    pub card_term_override: Option<f64>,
    /// Estimated crowd-blending similarity percentile (`0.0..=100.0`) against mainstream configurations.
    pub crowd_similarity_pct: Option<f64>,
    /// Structured static/hygiene findings gathered before scoring.
    pub audit_findings: Vec<CoherenceAuditFinding>,
}

fn default_crowd_similarity_pct() -> f64 {
    85.0
}

/// Complete output of the 4-Pillar, 10-Gate Multiplicative Coherence Engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CoherenceReport {
    /// Final multiplicative coherence score in `0.0..=100.0` (rounded to 2 decimals).
    pub score: f64,
    pub band: CoherenceBand,
    pub pillars: PillarScores,
    /// Product of all ten gate multipliers (G1–G10).
    pub gate_product: f64,
    pub gates: Vec<CoherenceGate>,
    /// Card-term multiplier in `0.0..=1.0` applied to the final score (1.0 when
    /// no card context). When `0.0`, the card transaction must not be submitted.
    pub card_term: f64,
    /// Estimated crowd-blending similarity percentage (`0.0..=100.0`; <5% indicates rare outlier combo).
    #[serde(default = "default_crowd_similarity_pct")]
    pub crowd_similarity_pct: f64,
    pub storage: StorageForensics,
    pub workspace_collision: WorkspaceIpCollision,
    /// True when live CDP browser signals were included alongside offline checks.
    pub live_cdp_included: bool,
    /// Live `https://amiunique.org/fingerprint` verification telemetry, when collected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amiunique: Option<AmiUniqueSnapshot>,
    /// Explicit honest framing reminder for UIs and API consumers.
    pub disclaimer: String,
    /// Structured hygiene & browser configuration findings (ordered worst-first).
    #[serde(default)]
    pub audit_findings: Vec<CoherenceAuditFinding>,
    /// Count of findings that can be automatically repaired via Quick Fix.
    #[serde(default)]
    pub auto_fixable_count: usize,
    /// Concise, human-readable executive audit report summarizing score, issues, and fixes.
    #[serde(default)]
    pub short_report: String,
    /// cleanip.io reading of the exit IP. Absent on reports saved before this check existed.
    /// Unknown means the lookup was skipped; it does not change `score` or `band`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanip: Option<crate::cleanip::CleanIpAssessment>,
}

/// Identifies whether a cookie name belongs to a known WAF / bot-management clearance system.
///
/// Returns `Some(vendor)` for WAF clearance tokens that are safe to selectively purge without
/// wiping authenticated application login sessions.
pub fn waf_clearance_vendor(cookie_name: &str) -> Option<&'static str> {
    let lower = cookie_name.to_ascii_lowercase();
    match lower.as_str() {
        "cf_clearance" | "__cf_bm" | "_cfuvid" => Some("Cloudflare"),
        "_abck" | "bm_sz" | "ak_bmsc" | "bm_sv" | "sec_cpt" => Some("Akamai"),
        "datadome" | "datadome-_zldp" | "datadome-_zldt" => Some("DataDome"),
        "_px3" | "_pxvid" | "_pxhd" | "_pxde" => Some("HUMAN / PerimeterX"),
        "reese84" | "___utmvc" => Some("Imperva / Incapsula"),
        "aws-waf-token" => Some("AWS WAF"),
        _ if lower.starts_with("cf_chl_rc_") || lower.starts_with("__cfseq") => Some("Cloudflare"),
        _ if lower.starts_with("incap_ses_") || lower.starts_with("visid_incap_") => {
            Some("Imperva / Incapsula")
        }
        _ => None,
    }
}

/// Evaluates the 4-pillar, 7-gate multiplicative coherence score.
///
/// Pure and deterministic: performs no network or filesystem I/O.
pub fn evaluate_coherence(input: &CoherenceInput) -> CoherenceReport {
    // --- Pillar L1: IP & Network Hygiene (0..100) ---
    let mut l1 = 92.0_f64;
    if !input.has_proxy {
        l1 -= 12.0;
    } else if !input.proxy_required {
        l1 -= 4.0;
    }
    if input.has_proxy && input.observed_egress_ip.is_none() {
        l1 -= 6.0;
    }
    match input.anonymizer_status {
        AnonymizerStatus::CleanOrUnprobed => {}
        AnonymizerStatus::LowConfidenceCgnat => l1 -= 6.0,
        AnonymizerStatus::HighRiskProxyOrDatacenter => l1 -= 35.0,
    }
    if input.workspace_collision.has_collision() {
        l1 -= 10.0;
    }
    l1 = l1.clamp(0.0, 100.0);

    // --- Pillar L2: Transport & Wire Physics (0..100) ---
    let l2 = match input.transport_alignment {
        TransportAlignment::AlignedOrUnprobed => 88.0,
        TransportAlignment::TcpOsMismatch => 52.0,
        TransportAlignment::TlsOrPqSpoofFail => 25.0,
    };

    // --- Pillar L3: Browser & Hardware Integrity (0..100) ---
    let amiunique_findings = input
        .amiunique
        .as_ref()
        .map(evaluate_amiunique_findings)
        .unwrap_or_default();
    let amiu_fatal = amiunique_findings
        .iter()
        .filter(|f| f.severity == "fatal")
        .count();
    let amiu_warn = amiunique_findings
        .iter()
        .filter(|f| f.severity == "warning")
        .count();
    let (fatal_count, warning_count, info_count) = match &input.live_report {
        Some(rep) => (
            rep.count_at(Severity::Fatal) + input.static_fatal_count + amiu_fatal,
            rep.count_at(Severity::Warning) + input.static_warning_count + amiu_warn,
            rep.count_at(Severity::Info),
        ),
        None => (
            input.static_fatal_count + amiu_fatal,
            input.static_warning_count + amiu_warn,
            0,
        ),
    };
    let l3 = (96.0
        - (fatal_count as f64) * 35.0
        - (warning_count as f64) * 12.0
        - (info_count as f64) * 3.0)
        .clamp(0.0, 100.0);

    // --- Pillar L4: Storage & Cookie Maturity (0..100) ---
    let mut l4: f64 = if input.storage.is_day_zero_cold {
        78.0
    } else {
        86.0
    };
    if input.storage.cookie_age_span_hours >= 24.0 && input.storage.updated_cookie_count > 0 {
        l4 += 10.0;
    }
    if input.storage.local_storage_present || input.storage.indexed_db_present {
        l4 += 4.0;
    }
    if input.storage.cookie_robot_burst_detected {
        l4 -= 24.0;
    }
    if input.storage.storage_decoupled {
        l4 -= 20.0;
    }
    if input.storage.v20_abe_cookie_count > 0 {
        l4 -= 15.0;
    }
    if input.storage.stale_waf_token_count() > 0 {
        l4 -= 28.0;
    }
    l4 = l4.clamp(0.0, 100.0);

    let additive_baseline = round2(0.30 * l1 + 0.20 * l2 + 0.25 * l3 + 0.25 * l4);

    // --- 7 Deterministic Coherence Gates (G1..G7) ---
    let g1 = match input.transport_alignment {
        TransportAlignment::AlignedOrUnprobed => CoherenceGate {
            id: "G1".into(),
            name: "Transport ↔ OS/TLS".into(),
            multiplier: 1.00,
            status: GateStatus::Pass,
            remediation_code: "ok".into(),
            summary: "No transport-vs-OS contradictions detected.".into(),
            remedy: None,
        },
        TransportAlignment::TcpOsMismatch => CoherenceGate {
            id: "G1".into(),
            name: "Transport ↔ OS/TLS".into(),
            multiplier: 0.55,
            status: GateStatus::Veto,
            remediation_code: "tcp_os_mismatch".into(),
            summary: "Proxy TCP/SYN stack disagrees with the claimed browser OS.".into(),
            remedy: Some(
                "Align the profile OS blueprint with the proxy stack or use an OS-aligned ISP proxy."
                    .into(),
            ),
        },
        TransportAlignment::TlsOrPqSpoofFail => CoherenceGate {
            id: "G1".into(),
            name: "Transport ↔ OS/TLS".into(),
            multiplier: 0.15,
            status: GateStatus::Veto,
            remediation_code: "tls_pq_mismatch".into(),
            summary: "TLS JA4 or post-quantum X25519MLKEM768 handshake contradicts claimed browser."
                .into(),
            remedy: Some("Verify browser kernel build and proxy TLS/QUIC passthrough.".into()),
        },
    };

    let g2 = match input.anonymizer_status {
        AnonymizerStatus::CleanOrUnprobed => CoherenceGate {
            id: "G2".into(),
            name: "Anonymizer & CGNAT".into(),
            multiplier: 1.00,
            status: GateStatus::Pass,
            remediation_code: "ok".into(),
            summary: "No high-confidence datacenter, Tor, or burned proxy flags.".into(),
            remedy: None,
        },
        AnonymizerStatus::LowConfidenceCgnat => CoherenceGate {
            id: "G2".into(),
            name: "Anonymizer & CGNAT".into(),
            multiplier: 0.95,
            status: GateStatus::Pass,
            remediation_code: "cgnat_attenuated".into(),
            summary: "Shared carrier CGNAT exit detected (attenuated to avoid false veto).".into(),
            remedy: None,
        },
        AnonymizerStatus::HighRiskProxyOrDatacenter => CoherenceGate {
            id: "G2".into(),
            name: "Anonymizer & CGNAT".into(),
            multiplier: 0.35,
            status: GateStatus::Veto,
            remediation_code: "high_risk_exit_ip".into(),
            summary: "Exit IP flagged as datacenter, Tor, or high-confidence abused proxy.".into(),
            remedy: Some("Rotate to a clean residential or ISP proxy exit before launch.".into()),
        },
    };

    let g3 = match input.geo_locale_alignment {
        GeoLocaleAlignment::Aligned => CoherenceGate {
            id: "G3".into(),
            name: "Geo / Locale / WebRTC".into(),
            multiplier: 1.00,
            status: GateStatus::Pass,
            remediation_code: "ok".into(),
            summary: "Timezone, Accept-Language, and proxy geo settings are aligned.".into(),
            remedy: None,
        },
        GeoLocaleAlignment::MinorDrift => CoherenceGate {
            id: "G3".into(),
            name: "Geo / Locale / WebRTC".into(),
            multiplier: 0.85,
            status: GateStatus::Caution,
            remediation_code: "locale_minor_drift".into(),
            summary: "Proxy country or IANA timezone is unset or only partially matched.".into(),
            remedy: Some(
                "Attach a Geo Identity or enable 'Match language & timezone to proxy country'."
                    .into(),
            ),
        },
        GeoLocaleAlignment::MismatchOrLeak => CoherenceGate {
            id: "G3".into(),
            name: "Geo / Locale / WebRTC".into(),
            multiplier: 0.60,
            status: GateStatus::Veto,
            remediation_code: "geo_timezone_mismatch".into(),
            summary: "Profile timezone or locale contradicts the attached proxy country/identity."
                .into(),
            remedy: Some(
                "Align named IANA timezone and Accept-Language with the observed proxy exit country."
                    .into(),
            ),
        },
    };

    let g4 = if fatal_count > 0 {
        CoherenceGate {
            id: "G4".into(),
            name: "Tamper & Hardware Parity".into(),
            multiplier: 0.20,
            status: GateStatus::Veto,
            remediation_code: "fatal_browser_contradiction".into(),
            summary: format!(
                "{fatal_count} fatal browser/hardware contradiction(s) detected (UA/platform/GPU/automation)."
            ),
            remedy: Some(
                "Resolve all fatal findings on the Browser and Fingerprint tabs before launch."
                    .into(),
            ),
        }
    } else if warning_count > 0 {
        CoherenceGate {
            id: "G4".into(),
            name: "Tamper & Hardware Parity".into(),
            multiplier: 0.70,
            status: GateStatus::Caution,
            remediation_code: "browser_warning_drift".into(),
            summary: format!(
                "{warning_count} browser/hardware warning(s) reported by consistency checks."
            ),
            remedy: Some(
                "Review the warnings below and apply a coherent Hardware & WebGL Blueprint.".into(),
            ),
        }
    } else {
        CoherenceGate {
            id: "G4".into(),
            name: "Tamper & Hardware Parity".into(),
            multiplier: 1.00,
            status: GateStatus::Pass,
            remediation_code: "ok".into(),
            summary: "Browser UA, Client Hints, platform, and WebGL renderer agree.".into(),
            remedy: None,
        }
    };

    let stale_waf = input.storage.stale_waf_token_count();
    let g5 = if stale_waf > 0 {
        CoherenceGate {
            id: "G5".into(),
            name: "Storage & WAF Token Parity".into(),
            multiplier: 0.30,
            status: GateStatus::Veto,
            remediation_code: "stale_waf_tokens".into(),
            summary: format!(
                "{stale_waf} WAF clearance token(s) appear bound to a prior IP route and risk replay detection."
            ),
            remedy: Some(
                "Run 'Purge Stale WAF Tokens' to clear cf_clearance/_abck/datadome/_px3 without touching login cookies."
                    .into(),
            ),
        }
    } else if input.storage.cookie_robot_burst_detected || input.storage.storage_decoupled {
        let reason = if input.storage.cookie_robot_burst_detected {
            "Cookie creation timestamps cluster in a <30 min burst (Cookie Robot pattern)."
        } else {
            "Large cookie jar present with empty Local Storage and IndexedDB (import decoupling)."
        };
        CoherenceGate {
            id: "G5".into(),
            name: "Storage & WAF Token Parity".into(),
            multiplier: 0.70,
            status: GateStatus::Caution,
            remediation_code: "synthetic_storage_pattern".into(),
            summary: reason.into(),
            remedy: Some(
                "Warm the profile organically over multiple sessions so DOM storage and update timestamps mature naturally."
                    .into(),
            ),
        }
    } else if input.storage.v20_abe_cookie_count > 0 {
        CoherenceGate {
            id: "G5".into(),
            name: "Storage & WAF Token Parity".into(),
            multiplier: 0.75,
            status: GateStatus::Caution,
            remediation_code: "windows_abe_v20_cookies".into(),
            summary: format!(
                "{} Windows App-Bound Encryption (v20) cookie(s) detected; cross-host decryption may fail.",
                input.storage.v20_abe_cookie_count
            ),
            remedy: Some(
                "Re-export cookies via CDP JSON/Netscape format rather than copying raw Windows v20 SQLite files."
                    .into(),
            ),
        }
    } else if input.storage.is_day_zero_cold {
        CoherenceGate {
            id: "G5".into(),
            name: "Storage & WAF Token Parity".into(),
            multiplier: 0.90,
            status: GateStatus::Pass,
            remediation_code: "day_zero_cold".into(),
            summary: "Day-0 cold profile (no cookies or DOM storage yet).".into(),
            remedy: None,
        }
    } else {
        CoherenceGate {
            id: "G5".into(),
            name: "Storage & WAF Token Parity".into(),
            multiplier: 1.00,
            status: GateStatus::Pass,
            remediation_code: "ok".into(),
            summary: format!(
                "Storage healthy ({} cookies across {} hosts, {:.1}h age span).",
                input.storage.total_cookies,
                input.storage.distinct_hosts,
                input.storage.cookie_age_span_hours
            ),
            remedy: None,
        }
    };

    let g6 = if input.workspace_collision.has_collision() {
        let ep = input
            .workspace_collision
            .shared_endpoint
            .as_deref()
            .unwrap_or("shared exit");
        let others = input.workspace_collision.colliding_profiles.join(", ");
        CoherenceGate {
            id: "G6".into(),
            name: "Workspace IP Collision".into(),
            multiplier: 0.40,
            status: GateStatus::Veto,
            remediation_code: "workspace_ip_collision".into(),
            summary: format!(
                "Dedicated exit ({ep}) is shared with {} other profile(s): {others}.",
                input.workspace_collision.colliding_profiles.len()
            ),
            remedy: Some(
                "Assign a dedicated 1:1 proxy/exit IP to this profile so isolated accounts are not linked."
                    .into(),
            ),
        }
    } else {
        CoherenceGate {
            id: "G6".into(),
            name: "Workspace IP Collision".into(),
            multiplier: 1.00,
            status: GateStatus::Pass,
            remediation_code: "ok".into(),
            summary: "No dedicated exit IP collisions across workspace profiles.".into(),
            remedy: None,
        }
    };

    let g7 = if input.dbsc_cross_host_warning {
        CoherenceGate {
            id: "G7".into(),
            name: "DBSC Hardware Portability".into(),
            multiplier: 0.85,
            status: GateStatus::Caution,
            remediation_code: "dbsc_non_portable".into(),
            summary: "DBSC hardware-bound session detected; TPM/Secure Enclave keys do not roam across machines."
                .into(),
            remedy: Some(
                "Expect re-authentication on DBSC-enforced sites (~10 min refresh) if launching on a different host."
                    .into(),
            ),
        }
    } else {
        CoherenceGate {
            id: "G7".into(),
            name: "DBSC Hardware Portability".into(),
            multiplier: 1.00,
            status: GateStatus::Pass,
            remediation_code: "ok".into(),
            summary: "No cross-host DBSC hardware-key portability conflicts detected.".into(),
            remedy: None,
        }
    };

    // --- Card-layer gates G8..G10. Neutral (Pass, 1.00) when no card context. ---
    let g8 = match input.billing_geo_aligned {
        Some(false) => CoherenceGate {
            id: "G8".into(),
            name: "Billing–Egress Geo Alignment".into(),
            multiplier: 0.45,
            status: GateStatus::Veto,
            remediation_code: "billing_geo_mismatch".into(),
            summary: "Billing address geo does not match the current egress IP region.".into(),
            remedy: Some(
                "Route this profile through a proxy in the cardholder's billing region.".into(),
            ),
        },
        Some(true) => CoherenceGate {
            id: "G8".into(),
            name: "Billing–Egress Geo Alignment".into(),
            multiplier: 1.00,
            status: GateStatus::Pass,
            remediation_code: "ok".into(),
            summary: "Billing address region aligns with the proxy egress geo.".into(),
            remedy: None,
        },
        None => CoherenceGate {
            id: "G8".into(),
            name: "Billing–Egress Geo Alignment".into(),
            multiplier: 1.00,
            status: GateStatus::Pass,
            remediation_code: "ok".into(),
            summary: "No card context; billing geo not evaluated.".into(),
            remedy: None,
        },
    };

    let g9 = match input.recent_failed_attempts {
        Some(n) if n >= 3 => CoherenceGate {
            id: "G9".into(),
            name: "Attempt Velocity / Cooldown".into(),
            multiplier: 0.35,
            status: GateStatus::Veto,
            remediation_code: "attempt_velocity_exceeded".into(),
            summary: format!("{n} consecutive unrecovered failed attempts; exceeds safe velocity threshold."),
            remedy: Some(
                "Resolve the underlying launch/route failure, then run Auto-Fix Coherence (or launch cleanly) to clear the velocity cooldown.".into(),
            ),
        },
        Some(n) if n >= 1 => CoherenceGate {
            id: "G9".into(),
            name: "Attempt Velocity / Cooldown".into(),
            multiplier: 0.70,
            status: GateStatus::Caution,
            remediation_code: "elevated_attempt_velocity".into(),
            summary: format!("{n} unrecovered failed attempt(s); velocity cooldown dampening active."),
            remedy: Some(
                "Launch cleanly or click Auto-Fix Coherence to clear the transient velocity cooldown flag.".into(),
            ),
        },
        Some(_) => CoherenceGate {
            id: "G9".into(),
            name: "Attempt Velocity / Cooldown".into(),
            multiplier: 1.00,
            status: GateStatus::Pass,
            remediation_code: "ok".into(),
            summary: "No unrecovered failed attempts inside the cooldown window.".into(),
            remedy: None,
        },
        None => CoherenceGate {
            id: "G9".into(),
            name: "Attempt Velocity / Cooldown".into(),
            multiplier: 1.00,
            status: GateStatus::Pass,
            remediation_code: "ok".into(),
            summary: "No active velocity cooldown or unrecovered failed attempts.".into(),
            remedy: None,
        },
    };

    let g10 = match input.human_cadence_or_3ds {
        Some(false) => CoherenceGate {
            id: "G10".into(),
            name: "3DS / Human Cadence".into(),
            multiplier: 0.55,
            status: GateStatus::Caution,
            remediation_code: "machine_like_cadence_or_3ds_fail".into(),
            summary: "Machine-like cadence or a failed/challenged 3D Secure step-up.".into(),
            remedy: Some(
                "Slow the submission rhythm and complete the 3DS challenge before submitting."
                    .into(),
            ),
        },
        Some(true) => CoherenceGate {
            id: "G10".into(),
            name: "3DS / Human Cadence".into(),
            multiplier: 1.00,
            status: GateStatus::Pass,
            remediation_code: "ok".into(),
            summary: "Step-up passed under a human-looking cadence.".into(),
            remedy: None,
        },
        None => CoherenceGate {
            id: "G10".into(),
            name: "3DS / Human Cadence".into(),
            multiplier: 1.00,
            status: GateStatus::Pass,
            remediation_code: "ok".into(),
            summary: "No card context; 3DS/cadence not evaluated.".into(),
            remedy: None,
        },
    };

    let gates = vec![g1, g2, g3, g4, g5, g6, g7, g8, g9, g10];
    let gate_product = round4(gates.iter().map(|g| g.multiplier).product::<f64>());
    // CardTerm: separate 0..1 multiplier (1.0 outside a card context). The gate
    // product already includes G8-G10; CardTerm is an *upstream* operator/terminal
    // signal (e.g. 0.0 to hard-block a red card) that stands apart from the gates.
    let card_term = input.card_term_override.unwrap_or(1.00).clamp(0.0, 1.0);
    let score = round2((additive_baseline * gate_product * card_term).clamp(0.0, 100.0));
    let band = CoherenceBand::from_score(score);

    // Combine caller-provided static findings with storage/workspace/live findings.
    let mut audit_findings = input.audit_findings.clone();
    let mut seen_ids: HashSet<String> = audit_findings.iter().map(|f| f.id.clone()).collect();

    if stale_waf > 0 && seen_ids.insert("stale_waf_tokens".into()) {
        audit_findings.push(CoherenceAuditFinding {
            id: "stale_waf_tokens".into(),
            category: "storage".into(),
            severity: "fatal".into(),
            title: "Stale cross-IP WAF clearance tokens".into(),
            detail: format!(
                "{stale_waf} WAF clearance cookie(s) appear bound to a prior egress IP and risk replay blocks."
            ),
            auto_fixable: true,
            fix_action: Some(
                "Selectively purge stale WAF clearance tokens while preserving site login cookies."
                    .into(),
            ),
        });
    }
    if input.workspace_collision.has_collision() && seen_ids.insert("workspace_ip_collision".into())
    {
        let ep = input
            .workspace_collision
            .shared_endpoint
            .as_deref()
            .unwrap_or("shared exit");
        let others = input.workspace_collision.colliding_profiles.join(", ");
        audit_findings.push(CoherenceAuditFinding {
            id: "workspace_ip_collision".into(),
            category: "network".into(),
            severity: "fatal".into(),
            title: "Workspace exit IP collision".into(),
            detail: format!("Exit ({ep}) is shared with: {others}."),
            auto_fixable: false,
            fix_action: None,
        });
    }
    if let Some(rep) = &input.live_report {
        for f in &rep.findings {
            let fid = format!("live_{}", f.check);
            if matches!(f.severity, Severity::Fatal | Severity::Warning)
                && seen_ids.insert(fid.clone())
            {
                audit_findings.push(CoherenceAuditFinding {
                    id: fid,
                    category: "browser".into(),
                    severity: match f.severity {
                        Severity::Fatal => "fatal".into(),
                        Severity::Warning => "warning".into(),
                        Severity::Info => "info".into(),
                    },
                    title: format!("Live CDP: {}", f.check.replace(['_', '.'], " ")),
                    detail: f.summary.clone(),
                    auto_fixable: matches!(
                        f.check.as_str(),
                        "webdriver"
                            | "automation.webdriver"
                            | "headless_ua"
                            | "os.headless_user_agent"
                            | "os.headless_ua_brands"
                            | "webgl_software"
                            | "gpu.software_renderer"
                            | "webgl_os_mismatch"
                            | "gpu.os_renderer_mismatch"
                            | "platform_ua_mismatch"
                            | "os.platform_ua_mismatch"
                            | "os.client_hints_ua_mismatch"
                            | "os.unexpected_platform"
                            | "os.ua_brand_version_mismatch"
                            | "os.app_version_mismatch"
                            | "os.touch_points_mismatch"
                            | "os.hardware_concurrency_zero"
                            | "os.hardware_concurrency_absurd"
                            | "os.device_memory"
                            | "os.no_screen"
                            | "os.zero_screen"
                            | "os.avail_wider_than_screen"
                            | "os.no_languages"
                            | "os.empty_languages"
                            | "realm.iframe_platform_mismatch"
                            | "realm.iframe_hardware_mismatch"
                            | "realm.css_screen_mismatch"
                            | "automation.tostring_tamper"
                            | "browser.kernel_lag"
                            | "browser.missing_google_chrome_brand"
                            | "entropy.font_os_mismatch"
                            | "entropy.webgpu_leak"
                            | "entropy.connection_contradiction"
                            | "gpu.param_model_mismatch"
                            | "os.dpr_mismatch"
                            | "locale.quality_weight_leak"
                    ),
                    fix_action: f.remedy.clone(),
                });
            }
        }
    }
    for af in amiunique_findings {
        if seen_ids.insert(af.id.clone()) {
            audit_findings.push(af);
        }
    }

    audit_findings.sort_by_key(|f| match f.severity.as_str() {
        "fatal" => 0u8,
        "warning" => 1u8,
        _ => 2u8,
    });

    let amiunique_live = input.amiunique.as_ref().is_some_and(|a| a.reachable);
    let auto_fixable_count = audit_findings.iter().filter(|f| f.auto_fixable).count();
    let short_report = build_short_report(
        score,
        band,
        &gates,
        &audit_findings,
        auto_fixable_count,
        input.live_report.is_some(),
        amiunique_live,
    );

    let mut storage = input.storage.clone();
    storage.lifecycle_stage = storage.classify_lifecycle();

    CoherenceReport {
        score,
        band,
        pillars: PillarScores {
            ip_network: round2(l1),
            transport_wire: round2(l2),
            browser_hardware: round2(l3),
            storage_maturity: round2(l4),
            additive_baseline,
        },
        gate_product,
        gates,
        card_term,
        crowd_similarity_pct: round2(
            input
                .crowd_similarity_pct
                .unwrap_or_else(default_crowd_similarity_pct)
                .clamp(0.0, 100.0),
        ),
        storage,
        workspace_collision: input.workspace_collision.clone(),
        live_cdp_included: input.live_report.is_some(),
        amiunique: input.amiunique.clone(),
        disclaimer:
            "Diagnostic coherence and hygiene score only—not a guarantee of anonymity or evasion."
                .into(),
        audit_findings,
        auto_fixable_count,
        short_report,
        cleanip: None,
    }
}

/// Evaluates cross-layer HTTP-vs-JS and similarity rules against a live
/// `amiunique.org/fingerprint` snapshot.
pub fn evaluate_amiunique_findings(snap: &AmiUniqueSnapshot) -> Vec<CoherenceAuditFinding> {
    if !snap.reachable {
        return Vec::new();
    }
    let mut out = Vec::new();

    // 1. HTTP User-Agent vs JS navigator.userAgent parity
    if let (Some(http_ua), Some(js_ua)) = (
        snap.http_user_agent
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        snap.js_user_agent
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
    ) {
        if http_ua != js_ua {
            out.push(CoherenceAuditFinding {
                id: "amiunique_ua_header_js_mismatch".into(),
                category: "amiunique".into(),
                severity: "fatal".into(),
                title: "AmIUnique: HTTP User-Agent != JS navigator.userAgent".into(),
                detail: format!(
                    "amiunique.org received HTTP User-Agent '{http_ua}' while JS reported '{js_ua}'."
                ),
                auto_fixable: true,
                fix_action: Some(
                    "Re-align User-Agent across Network + Emulation overrides and refresh live browser tabs."
                        .into(),
                ),
            });
        }
    }

    // 2. Sec-CH-UA-Platform vs JS navigator.platform / UA OS parity
    let ua_ref = snap
        .js_user_agent
        .as_deref()
        .or(snap.http_user_agent.as_deref());
    let ua_os = ua_ref.and_then(amiunique_ua_os);
    if let (Some(ch_plat), Some(expected_os)) = (
        snap.sec_ch_ua_platform
            .as_deref()
            .map(|s| s.trim().trim_matches('"'))
            .filter(|s| !s.is_empty()),
        ua_os,
    ) {
        if let Some(ch_os) = amiunique_platform_os(ch_plat) {
            if ch_os != expected_os {
                out.push(CoherenceAuditFinding {
                    id: "amiunique_client_hints_mismatch".into(),
                    category: "amiunique".into(),
                    severity: "fatal".into(),
                    title: "AmIUnique: Sec-CH-UA-Platform contradicts User-Agent OS".into(),
                    detail: format!(
                        "amiunique.org observed Sec-CH-UA-Platform='{ch_plat}' ({ch_os}) while User-Agent claims '{expected_os}'."
                    ),
                    auto_fixable: true,
                    fix_action: Some(
                        "Apply a coherent OS User-Agent blueprint with matching Client Hints metadata."
                            .into(),
                    ),
                });
            }
        }
    }
    if let (Some(js_plat), Some(expected_os)) = (
        snap.js_platform
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        ua_os,
    ) {
        if let Some(p_os) = amiunique_platform_os(js_plat) {
            if p_os != expected_os {
                out.push(CoherenceAuditFinding {
                    id: "amiunique_js_platform_mismatch".into(),
                    category: "amiunique".into(),
                    severity: "fatal".into(),
                    title: "AmIUnique: navigator.platform contradicts User-Agent OS".into(),
                    detail: format!(
                        "amiunique.org observed navigator.platform='{js_plat}' ({p_os}) while User-Agent claims '{expected_os}'."
                    ),
                    auto_fixable: true,
                    fix_action: Some(
                        "Align User-Agent and navigator.platform to a coherent OS blueprint.".into(),
                    ),
                });
            }
        }
    }

    // 3. HTTP Accept-Language base-tag parity & navigator.languages `;q=` leak check
    if let Some(accept) = snap
        .http_accept_language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if accept_language_missing_base_tag(accept) {
            out.push(CoherenceAuditFinding {
                id: "amiunique_accept_language_anomaly".into(),
                category: "amiunique".into(),
                severity: "warning".into(),
                title: "AmIUnique: Accept-Language missing base language tag (0.00% similarity risk)"
                    .into(),
                detail: format!(
                    "amiunique.org observed Content-Language '{accept}' with a regional BCP-47 tag missing its base language (e.g. 'en' after 'en-US')."
                ),
                auto_fixable: true,
                fix_action: Some(
                    "Normalize Accept-Language to include base language tags with standard Chromium quality weights."
                        .into(),
                ),
            });
        }
    }
    if snap.js_languages.iter().any(|l| l.contains(";q=")) {
        out.push(CoherenceAuditFinding {
            id: "amiunique_js_languages_quality_leak".into(),
            category: "amiunique".into(),
            severity: "fatal".into(),
            title: "AmIUnique: HTTP quality weights (;q=) leaked into navigator.languages".into(),
            detail: format!(
                "amiunique.org observed navigator.languages={:?}, exposing raw HTTP quality weights.",
                snap.js_languages
            ),
            auto_fixable: true,
            fix_action: Some(
                "Normalize Accept-Language and refresh browser overrides so navigator.languages exposes clean BCP-47 tags."
                    .into(),
            ),
        });
    }

    // 4. WebGL renderer software or OS contradiction observed on AmIUnique
    if let Some(renderer) = snap
        .webgl_renderer
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let r_lower = renderer.to_ascii_lowercase();
        if r_lower.contains("swiftshader")
            || r_lower.contains("llvmpipe")
            || r_lower.contains("basic render")
        {
            out.push(CoherenceAuditFinding {
                id: "amiunique_software_webgl".into(),
                category: "amiunique".into(),
                severity: "fatal".into(),
                title: "AmIUnique: Software WebGL renderer exposed".into(),
                detail: format!("amiunique.org observed software WebGL renderer '{renderer}'."),
                auto_fixable: true,
                fix_action: Some(
                    "Apply a hardware ANGLE WebGL vendor/renderer matching the profile OS.".into(),
                ),
            });
        } else if let Some(expected_os) = ua_os {
            let looks_apple = r_lower.contains("apple") || r_lower.contains("metal");
            let looks_d3d = r_lower.contains("direct3d") || r_lower.contains("d3d11");
            let mismatch = match expected_os {
                "windows" => looks_apple,
                "macos" | "ios" => looks_d3d,
                "linux" | "android" => looks_apple || looks_d3d,
                _ => false,
            };
            if mismatch {
                out.push(CoherenceAuditFinding {
                    id: "amiunique_webgl_os_mismatch".into(),
                    category: "amiunique".into(),
                    severity: "fatal".into(),
                    title: "AmIUnique: WebGL GPU contradicts claimed User-Agent OS".into(),
                    detail: format!(
                        "amiunique.org observed WebGL renderer '{renderer}' on claimed OS '{expected_os}'."
                    ),
                    auto_fixable: true,
                    fix_action: Some(
                        "Align WebGL vendor and renderer to a coherent GPU for the claimed OS."
                            .into(),
                    ),
                });
            }
        }
    }

    // 5. Explicit anomalies surfaced from AmIUnique's similarity table
    for (idx, note) in snap.anomalies.iter().take(4).enumerate() {
        out.push(CoherenceAuditFinding {
            id: format!("amiunique_anomaly_{idx}"),
            category: "amiunique".into(),
            severity: "warning".into(),
            title: "AmIUnique similarity anomaly".into(),
            detail: note.clone(),
            auto_fixable: true,
            fix_action: Some(
                "Run Coherence Autofix to normalize browser headers, locale, hardware, and entropy seed."
                    .into(),
            ),
        });
    }

    out
}

/// Returns true when an `Accept-Language` header contains a regional tag such as
/// `en-US` or `de-DE` without also listing its base language (`en`, `de`), which
/// real Chrome always includes and AmIUnique flags as `<0.01%` similarity.
pub fn accept_language_missing_base_tag(header: &str) -> bool {
    let tags: Vec<String> = header
        .split(',')
        .filter_map(|part| {
            let tag = part.split(';').next()?.trim();
            (!tag.is_empty()).then(|| tag.to_ascii_lowercase())
        })
        .collect();
    for tag in &tags {
        if let Some((base, region)) = tag.split_once('-') {
            if !base.is_empty() && !region.is_empty() && !tags.iter().any(|other| other == base) {
                return true;
            }
        }
    }
    false
}

fn amiunique_ua_os(ua: &str) -> Option<&'static str> {
    let lower = ua.to_ascii_lowercase();
    if lower.contains("iphone") || lower.contains("ipad") || lower.contains("ipod") {
        Some("ios")
    } else if lower.contains("android") {
        Some("android")
    } else if lower.contains("windows") {
        Some("windows")
    } else if lower.contains("macintosh") || lower.contains("mac os x") {
        Some("macos")
    } else if lower.contains("linux") || lower.contains("x11") {
        Some("linux")
    } else {
        None
    }
}

fn amiunique_platform_os(plat: &str) -> Option<&'static str> {
    let lower = plat.to_ascii_lowercase();
    if lower.contains("iphone") || lower.contains("ipad") || lower.contains("ios") {
        Some("ios")
    } else if lower.contains("android") || lower.contains("armv8") {
        Some("android")
    } else if lower.contains("win") {
        Some("windows")
    } else if lower.contains("mac") {
        Some("macos")
    } else if lower.contains("linux") {
        Some("linux")
    } else {
        None
    }
}

fn build_short_report(
    score: f64,
    band: CoherenceBand,
    gates: &[CoherenceGate],
    findings: &[CoherenceAuditFinding],
    auto_fixable_count: usize,
    live_cdp: bool,
    amiunique_live: bool,
) -> String {
    let band_label = match band {
        CoherenceBand::Ready => "READY",
        CoherenceBand::Caution => "CAUTION",
        CoherenceBand::Veto => "VETO",
    };
    let mode = match (live_cdp, amiunique_live) {
        (true, true) => "Live CDP + AmIUnique.org",
        (false, true) => "AmIUnique.org + Offline",
        (true, false) => "Live CDP + Offline",
        (false, false) => "Offline Pre-Launch",
    };
    let veto_gates = gates
        .iter()
        .filter(|g| g.status == GateStatus::Veto)
        .count();
    let caution_gates = gates
        .iter()
        .filter(|g| g.status == GateStatus::Caution)
        .count();
    let fatal_count = findings.iter().filter(|f| f.severity == "fatal").count();
    let warn_count = findings.iter().filter(|f| f.severity == "warning").count();

    if findings.is_empty() && veto_gates == 0 && caution_gates == 0 {
        return format!(
            "{score:.1}/100 ({band_label} · {mode}) — All 10 coherence gates passed with no configuration or hygiene contradictions detected."
        );
    }

    let mut summary = format!(
        "{score:.1}/100 ({band_label} · {mode}) — {fatal_count} fatal, {warn_count} warning(s) across {veto_gates} veto / {caution_gates} caution gate(s)."
    );
    let top_titles: Vec<&str> = findings.iter().take(3).map(|f| f.title.as_str()).collect();
    if !top_titles.is_empty() {
        summary.push_str(&format!(" Top issues: {}.", top_titles.join("; ")));
    }
    if auto_fixable_count > 0 {
        summary.push_str(&format!(
            " {auto_fixable_count} issue(s) can be repaired automatically with Quick Fix."
        ));
    }
    summary
}

/// Locates Chromium's `Cookies` SQLite database inside a profile's `user_data_dir`.
///
/// Modern Chromium (especially on Windows) stores cookies at `Default/Network/Cookies`,
/// while macOS/Linux builds commonly use `Default/Cookies`.
pub fn find_cookies_db(user_data_dir: &Path) -> Option<PathBuf> {
    let candidates = [
        user_data_dir
            .join("Default")
            .join("Network")
            .join("Cookies"),
        user_data_dir.join("Default").join("Cookies"),
    ];
    candidates.into_iter().find(|p| p.is_file())
}

/// Performs read-only offline forensics on a profile's Chromium `user_data_dir`.
///
/// Never modifies or locks the browser's live SQLite databases. If the live file is busy,
/// opens in read-only mode (with SQLite `immutable=1` fallback on a read-only open).
pub fn inspect_storage(
    user_data_dir: &Path,
    current_egress_ip: Option<&str>,
    last_egress_ip: Option<&str>,
) -> StorageForensics {
    let mut out = StorageForensics::default();

    let ls_dir = user_data_dir
        .join("Default")
        .join("Local Storage")
        .join("leveldb");
    out.local_storage_present = dir_has_data_files(&ls_dir, &["ldb", "log"]);

    let idb_dir = user_data_dir.join("Default").join("IndexedDB");
    out.indexed_db_present = dir_has_entries(&idb_dir);

    let Some(db_path) = find_cookies_db(user_data_dir) else {
        out.is_day_zero_cold = !out.local_storage_present && !out.indexed_db_present;
        out.lifecycle_stage = out.classify_lifecycle();
        return out;
    };

    let conn = match Connection::open_with_flags(
        &db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) {
        Ok(c) => c,
        Err(_) => {
            out.is_day_zero_cold = !out.local_storage_present && !out.indexed_db_present;
            out.lifecycle_stage = out.classify_lifecycle();
            return out;
        }
    };
    let _ = conn.busy_timeout(std::time::Duration::from_millis(250));
    out.cookies_db_found = true;

    let columns = table_columns(&conn, "cookies");
    if !columns.contains("name") || !columns.contains("host_key") {
        out.is_day_zero_cold = !out.local_storage_present && !out.indexed_db_present;
        out.lifecycle_stage = out.classify_lifecycle();
        return out;
    }

    let has_creation = columns.contains("creation_utc");
    let has_last_update = columns.contains("last_update_utc");
    let has_top_frame = columns.contains("top_frame_site_key");
    let has_encrypted = columns.contains("encrypted_value");

    let sql = format!(
        "SELECT name, host_key, {}, {}, {}, {} FROM cookies",
        if has_creation { "creation_utc" } else { "0" },
        if has_last_update {
            "last_update_utc"
        } else {
            "0"
        },
        if has_top_frame {
            "top_frame_site_key"
        } else {
            "''"
        },
        if has_encrypted {
            "encrypted_value"
        } else {
            "X''"
        },
    );

    let ip_changed = match (current_egress_ip, last_egress_ip) {
        (Some(cur), Some(prev)) => !cur.trim().is_empty() && !prev.trim().is_empty() && cur != prev,
        _ => false,
    };

    let mut hosts = HashSet::<String>::new();
    let mut min_creation: Option<i64> = None;
    let mut max_creation: Option<i64> = None;

    if let Ok(mut stmt) = conn.prepare(&sql) {
        if let Ok(rows) = stmt.query_map([], |row| {
            let name: String = row.get(0)?;
            let host_key: String = row.get(1)?;
            let creation_utc: i64 = row.get(2).unwrap_or(0);
            let last_update_utc: i64 = row.get(3).unwrap_or(0);
            let top_frame: String = row.get(4).unwrap_or_default();
            let encrypted: Vec<u8> = row.get(5).unwrap_or_default();
            Ok((
                name,
                host_key,
                creation_utc,
                last_update_utc,
                top_frame,
                encrypted,
            ))
        }) {
            for row in rows.flatten() {
                let (name, host_key, creation_utc, last_update_utc, top_frame, encrypted) = row;
                out.total_cookies += 1;
                hosts.insert(host_key.trim_start_matches('.').to_ascii_lowercase());

                if creation_utc > 0 {
                    min_creation = Some(min_creation.map_or(creation_utc, |m| m.min(creation_utc)));
                    max_creation = Some(max_creation.map_or(creation_utc, |m| m.max(creation_utc)));
                    if last_update_utc > creation_utc {
                        out.updated_cookie_count += 1;
                    }
                }
                if !top_frame.is_empty() {
                    out.partitioned_cookie_count += 1;
                }
                if encrypted.starts_with(b"v20") {
                    out.v20_abe_cookie_count += 1;
                }
                if let Some(vendor) = waf_clearance_vendor(&name) {
                    out.waf_tokens.push(WafTokenFinding {
                        name,
                        host_key,
                        vendor: vendor.into(),
                        stale_cross_ip: ip_changed,
                    });
                }
            }
        }
    }

    out.distinct_hosts = hosts.len();
    if let (Some(min_c), Some(max_c)) = (min_creation, max_creation) {
        // Chromium timestamps are microseconds since 1601-01-01 UTC.
        let span_micros = (max_c - min_c).max(0) as f64;
        out.cookie_age_span_hours = round2(span_micros / 3_600_000_000.0);
    }

    out.cookie_robot_burst_detected = out.total_cookies >= 25
        && out.distinct_hosts >= 10
        && out.cookie_age_span_hours < 0.5
        && out.updated_cookie_count <= 2;

    out.storage_decoupled =
        out.total_cookies >= 20 && !out.local_storage_present && !out.indexed_db_present;

    out.is_day_zero_cold =
        out.total_cookies == 0 && !out.local_storage_present && !out.indexed_db_present;
    out.lifecycle_stage = out.classify_lifecycle();

    out
}

fn table_columns(conn: &Connection, table: &str) -> HashSet<String> {
    let mut cols = HashSet::new();
    let sql = format!("PRAGMA table_info({table})");
    if let Ok(mut stmt) = conn.prepare(&sql) {
        if let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(1)) {
            for col in rows.flatten() {
                cols.insert(col);
            }
        }
    }
    cols
}

fn dir_has_data_files(dir: &Path, extensions: &[&str]) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext_ok = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| extensions.iter().any(|want| want.eq_ignore_ascii_case(e)))
            .unwrap_or(false);
        if ext_ok && entry.metadata().map(|m| m.len() > 0).unwrap_or(false) {
            return true;
        }
    }
    false
}

fn dir_has_entries(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .ok()
        .and_then(|mut it| it.next())
        .is_some()
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aged_storage() -> StorageForensics {
        StorageForensics {
            cookies_db_found: true,
            total_cookies: 48,
            distinct_hosts: 14,
            cookie_age_span_hours: 96.0,
            updated_cookie_count: 18,
            partitioned_cookie_count: 4,
            v20_abe_cookie_count: 0,
            cookie_robot_burst_detected: false,
            local_storage_present: true,
            indexed_db_present: true,
            storage_decoupled: false,
            waf_tokens: vec![],
            is_day_zero_cold: false,
            lifecycle_stage: StorageLifecycleStage::Mature,
        }
    }

    #[test]
    fn clean_aged_profile_scores_ready() {
        let report = evaluate_coherence(&CoherenceInput {
            has_proxy: true,
            proxy_required: true,
            observed_egress_ip: Some("185.220.101.42".into()),
            storage: aged_storage(),
            ..Default::default()
        });
        assert_eq!(report.band, CoherenceBand::Ready);
        assert!(report.score >= 90.0, "got {}", report.score);
        assert_eq!(report.gate_product, 1.0);
        assert_eq!(report.gates.len(), 10);
        assert_eq!(report.card_term, 1.0);
        assert_eq!(
            report
                .gates
                .iter()
                .filter(|g| g.remediation_code == "ok")
                .count(),
            10
        );
    }

    #[test]
    fn card_gates_fire_and_gate_product_drops() {
        let report = evaluate_coherence(&CoherenceInput {
            has_proxy: true,
            proxy_required: true,
            observed_egress_ip: Some("185.220.101.42".into()),
            storage: aged_storage(),
            billing_geo_aligned: Some(false),
            recent_failed_attempts: Some(4),
            human_cadence_or_3ds: Some(false),
            ..Default::default()
        });
        let g8 = report.gates.iter().find(|g| g.id == "G8").unwrap();
        let g9 = report.gates.iter().find(|g| g.id == "G9").unwrap();
        let g10 = report.gates.iter().find(|g| g.id == "G10").unwrap();
        assert_eq!(g8.multiplier, 0.45);
        assert_eq!(g8.status, GateStatus::Veto);
        assert_eq!(g9.multiplier, 0.35);
        assert_eq!(g9.status, GateStatus::Veto);
        assert_eq!(g10.multiplier, 0.55);
        assert_eq!(g10.status, GateStatus::Caution);
        assert!(
            report.gate_product < 1.0,
            "gate_product={}",
            report.gate_product
        );
    }

    #[test]
    fn card_term_override_zero_blocks_submission() {
        let report = evaluate_coherence(&CoherenceInput {
            has_proxy: true,
            proxy_required: true,
            observed_egress_ip: Some("185.220.101.42".into()),
            storage: aged_storage(),
            billing_geo_aligned: Some(true),
            recent_failed_attempts: Some(0),
            human_cadence_or_3ds: Some(true),
            card_term_override: Some(0.0),
            ..Default::default()
        });
        assert_eq!(report.card_term, 0.0);
        assert_eq!(report.score, 0.0);
        assert_eq!(report.band, CoherenceBand::Veto);
    }

    #[test]
    fn no_card_context_leaves_card_term_one() {
        let report = evaluate_coherence(&CoherenceInput {
            has_proxy: true,
            proxy_required: true,
            observed_egress_ip: Some("185.220.101.42".into()),
            storage: aged_storage(),
            ..Default::default()
        });
        assert_eq!(report.card_term, 1.0);
        assert_eq!(report.band, CoherenceBand::Ready);
    }

    #[test]
    fn workspace_ip_collision_vetoes_otherwise_clean_profile() {
        let report = evaluate_coherence(&CoherenceInput {
            has_proxy: true,
            proxy_required: true,
            observed_egress_ip: Some("185.220.101.42".into()),
            storage: aged_storage(),
            workspace_collision: WorkspaceIpCollision {
                shared_endpoint: Some("185.220.101.42".into()),
                colliding_profiles: vec!["Profile B".into(), "Profile C".into()],
                is_cgnat: false,
            },
            ..Default::default()
        });
        assert!(report.pillars.additive_baseline >= 85.0);
        assert_eq!(report.band, CoherenceBand::Veto);
        assert!(
            report.score < 45.0,
            "expected veto score, got {}",
            report.score
        );
        let g6 = report.gates.iter().find(|g| g.id == "G6").unwrap();
        assert_eq!(g6.multiplier, 0.40);
        assert_eq!(g6.remediation_code, "workspace_ip_collision");
    }

    #[test]
    fn stale_waf_token_replay_triggers_g5_veto() {
        let mut storage = aged_storage();
        storage.waf_tokens.push(WafTokenFinding {
            name: "cf_clearance".into(),
            host_key: ".example.com".into(),
            vendor: "Cloudflare".into(),
            stale_cross_ip: true,
        });
        let report = evaluate_coherence(&CoherenceInput {
            has_proxy: true,
            proxy_required: true,
            observed_egress_ip: Some("203.0.113.88".into()),
            storage,
            ..Default::default()
        });
        assert_eq!(report.band, CoherenceBand::Veto);
        let g5 = report.gates.iter().find(|g| g.id == "G5").unwrap();
        assert_eq!(g5.multiplier, 0.30);
        assert_eq!(g5.remediation_code, "stale_waf_tokens");
    }

    #[test]
    fn cgnat_attenuation_stays_ready() {
        let report = evaluate_coherence(&CoherenceInput {
            has_proxy: true,
            proxy_required: true,
            observed_egress_ip: Some("100.64.12.8".into()),
            anonymizer_status: AnonymizerStatus::LowConfidenceCgnat,
            storage: aged_storage(),
            ..Default::default()
        });
        assert_eq!(report.band, CoherenceBand::Ready);
        assert!(report.score >= 80.0, "got {}", report.score);
    }

    #[test]
    fn dbsc_cross_host_fires_g7_advisory() {
        let report = evaluate_coherence(&CoherenceInput {
            has_proxy: true,
            proxy_required: true,
            observed_egress_ip: Some("185.220.101.42".into()),
            storage: aged_storage(),
            dbsc_cross_host_warning: true,
            ..Default::default()
        });
        let g7 = report.gates.iter().find(|g| g.id == "G7").unwrap();
        assert_eq!(g7.multiplier, 0.85);
        assert_eq!(g7.status, GateStatus::Caution);
    }

    #[test]
    fn inspect_storage_detects_cookie_robot_burst_v20_and_stale_waf_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let cookies_dir = dir.path().join("Default").join("Network");
        std::fs::create_dir_all(&cookies_dir).unwrap();
        let db_path = cookies_dir.join("Cookies");

        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE cookies (
                creation_utc INTEGER NOT NULL,
                host_key TEXT NOT NULL,
                top_frame_site_key TEXT NOT NULL DEFAULT '',
                name TEXT NOT NULL,
                value TEXT NOT NULL DEFAULT '',
                encrypted_value BLOB NOT NULL DEFAULT X'',
                last_update_utc INTEGER NOT NULL DEFAULT 0
            );",
        )
        .unwrap();

        let base_ts: i64 = 13_380_000_000_000_000;
        for i in 0..28 {
            let name = if i == 0 {
                "cf_clearance".to_string()
            } else if i == 1 {
                "_abck".to_string()
            } else {
                format!("sess_{i}")
            };
            let enc: &[u8] = if i == 2 {
                b"v20encrypted"
            } else {
                b"v10encrypted"
            };
            conn.execute(
                "INSERT INTO cookies (creation_utc, host_key, top_frame_site_key, name, encrypted_value, last_update_utc)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    base_ts + i * 1_000_000,
                    format!(".site{}.example", i % 14),
                    if i % 5 == 0 { "https://example.com" } else { "" },
                    name,
                    enc,
                    base_ts + i * 1_000_000,
                ],
            )
            .unwrap();
        }
        drop(conn);

        let f = inspect_storage(dir.path(), Some("203.0.113.88"), Some("185.220.101.42"));
        assert!(f.cookies_db_found);
        assert_eq!(f.total_cookies, 28);
        assert_eq!(f.distinct_hosts, 14);
        assert!(f.cookie_robot_burst_detected);
        assert!(f.storage_decoupled);
        assert_eq!(f.v20_abe_cookie_count, 1);
        assert_eq!(f.waf_tokens.len(), 2);
        assert_eq!(f.stale_waf_token_count(), 2);
    }

    #[test]
    fn waf_clearance_vendor_matches_major_wafs_and_preserves_login_cookies() {
        assert_eq!(waf_clearance_vendor("cf_clearance"), Some("Cloudflare"));
        assert_eq!(waf_clearance_vendor("_abck"), Some("Akamai"));
        assert_eq!(waf_clearance_vendor("datadome"), Some("DataDome"));
        assert_eq!(waf_clearance_vendor("_px3"), Some("HUMAN / PerimeterX"));
        assert_eq!(waf_clearance_vendor("reese84"), Some("Imperva / Incapsula"));
        assert_eq!(waf_clearance_vendor("aws-waf-token"), Some("AWS WAF"));
        assert_eq!(
            waf_clearance_vendor("incap_ses_123_456"),
            Some("Imperva / Incapsula")
        );
        assert_eq!(waf_clearance_vendor("session_id"), None);
        assert_eq!(waf_clearance_vendor("auth_token"), None);
    }

    #[test]
    fn amiunique_snapshot_flags_cross_layer_mismatches_as_autofixable_and_passes_when_coherent() {
        let broken = AmiUniqueSnapshot {
            checked: true,
            reachable: true,
            url: "https://amiunique.org/fingerprint".into(),
            verdict: Some("Unique".into()),
            is_unique: Some(true),
            http_user_agent: Some(
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36"
                    .into(),
            ),
            js_user_agent: Some(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36"
                    .into(),
            ),
            http_accept_language: Some("de-DE,en-US;q=0.9".into()),
            js_languages: vec!["de-DE".into(), "en-US;q=0.9".into()],
            sec_ch_ua_platform: Some("\"macOS\"".into()),
            js_platform: Some("MacIntel".into()),
            webgl_vendor: Some("Google Inc. (Apple)".into()),
            webgl_renderer: Some(
                "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)".into(),
            ),
            ..Default::default()
        };

        let report = evaluate_coherence(&CoherenceInput {
            has_proxy: true,
            proxy_required: true,
            observed_egress_ip: Some("185.220.101.42".into()),
            storage: aged_storage(),
            amiunique: Some(broken),
            ..Default::default()
        });
        assert_eq!(report.band, CoherenceBand::Veto);
        assert!(report.auto_fixable_count >= 4);
        assert!(report
            .audit_findings
            .iter()
            .any(|f| f.id == "amiunique_ua_header_js_mismatch" && f.auto_fixable));
        assert!(report
            .audit_findings
            .iter()
            .any(|f| f.id == "amiunique_client_hints_mismatch" && f.auto_fixable));
        assert!(report
            .audit_findings
            .iter()
            .any(|f| f.id == "amiunique_accept_language_anomaly" && f.auto_fixable));
        assert!(report
            .audit_findings
            .iter()
            .any(|f| f.id == "amiunique_webgl_os_mismatch" && f.auto_fixable));
        assert!(report.short_report.contains("AmIUnique.org"));

        let coherent = AmiUniqueSnapshot {
            checked: true,
            reachable: true,
            url: "https://amiunique.org/fingerprint".into(),
            verdict: Some("Consistent with desktop macOS Chrome".into()),
            is_unique: Some(false),
            http_user_agent: Some(
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36"
                    .into(),
            ),
            js_user_agent: Some(
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36"
                    .into(),
            ),
            http_accept_language: Some("en-US,en;q=0.9".into()),
            js_languages: vec!["en-US".into(), "en".into()],
            sec_ch_ua_platform: Some("\"macOS\"".into()),
            js_platform: Some("MacIntel".into()),
            timezone: Some("America/New_York".into()),
            webgl_vendor: Some("Google Inc. (Apple)".into()),
            webgl_renderer: Some(
                "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)".into(),
            ),
            screen_resolution: Some("1512×982 · 24-bit".into()),
            ..Default::default()
        };
        let clean_report = evaluate_coherence(&CoherenceInput {
            has_proxy: true,
            proxy_required: true,
            observed_egress_ip: Some("185.220.101.42".into()),
            storage: aged_storage(),
            amiunique: Some(coherent),
            ..Default::default()
        });
        assert_eq!(clean_report.band, CoherenceBand::Ready);
        assert_eq!(clean_report.auto_fixable_count, 0);
        assert!(clean_report.short_report.contains("AmIUnique.org"));
    }

    #[test]
    fn storage_lifecycle_classifies_all_six_thermodynamic_states() {
        let cold = StorageForensics {
            is_day_zero_cold: true,
            ..Default::default()
        };
        assert_eq!(
            cold.classify_lifecycle(),
            StorageLifecycleStage::DayZeroCold
        );

        let warming = StorageForensics {
            cookies_db_found: true,
            total_cookies: 8,
            distinct_hosts: 4,
            cookie_age_span_hours: 6.0,
            updated_cookie_count: 1,
            local_storage_present: true,
            is_day_zero_cold: false,
            ..Default::default()
        };
        assert_eq!(warming.classify_lifecycle(), StorageLifecycleStage::Warming);

        let mature = StorageForensics {
            cookies_db_found: true,
            total_cookies: 40,
            distinct_hosts: 12,
            cookie_age_span_hours: 72.0,
            updated_cookie_count: 10,
            local_storage_present: true,
            indexed_db_present: true,
            is_day_zero_cold: false,
            ..Default::default()
        };
        assert_eq!(mature.classify_lifecycle(), StorageLifecycleStage::Mature);

        let burst = StorageForensics {
            cookie_robot_burst_detected: true,
            ..mature.clone()
        };
        assert_eq!(
            burst.classify_lifecycle(),
            StorageLifecycleStage::SyntheticBurst
        );

        let decoupled = StorageForensics {
            storage_decoupled: true,
            local_storage_present: false,
            indexed_db_present: false,
            ..mature.clone()
        };
        assert_eq!(
            decoupled.classify_lifecycle(),
            StorageLifecycleStage::StorageDecoupled
        );

        let stale_waf = StorageForensics {
            waf_tokens: vec![WafTokenFinding {
                name: "cf_clearance".into(),
                host_key: ".example.com".into(),
                vendor: "Cloudflare".into(),
                stale_cross_ip: true,
            }],
            ..mature
        };
        assert_eq!(
            stale_waf.classify_lifecycle(),
            StorageLifecycleStage::RouteRotatedStaleWaf
        );
    }
}
