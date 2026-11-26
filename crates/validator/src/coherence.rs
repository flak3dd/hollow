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

/// Stable identifier for the AmIUnique.org external fingerprint test source.
pub const AMIUNIQUE_SOURCE: &str = "amiunique.org";
/// Display label for AmIUnique.org.
pub const AMIUNIQUE_LABEL: &str = "AmIUnique.org";
/// Live test URL evaluated inside the profile's own proxied browser via CDP.
pub const AMIUNIQUE_URL: &str = "https://amiunique.org/fingerprint";

/// Lifecycle state of an external fingerprint / coherence test source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExternalScoreStatus {
    /// External source completed and returned a parsed score/verdict.
    Ok,
    /// Source is available for this running profile, but has not been run yet.
    NotRun,
    /// Profile is stopped; launch it so the external test runs through its browser & proxy.
    RequiresRunningBrowser,
    /// External source timed out before returning a result.
    Timeout,
    /// External source failed or returned an unparseable response.
    Error,
}

/// One attribute population ratio reported by an external test source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExternalAttributeScore {
    pub name: String,
    pub value: String,
    /// Share of observed browsers matching this attribute (`0.0..=100.0`).
    pub similarity_pct: f64,
    /// Category label (`"summary"`, `"rare"`, `"bot"`, `"header"`, `"js"`).
    pub category: String,
}

/// Score and diagnostic verdict from an external fingerprint test source (such as `amiunique.org`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExternalScoreResult {
    /// Stable source key (e.g. `"amiunique.org"`).
    pub source: String,
    /// Human-readable name (e.g. `"AmIUnique.org"`).
    pub label: String,
    /// Endpoint URL checked by the profile's browser.
    pub url: String,
    pub status: ExternalScoreStatus,
    /// Normalized 0–100 crowd-commonality & bot-hygiene score when `status == Ok`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    /// Short verdict label (e.g. `"Unique"`, `"Almost unique"`, `"Not unique"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<String>,
    /// Concise human-readable summary of the external verdict and key ratios.
    pub summary: String,
    /// Fingerprint digest returned by the external source, if present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint_hash: Option<String>,
    /// Exact matching fingerprints observed (`similarFpTotal` on AmIUnique).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub similar_count: Option<u64>,
    /// Total fingerprints in the source's dataset (`totalAll` on AmIUnique).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dataset_size: Option<u64>,
    /// Exact-match share of dataset (`0.0..=100.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub similarity_pct: Option<f64>,
    /// Key summary attributes and notable rare attributes (`< 1%` similarity).
    #[serde(default)]
    pub highlights: Vec<ExternalAttributeScore>,
    /// Automation / bot-detection signals flagged by the external source.
    #[serde(default)]
    pub bot_flags: Vec<String>,
    /// End-to-end probe duration in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// Unix epoch timestamp in milliseconds when the test completed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at_epoch_ms: Option<u64>,
}

/// Placeholder entry indicating `amiunique.org` is wired as an external source
/// and ready to run (or waiting for the profile browser to be launched).
pub fn amiunique_placeholder(profile_running: bool) -> ExternalScoreResult {
    if profile_running {
        ExternalScoreResult {
            source: AMIUNIQUE_SOURCE.into(),
            label: AMIUNIQUE_LABEL.into(),
            url: AMIUNIQUE_URL.into(),
            status: ExternalScoreStatus::NotRun,
            score: None,
            verdict: None,
            summary: "Ready — run AmIUnique.org check to evaluate this running profile through its own browser and proxy (~25–35s).".into(),
            fingerprint_hash: None,
            similar_count: None,
            dataset_size: None,
            similarity_pct: None,
            highlights: Vec::new(),
            bot_flags: Vec::new(),
            duration_ms: None,
            checked_at_epoch_ms: None,
        }
    } else {
        ExternalScoreResult {
            source: AMIUNIQUE_SOURCE.into(),
            label: AMIUNIQUE_LABEL.into(),
            url: AMIUNIQUE_URL.into(),
            status: ExternalScoreStatus::RequiresRunningBrowser,
            score: None,
            verdict: None,
            summary: "Launch this profile first so AmIUnique.org runs inside its isolated browser and proxy.".into(),
            fingerprint_hash: None,
            similar_count: None,
            dataset_size: None,
            similarity_pct: None,
            highlights: Vec::new(),
            bot_flags: Vec::new(),
            duration_ms: None,
            checked_at_epoch_ms: None,
        }
    }
}

/// Builds a failed or timed-out `amiunique.org` external score entry.
pub fn amiunique_error(
    status: ExternalScoreStatus,
    reason: impl Into<String>,
    duration_ms: Option<u64>,
) -> ExternalScoreResult {
    ExternalScoreResult {
        source: AMIUNIQUE_SOURCE.into(),
        label: AMIUNIQUE_LABEL.into(),
        url: AMIUNIQUE_URL.into(),
        status,
        score: None,
        verdict: None,
        summary: reason.into(),
        fingerprint_hash: None,
        similar_count: None,
        dataset_size: None,
        similarity_pct: None,
        highlights: Vec::new(),
        bot_flags: Vec::new(),
        duration_ms,
        checked_at_epoch_ms: None,
    }
}

/// Parses an AmIUnique.org response (either the structured `POST /api/fingerprints`
/// / `window.$nuxt.$store.state.fingerprint.myFp` JSON payload, or the DOM fallback
/// snapshot) into a normalized [`ExternalScoreResult`].
pub fn parse_amiunique_payload(
    payload: &serde_json::Value,
    duration_ms: Option<u64>,
    checked_at_epoch_ms: Option<u64>,
) -> Result<ExternalScoreResult, String> {
    if payload.get("kind").and_then(|v| v.as_str()) == Some("dom_fallback") {
        return parse_amiunique_dom_fallback(payload, duration_ms, checked_at_epoch_ms);
    }

    let period_all = payload
        .get("similarFingerprints")
        .and_then(|s| s.get("0"))
        .ok_or_else(|| "missing similarFingerprints[\"0\"] in AmIUnique payload".to_string())?;

    let similar_count = period_all
        .get("similarFpTotal")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| "missing similarFpTotal in AmIUnique payload".to_string())?;
    let dataset_size = period_all
        .get("totalAll")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| "missing totalAll in AmIUnique payload".to_string())?;

    let similarity_ratio = if dataset_size > 0 {
        (similar_count as f64 / dataset_size as f64).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let similarity_pct = round2(similarity_ratio * 100.0);

    let verdict = if similar_count == 0 {
        "Unique"
    } else if similarity_ratio > 0.10 {
        "Not unique"
    } else {
        "Almost unique"
    };

    let fp_hash = payload
        .get("fpHashed")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let mut highlights = Vec::new();
    let mut core_subscores: Vec<f64> = Vec::new();
    let mut summary_parts: Vec<String> = Vec::new();

    if let Some(summary_arr) = payload
        .get("summary")
        .and_then(|s| s.get("0"))
        .and_then(|v| v.as_array())
    {
        for entry in summary_arr {
            let attr = entry
                .get("attribute")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let val = json_scalar_preview(entry.get("value"), 48);
            let ratio = entry
                .get("ratio")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0)
                .clamp(0.0, 1.0);
            let pct = round2(ratio * 100.0);
            let label = match attr {
                "os" => "OS",
                "browser" => "Browser",
                "primary" => "Language",
                "timezone" => "Timezone",
                other => other,
            };
            core_subscores.push(amiunique_ratio_subscore(ratio));
            summary_parts.push(format!("{label} {pct:.1}%"));
            highlights.push(ExternalAttributeScore {
                name: label.into(),
                value: val,
                similarity_pct: pct,
                category: "summary".into(),
            });
        }
    }

    let mut bot_flags = Vec::new();
    let mut rare_candidates: Vec<(f64, ExternalAttributeScore)> = Vec::new();

    if let Some(attrs) = payload
        .get("attributes")
        .and_then(|a| a.get("0"))
        .and_then(|v| v.as_array())
    {
        for entry in attrs {
            let attr = entry
                .get("attribute")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let raw_val = entry.get("value");
            let ratio = entry
                .get("ratio")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0)
                .clamp(0.0, 1.0);

            if matches!(
                attr,
                "webDriverValue" | "selenium" | "phantomJS" | "nightmareJS" | "sequentum"
            ) && json_is_truthy_flag(raw_val)
            {
                bot_flags.push(format!("{attr}=true"));
            }

            if matches!(
                attr,
                "platform"
                    | "webGLVendor"
                    | "webGLRenderer"
                    | "hardwareConcurrency"
                    | "deviceMemory"
                    | "screen_width"
                    | "screen_height"
                    | "accept-language"
                    | "x-ssl-protocol"
            ) {
                core_subscores.push(amiunique_ratio_subscore(ratio));
                if ratio < 0.01 {
                    let pretty = match attr {
                        "webGLVendor" => "WebGL vendor",
                        "webGLRenderer" => "WebGL renderer",
                        "hardwareConcurrency" => "CPU cores",
                        "deviceMemory" => "Device RAM",
                        "screen_width" => "Screen width",
                        "screen_height" => "Screen height",
                        "accept-language" => "Accept-Language",
                        "x-ssl-protocol" => "TLS protocol",
                        other => other,
                    };
                    rare_candidates.push((
                        ratio,
                        ExternalAttributeScore {
                            name: pretty.into(),
                            value: json_scalar_preview(raw_val, 64),
                            similarity_pct: round2(ratio * 100.0),
                            category: "rare".into(),
                        },
                    ));
                }
            }
        }
    }

    rare_candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, item) in rare_candidates.into_iter().take(4) {
        highlights.push(item);
    }

    let base_score = if core_subscores.is_empty() {
        match verdict {
            "Not unique" => 92.0,
            "Almost unique" => 78.0,
            _ => 62.0,
        }
    } else {
        core_subscores.iter().sum::<f64>() / core_subscores.len() as f64
    };
    let crowd_bonus = match verdict {
        "Not unique" => 10.0,
        "Almost unique" => 5.0,
        _ => 0.0,
    };
    let bot_penalty = (bot_flags.len() as f64) * 35.0;
    let score = round1((base_score + crowd_bonus - bot_penalty).clamp(0.0, 100.0));

    let dataset_fmt = format_with_commas(dataset_size);
    let mut summary = if similar_count == 0 {
        format!("Unique among {dataset_fmt} fingerprints")
    } else {
        let sim_fmt = format_with_commas(similar_count);
        format!("{verdict}: {sim_fmt} of {dataset_fmt} fingerprints match ({similarity_pct:.2}%)")
    };
    if !summary_parts.is_empty() {
        summary.push_str(&format!(" · {}", summary_parts.join(", ")));
    }
    if !bot_flags.is_empty() {
        summary.push_str(&format!(" · Bot flags: {}", bot_flags.join(", ")));
    }

    Ok(ExternalScoreResult {
        source: AMIUNIQUE_SOURCE.into(),
        label: AMIUNIQUE_LABEL.into(),
        url: AMIUNIQUE_URL.into(),
        status: ExternalScoreStatus::Ok,
        score: Some(score),
        verdict: Some(verdict.into()),
        summary,
        fingerprint_hash: fp_hash,
        similar_count: Some(similar_count),
        dataset_size: Some(dataset_size),
        similarity_pct: Some(similarity_pct),
        highlights,
        bot_flags,
        duration_ms,
        checked_at_epoch_ms,
    })
}

fn parse_amiunique_dom_fallback(
    payload: &serde_json::Value,
    duration_ms: Option<u64>,
    checked_at_epoch_ms: Option<u64>,
) -> Result<ExternalScoreResult, String> {
    let verdict_text = payload
        .get("verdictText")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing verdictText in AmIUnique DOM fallback".to_string())?;
    let lower = verdict_text.to_ascii_lowercase();
    let verdict = if lower.starts_with("no!") {
        "Not unique"
    } else if lower.starts_with("almost!") || lower.contains("browsers out of") {
        "Almost unique"
    } else {
        "Unique"
    };

    let mut highlights = Vec::new();
    let mut subscores = Vec::new();
    if let Some(cards) = payload.get("summaryCards").and_then(|v| v.as_array()) {
        for card in cards {
            let label = card
                .get("label")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .trim();
            let value = card
                .get("value")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .trim();
            let pct_text = card
                .get("pctText")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let pct = pct_text
                .replace('%', "")
                .trim()
                .parse::<f64>()
                .unwrap_or(0.0)
                .clamp(0.0, 100.0);
            if !label.is_empty() {
                subscores.push(amiunique_ratio_subscore(pct / 100.0));
                highlights.push(ExternalAttributeScore {
                    name: label.into(),
                    value: value.into(),
                    similarity_pct: round2(pct),
                    category: "summary".into(),
                });
            }
        }
    }

    let base = if subscores.is_empty() {
        match verdict {
            "Not unique" => 90.0,
            "Almost unique" => 78.0,
            _ => 64.0,
        }
    } else {
        subscores.iter().sum::<f64>() / subscores.len() as f64
    };
    let bonus = match verdict {
        "Not unique" => 10.0,
        "Almost unique" => 5.0,
        _ => 0.0,
    };

    Ok(ExternalScoreResult {
        source: AMIUNIQUE_SOURCE.into(),
        label: AMIUNIQUE_LABEL.into(),
        url: AMIUNIQUE_URL.into(),
        status: ExternalScoreStatus::Ok,
        score: Some(round1((base + bonus).clamp(0.0, 100.0))),
        verdict: Some(verdict.into()),
        summary: verdict_text.to_string(),
        fingerprint_hash: None,
        similar_count: None,
        dataset_size: None,
        similarity_pct: None,
        highlights,
        bot_flags: Vec::new(),
        duration_ms,
        checked_at_epoch_ms,
    })
}

fn amiunique_ratio_subscore(ratio: f64) -> f64 {
    if ratio >= 0.10 {
        100.0
    } else if ratio >= 0.02 {
        86.0
    } else if ratio >= 0.005 {
        72.0
    } else if ratio >= 0.001 {
        56.0
    } else if ratio > 0.0 {
        38.0
    } else {
        22.0
    }
}

fn json_is_truthy_flag(v: Option<&serde_json::Value>) -> bool {
    match v {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::String(s)) => {
            matches!(s.trim().to_ascii_lowercase().as_str(), "true" | "yes" | "1")
        }
        Some(serde_json::Value::Number(n)) => n.as_i64().is_some_and(|x| x > 0),
        _ => false,
    }
}

fn json_scalar_preview(v: Option<&serde_json::Value>, max_chars: usize) -> String {
    let raw = match v {
        Some(serde_json::Value::String(s)) => s.trim().to_string(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        Some(serde_json::Value::Bool(b)) => b.to_string(),
        Some(other) => other.to_string(),
        None => "—".to_string(),
    };
    if raw.chars().count() <= max_chars {
        raw
    } else {
        let truncated: String = raw.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{truncated}…")
    }
}

fn format_with_commas(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (idx, ch) in s.chars().enumerate() {
        let rem = s.len() - idx;
        if idx > 0 && rem % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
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
    /// Structured static/hygiene findings gathered before scoring.
    pub audit_findings: Vec<CoherenceAuditFinding>,
    /// External fingerprint/coherence test score sources (e.g. `amiunique.org`).
    pub external_scores: Vec<ExternalScoreResult>,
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
    pub storage: StorageForensics,
    pub workspace_collision: WorkspaceIpCollision,
    /// True when live CDP browser signals were included alongside offline checks.
    pub live_cdp_included: bool,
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
    /// External test score sources (e.g. `amiunique.org`) evaluated alongside the local engine.
    #[serde(default)]
    pub external_scores: Vec<ExternalScoreResult>,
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
    let (fatal_count, warning_count, info_count) = match &input.live_report {
        Some(rep) => (
            rep.count_at(Severity::Fatal) + input.static_fatal_count,
            rep.count_at(Severity::Warning) + input.static_warning_count,
            rep.count_at(Severity::Info),
        ),
        None => (input.static_fatal_count, input.static_warning_count, 0),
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
            // Only the User-Agent vs the host OS is compared; the proxy's own
            // TCP/TLS stack is not probed, so say that rather than "none found".
            summary: "User-Agent OS matches the host OS. The proxy's TCP/TLS stack is not probed."
                .into(),
            remedy: None,
        },
        TransportAlignment::TcpOsMismatch => CoherenceGate {
            id: "G1".into(),
            name: "Transport ↔ OS/TLS".into(),
            multiplier: 0.55,
            status: GateStatus::Veto,
            remediation_code: "tcp_os_mismatch".into(),
            summary: "The User-Agent claims a different OS from the machine (or proxy) whose TCP/IP stack sites see."
                .into(),
            remedy: Some(
                "Use a User-Agent for the host OS, or route through a proxy whose stack matches the claimed OS."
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
            summary: "No contradiction found between timezone, Accept-Language, Geo Identity and proxy geo settings."
                .into(),
            remedy: None,
        },
        GeoLocaleAlignment::MinorDrift => CoherenceGate {
            id: "G3".into(),
            name: "Geo / Locale / WebRTC".into(),
            multiplier: 0.85,
            status: GateStatus::Caution,
            remediation_code: "locale_minor_drift".into(),
            summary: "Timezone, Accept-Language or proxy geo only partly match, or are unset.".into(),
            remedy: Some(
                "Attach a Geo Identity, enable 'Match language & timezone to proxy country', or pick a language spoken in the timezone's country."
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
            summary: format!("{n} recent failed attempts; exceeds the safe cooldown threshold."),
            remedy: Some(
                "Abandon this card for now—repeated declines compound issuer velocity risk.".into(),
            ),
        },
        Some(n) if n >= 1 => CoherenceGate {
            id: "G9".into(),
            name: "Attempt Velocity / Cooldown".into(),
            multiplier: 0.70,
            status: GateStatus::Caution,
            remediation_code: "elevated_attempt_velocity".into(),
            summary: format!("{n} recent failed attempt(s); cooldown still winding down."),
            remedy: Some(
                "Wait for the cooldown window to expire before retrying this card.".into(),
            ),
        },
        Some(_) => CoherenceGate {
            id: "G9".into(),
            name: "Attempt Velocity / Cooldown".into(),
            multiplier: 1.00,
            status: GateStatus::Pass,
            remediation_code: "ok".into(),
            summary: "No recent failed attempts inside the cooldown window.".into(),
            remedy: None,
        },
        None => CoherenceGate {
            id: "G9".into(),
            name: "Attempt Velocity / Cooldown".into(),
            multiplier: 1.00,
            status: GateStatus::Pass,
            remediation_code: "ok".into(),
            summary: "No card context; attempt velocity not evaluated.".into(),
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
    // A vetoed gate is a contradiction the score alone can average away, so it
    // keeps the band out of Ready even when the number is high.
    let band = match CoherenceBand::from_score(score) {
        CoherenceBand::Ready if gates.iter().any(|g| g.status == GateStatus::Veto) => {
            CoherenceBand::Caution
        }
        band => band,
    };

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
                            | "headless_ua"
                            | "webgl_software"
                            | "webgl_os_mismatch"
                            | "platform_ua_mismatch"
                    ),
                    fix_action: f.remedy.clone(),
                });
            }
        }
    }

    for ext in &input.external_scores {
        if ext.status == ExternalScoreStatus::Ok && !ext.bot_flags.is_empty() {
            let fid = format!("external_{}_bot_flags", ext.source.replace('.', "_"));
            if seen_ids.insert(fid.clone()) {
                audit_findings.push(CoherenceAuditFinding {
                    id: fid,
                    category: "browser".into(),
                    severity: "warning".into(),
                    title: format!("{}: automation markers detected", ext.label),
                    detail: format!(
                        "{} flagged automation attributes: {}.",
                        ext.label,
                        ext.bot_flags.join(", ")
                    ),
                    auto_fixable: false,
                    fix_action: None,
                });
            }
        }
    }

    audit_findings.sort_by_key(|f| match f.severity.as_str() {
        "fatal" => 0u8,
        "warning" => 1u8,
        _ => 2u8,
    });

    let auto_fixable_count = audit_findings.iter().filter(|f| f.auto_fixable).count();
    let short_report = build_short_report(
        score,
        band,
        &gates,
        &audit_findings,
        auto_fixable_count,
        input.live_report.is_some(),
        &input.external_scores,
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
        storage,
        workspace_collision: input.workspace_collision.clone(),
        live_cdp_included: input.live_report.is_some(),
        disclaimer:
            "Diagnostic coherence and hygiene score only—not a guarantee of anonymity or evasion."
                .into(),
        audit_findings,
        auto_fixable_count,
        short_report,
        external_scores: input.external_scores.clone(),
    }
}

fn build_short_report(
    score: f64,
    band: CoherenceBand,
    gates: &[CoherenceGate],
    findings: &[CoherenceAuditFinding],
    auto_fixable_count: usize,
    live_cdp: bool,
    external_scores: &[ExternalScoreResult],
) -> String {
    let band_label = match band {
        CoherenceBand::Ready => "READY",
        CoherenceBand::Caution => "CAUTION",
        CoherenceBand::Veto => "VETO",
    };
    let mode = if live_cdp {
        "Live CDP + Offline"
    } else {
        "Offline Pre-Launch"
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

    let mut summary = if findings.is_empty() && veto_gates == 0 && caution_gates == 0 {
        format!(
            "{score:.1}/100 ({band_label} · {mode}) — All 10 coherence gates passed with no configuration or hygiene contradictions detected."
        )
    } else {
        // Say why the band is what it is, so a VETO band never sits next to
        // "0 veto gates" without explanation: the band comes from the score.
        let vetoed: Vec<&str> = gates
            .iter()
            .filter(|g| g.status == GateStatus::Veto)
            .map(|g| g.id.as_str())
            .collect();
        let why = match (band, veto_gates) {
            (_, n) if n > 0 => format!("vetoed by {}", vetoed.join(", ")),
            (CoherenceBand::Veto, _) => {
                "score under 50 from combined penalties; no single gate vetoed".to_string()
            }
            (CoherenceBand::Caution, _) => {
                "score under 75 from combined penalties; no gate vetoed".to_string()
            }
            (CoherenceBand::Ready, _) => "no gate vetoed".to_string(),
        };
        let mut s = format!(
            "{score:.1}/100 ({band_label} · {mode}) — {why}. {fatal_count} fatal, {warn_count} warning finding(s); {veto_gates} veto and {caution_gates} caution gate(s)."
        );
        let top_titles: Vec<&str> = findings.iter().take(3).map(|f| f.title.as_str()).collect();
        if !top_titles.is_empty() {
            s.push_str(&format!(" Top issues: {}.", top_titles.join("; ")));
        }
        if auto_fixable_count > 0 {
            s.push_str(&format!(
                " {auto_fixable_count} issue(s) can be repaired automatically with Quick Fix."
            ));
        }
        s
    };

    for ext in external_scores {
        if ext.status == ExternalScoreStatus::Ok {
            if let Some(ext_score) = ext.score {
                let v = ext.verdict.as_deref().unwrap_or("Checked");
                summary.push_str(&format!(
                    " External ({}): {ext_score:.1}/100 ({v}).",
                    ext.source
                ));
            }
        }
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
    fn a_user_agent_for_another_os_vetoes_g1_and_the_report_says_so() {
        let report = evaluate_coherence(&CoherenceInput {
            has_proxy: true,
            proxy_required: true,
            observed_egress_ip: Some("185.220.101.42".into()),
            storage: aged_storage(),
            transport_alignment: TransportAlignment::TcpOsMismatch,
            ..Default::default()
        });
        let g1 = report.gates.iter().find(|g| g.id == "G1").unwrap();
        assert_eq!(g1.status, GateStatus::Veto);
        assert_ne!(report.band, CoherenceBand::Ready);
        assert!(
            report.short_report.contains("vetoed by G1"),
            "{}",
            report.short_report
        );
    }

    #[test]
    fn unprobed_gates_do_not_claim_a_clean_bill() {
        let report = evaluate_coherence(&CoherenceInput::default());
        let g1 = report.gates.iter().find(|g| g.id == "G1").unwrap();
        assert!(g1.summary.contains("not probed"), "{}", g1.summary);
    }

    /// The band comes from the score while the gate counts come from the
    /// gates; the sentence must explain a VETO band with no vetoed gate
    /// instead of printing "VETO ... 0 veto gate(s)" bare.
    #[test]
    fn the_short_report_explains_the_band() {
        let mut inputs = vec![
            CoherenceInput::default(),
            CoherenceInput {
                storage: StorageForensics {
                    cookie_robot_burst_detected: true,
                    storage_decoupled: true,
                    v20_abe_cookie_count: 3,
                    ..aged_storage()
                },
                static_warning_count: 3,
                geo_locale_alignment: GeoLocaleAlignment::MinorDrift,
                ..Default::default()
            },
            CoherenceInput {
                transport_alignment: TransportAlignment::TcpOsMismatch,
                geo_locale_alignment: GeoLocaleAlignment::MismatchOrLeak,
                ..Default::default()
            },
        ];
        for warnings in 0..6 {
            inputs.push(CoherenceInput {
                static_warning_count: warnings,
                ..Default::default()
            });
        }
        for input in &inputs {
            let report = evaluate_coherence(input);
            let vetoed = report.gates.iter().any(|g| g.status == GateStatus::Veto);
            let text = &report.short_report;
            if vetoed {
                assert!(text.contains("vetoed by G"), "{text}");
                assert_ne!(report.band, CoherenceBand::Ready, "{text}");
            } else if report.band == CoherenceBand::Veto {
                assert!(text.contains("no single gate vetoed"), "{text}");
            }
            assert!(!text.contains("across 0 veto"), "{text}");
        }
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
    fn parse_amiunique_nuxt_payload_computes_score_highlights_and_bot_flags() {
        let payload = serde_json::json!({
            "kind": "nuxt_store",
            "fpHashed": "e81cc2abae7fbf40189acda8af5565942f841d53",
            "similarFingerprints": {
                "0": { "total": 0, "similarFpTotal": 0, "sameCookieTotal": 0, "totalAll": 5728898 }
            },
            "summary": {
                "0": [
                    { "attribute": "os", "value": "mac os", "cpt": 628888, "ratio": 0.1098 },
                    { "attribute": "browser", "value": "chrome", "cpt": 2767295, "ratio": 0.4830 },
                    { "attribute": "primary", "value": "en", "cpt": 3783145, "ratio": 0.6604 },
                    { "attribute": "timezone", "value": "-660", "cpt": 25021, "ratio": 0.0044 }
                ]
            },
            "attributes": {
                "0": [
                    { "attribute": "platform", "value": "MacIntel", "ratio": 0.1060 },
                    { "attribute": "webGLVendor", "value": "Google Inc. (Apple)", "ratio": 0.0520 },
                    { "attribute": "webGLRenderer", "value": "ANGLE (Apple, ANGLE Metal Renderer: Apple M3 Pro)", "ratio": 0.0031 },
                    { "attribute": "webDriverValue", "value": "false", "ratio": 0.99 }
                ]
            }
        });

        let parsed = parse_amiunique_payload(&payload, Some(18_420), Some(1_700_000_000_000))
            .expect("valid amiunique payload");
        assert_eq!(parsed.source, AMIUNIQUE_SOURCE);
        assert_eq!(parsed.status, ExternalScoreStatus::Ok);
        assert_eq!(parsed.verdict.as_deref(), Some("Unique"));
        assert_eq!(parsed.similar_count, Some(0));
        assert_eq!(parsed.dataset_size, Some(5_728_898));
        assert_eq!(parsed.similarity_pct, Some(0.0));
        assert!(parsed.bot_flags.is_empty());
        assert!(parsed.score.unwrap() >= 70.0, "got {:?}", parsed.score);
        assert!(parsed.summary.contains("5,728,898"));
        assert!(parsed.highlights.iter().any(|h| h.name == "Browser" && h.category == "summary"));
        assert!(parsed.highlights.iter().any(|h| h.name == "WebGL renderer" && h.category == "rare"));

        // Fold into CoherenceReport and confirm short_report mentions amiunique.org.
        let report = evaluate_coherence(&CoherenceInput {
            has_proxy: true,
            proxy_required: true,
            observed_egress_ip: Some("203.0.113.10".into()),
            storage: aged_storage(),
            external_scores: vec![parsed],
            ..Default::default()
        });
        assert_eq!(report.external_scores.len(), 1);
        assert!(
            report.short_report.contains("External (amiunique.org):"),
            "{}",
            report.short_report
        );
    }

    #[test]
    fn amiunique_bot_flags_penalize_external_score_and_surface_finding() {
        let payload = serde_json::json!({
            "similarFingerprints": {
                "0": { "total": 12, "similarFpTotal": 12, "sameCookieTotal": 0, "totalAll": 1000 }
            },
            "summary": {
                "0": [
                    { "attribute": "os", "value": "linux", "ratio": 0.12 },
                    { "attribute": "browser", "value": "chrome", "ratio": 0.45 }
                ]
            },
            "attributes": {
                "0": [
                    { "attribute": "webDriverValue", "value": true, "ratio": 0.002 },
                    { "attribute": "selenium", "value": "true", "ratio": 0.0001 }
                ]
            }
        });
        let parsed = parse_amiunique_payload(&payload, None, None).unwrap();
        assert_eq!(parsed.verdict.as_deref(), Some("Almost unique"));
        assert_eq!(parsed.bot_flags.len(), 2);
        assert!(parsed.score.unwrap() <= 40.0, "got {:?}", parsed.score);

        let report = evaluate_coherence(&CoherenceInput {
            external_scores: vec![parsed],
            ..Default::default()
        });
        assert!(report
            .audit_findings
            .iter()
            .any(|f| f.id == "external_amiunique_org_bot_flags"));
    }

    #[test]
    fn parse_amiunique_dom_fallback_extracts_verdict_and_summary() {
        let payload = serde_json::json!({
            "kind": "dom_fallback",
            "verdictText": "No! 800000 browsers out of the 5000000 observed browsers have exactly the same fingerprint as yours (16.00 %).",
            "summaryCards": [
                { "label": "Operating system", "value": "Windows", "pctText": "42.50 %" },
                { "label": "Web browser", "value": "Chrome", "pctText": "51.10 %" }
            ]
        });
        let parsed = parse_amiunique_payload(&payload, Some(12_000), None).unwrap();
        assert_eq!(parsed.status, ExternalScoreStatus::Ok);
        assert_eq!(parsed.verdict.as_deref(), Some("Not unique"));
        assert_eq!(parsed.score, Some(100.0));
        assert_eq!(parsed.highlights.len(), 2);
    }

    #[test]
    fn storage_lifecycle_classifies_all_six_thermodynamic_states() {
        let cold = StorageForensics {
            is_day_zero_cold: true,
            ..Default::default()
        };
        assert_eq!(cold.classify_lifecycle(), StorageLifecycleStage::DayZeroCold);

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
