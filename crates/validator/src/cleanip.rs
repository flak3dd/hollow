//! cleanip.io purity assessment for a profile's exit IP.
//!
//! Parsing and grading are pure. The HTTP call lives in the API, which sends
//! it through the profile proxy. A missing key, a rate limit, or a transport
//! error is [`CleanIpStatus::Unknown`], never a fail: the check reports what
//! cleanip.io said, and it does not invent a verdict when cleanip.io did not
//! answer.
//!
//! Grades follow cleanip.io's published bands: A+ from 91, A from 81, B from
//! 66, C from 46, D from 21, and F below that. This check maps A and A+ to
//! pass, B and C to warn, and D and F to fail.

use crate::{Finding, Severity};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::net::IpAddr;

/// Stable id. Counted with the other validator check ids.
pub const CHECK_ID: &str = "cleanip.ip_assessment";

/// Grades that pass.
pub const PASS_GRADES: &[&str] = &["A+", "A"];
/// Grades that warn.
pub const WARN_GRADES: &[&str] = &["B", "C"];
/// Grades that fail.
pub const FAIL_GRADES: &[&str] = &["D", "F"];

/// Lowest score in the A+ band (91–100).
pub const SCORE_A_PLUS_MIN: u8 = 91;
/// Lowest score in the A band (81–90).
pub const SCORE_A_MIN: u8 = 81;
/// Lowest score in the B band (66–80).
pub const SCORE_B_MIN: u8 = 66;
/// Lowest score in the C band (46–65).
pub const SCORE_C_MIN: u8 = 46;
/// Lowest score in the D band (21–45). Anything lower is F.
pub const SCORE_D_MIN: u8 = 21;

/// How long a successful assessment may be reused for the same exit IP.
pub const CACHE_TTL_SECS: u64 = 60 * 60;

const API_HOST: &str = "https://api.cleanip.io";
const REPORT_HOST: &str = "https://cleanip.io";

/// Pass, warn, fail, or unknown when cleanip.io was not consulted or did not answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CleanIpStatus {
    Pass,
    Warn,
    Fail,
    Unknown,
}

impl CleanIpStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Warn => "warn",
            Self::Fail => "fail",
            Self::Unknown => "unknown",
        }
    }
}

/// One cleanip.io reading of an exit IP, plus a link to the public report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CleanIpAssessment {
    pub status: CleanIpStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vpn: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tor: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abuse_reports: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blacklists: Option<u64>,
    /// IPQualityScore fraud score, 0–100, higher meaning riskier. Present only
    /// when the response included it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipqs_score: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_url: Option<String>,
    pub summary: String,
    /// One line of the flags the health check shows.
    pub flags_summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped_reason: Option<String>,
}

impl CleanIpAssessment {
    /// No verdict. Still links the public report when `ip` is a real address.
    pub fn unknown(ip: Option<&str>, reason: impl Into<String>) -> Self {
        let reason = reason.into();
        let ip = ip.and_then(normalize_ip);
        let report_url = ip.as_deref().and_then(report_url_for);
        Self {
            status: CleanIpStatus::Unknown,
            ip,
            score: None,
            grade: None,
            proxy: None,
            vpn: None,
            tor: None,
            abuse_reports: None,
            blacklists: None,
            ipqs_score: None,
            report_url,
            summary: reason.clone(),
            flags_summary: String::new(),
            skipped_reason: Some(reason),
        }
    }

    /// A finding for warn and fail. Pass and unknown stay out of the finding
    /// list so a clean browser is not marked inconsistent, and a missed
    /// request is not marked failed.
    pub fn finding(&self) -> Option<Finding> {
        let severity = match self.status {
            CleanIpStatus::Fail => Severity::Fatal,
            CleanIpStatus::Warn => Severity::Warning,
            CleanIpStatus::Pass | CleanIpStatus::Unknown => return None,
        };
        let mut observed = Vec::new();
        if let Some(grade) = &self.grade {
            observed.push(format!("grade {grade}"));
        }
        if let Some(score) = self.score {
            observed.push(format!("score {score}"));
        }
        if !self.flags_summary.is_empty() {
            observed.push(self.flags_summary.clone());
        }
        Some(
            Finding::new("cleanip.ip_assessment", severity, self.summary.clone())
                .observed(observed.join(", "))
                .expected("grade A or A+")
                .remedy(
                    "Open the cleanip.io report linked on this check. The score describes the exit IP; it does not change how the browser is launched.",
                ),
        )
    }
}

/// Public report page. `https://cleanip.io/8.8.8.8` is the page the site serves
/// for an address. IPv6 colons are percent-encoded so they stay in the path.
pub fn report_url_for(ip: &str) -> Option<String> {
    let ip = normalize_ip(ip)?;
    let rendered = match ip.parse::<IpAddr>().ok()? {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => v6.to_string().replace(':', "%3A"),
    };
    Some(format!("{REPORT_HOST}/{rendered}"))
}

/// Documented lookup URL. `None` selects `/api/v2/me`, which reports the IP
/// that actually reached cleanip.io.
pub fn lookup_url(ip: Option<&str>) -> Option<String> {
    let path = match ip {
        None => "/api/v2/me?detail=full&lang=en".to_string(),
        Some(raw) => {
            let ip = normalize_ip(raw)?;
            let rendered = match ip.parse::<IpAddr>().ok()? {
                IpAddr::V4(v4) => v4.to_string(),
                IpAddr::V6(v6) => v6.to_string().replace(':', "%3A"),
            };
            format!("/api/v2/{rendered}?detail=full&lang=en")
        }
    };
    Some(format!("{API_HOST}{path}"))
}

pub fn grade_for_score(score: u8) -> &'static str {
    if score >= SCORE_A_PLUS_MIN {
        "A+"
    } else if score >= SCORE_A_MIN {
        "A"
    } else if score >= SCORE_B_MIN {
        "B"
    } else if score >= SCORE_C_MIN {
        "C"
    } else if score >= SCORE_D_MIN {
        "D"
    } else {
        "F"
    }
}

pub fn status_for_grade(grade: &str) -> Option<CleanIpStatus> {
    let grade = grade.trim();
    if PASS_GRADES.iter().any(|g| g.eq_ignore_ascii_case(grade)) {
        Some(CleanIpStatus::Pass)
    } else if WARN_GRADES.iter().any(|g| g.eq_ignore_ascii_case(grade)) {
        Some(CleanIpStatus::Warn)
    } else if FAIL_GRADES.iter().any(|g| g.eq_ignore_ascii_case(grade)) {
        Some(CleanIpStatus::Fail)
    } else {
        None
    }
}

/// Turns an HTTP status and body into an assessment. Never panics on a bad
/// payload. `expected_ip` is the exit we asked about; a different address in
/// the body is unknown rather than a score for the wrong IP.
pub fn parse_response(status: u16, body: &str, expected_ip: Option<&str>) -> CleanIpAssessment {
    let expected = expected_ip.and_then(normalize_ip);
    if status == 429 {
        return CleanIpAssessment::unknown(
            expected.as_deref(),
            "cleanip.io rate limit or quota reached; this check was skipped",
        );
    }
    if status == 401 || status == 403 {
        return CleanIpAssessment::unknown(
            expected.as_deref(),
            "cleanip.io rejected the API key; this check was skipped",
        );
    }
    let value: Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(_) => {
            return CleanIpAssessment::unknown(
                expected.as_deref(),
                format!("cleanip.io returned HTTP {status} that was not a JSON report"),
            );
        }
    };
    if value.get("ok").and_then(Value::as_bool) == Some(false) || !(200..300).contains(&status) {
        let code = value
            .get("code")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let reason = if status == 429 || code.contains("quota") || code.contains("rate") {
            "cleanip.io rate limit or quota reached; this check was skipped"
        } else if code == "invalid_api_key" || code == "api_key_disabled" {
            "cleanip.io rejected the API key; this check was skipped"
        } else {
            "cleanip.io did not return a report; this check was skipped"
        };
        return CleanIpAssessment::unknown(expected.as_deref(), reason);
    }
    let ip = value
        .get("ip")
        .and_then(Value::as_str)
        .and_then(normalize_ip);
    if let Some(want) = &expected {
        match &ip {
            Some(got) if got == want => {}
            _ => {
                return CleanIpAssessment::unknown(
                    Some(want.as_str()),
                    "cleanip.io answered for a different IP than this profile's exit",
                );
            }
        }
    }
    let Some(ip) = ip else {
        return CleanIpAssessment::unknown(
            expected.as_deref(),
            "cleanip.io response did not include an IP",
        );
    };
    let (score, grade) = read_score_and_grade(&value);
    let grade = grade.or_else(|| score.map(grade_for_score).map(str::to_string));
    let Some(grade) = grade else {
        return CleanIpAssessment::unknown(
            Some(ip.as_str()),
            "cleanip.io response did not include a grade",
        );
    };
    let Some(status) = status_for_grade(&grade) else {
        return CleanIpAssessment::unknown(
            Some(ip.as_str()),
            format!("cleanip.io returned an unrecognised grade {grade}"),
        );
    };
    let risk = value.get("risk");
    let proxy = flag(risk, &value, &["proxy", "is_proxy"]);
    let vpn = flag(risk, &value, &["vpn", "is_vpn"]);
    let tor = flag(risk, &value, &["tor", "is_tor"]);
    let abuse_reports = count_field(risk, &value, &["abuse_reports"]);
    let blacklists =
        count_field(risk, &value, &["blacklists", "dnsbl_count"]).or_else(|| dnsbl_hits(&value));
    let ipqs_score = read_ipqs(&value);
    let flags_summary = flags_line(proxy, vpn, tor, abuse_reports, blacklists, ipqs_score);
    let summary = match score {
        Some(n) => format!("cleanip.io purity {n}/100, grade {grade}."),
        None => format!("cleanip.io grade {grade}."),
    };
    CleanIpAssessment {
        status,
        report_url: report_url_for(&ip),
        ip: Some(ip),
        score,
        grade: Some(canonical_grade(&grade)),
        proxy,
        vpn,
        tor,
        abuse_reports,
        blacklists,
        ipqs_score,
        summary,
        flags_summary,
        skipped_reason: None,
    }
}

fn canonical_grade(grade: &str) -> String {
    let trimmed = grade.trim();
    if trimmed.eq_ignore_ascii_case("A+") {
        "A+".into()
    } else {
        trimmed.to_ascii_uppercase()
    }
}

fn flags_line(
    proxy: Option<bool>,
    vpn: Option<bool>,
    tor: Option<bool>,
    abuse: Option<u64>,
    blacklists: Option<u64>,
    ipqs: Option<u8>,
) -> String {
    let mut parts = Vec::new();
    parts.push(format!("Proxy: {}", yes_no(proxy)));
    parts.push(format!("VPN: {}", yes_no(vpn)));
    parts.push(format!("Tor: {}", yes_no(tor)));
    if let Some(n) = abuse {
        parts.push(format!("Abuse reports: {n}"));
    }
    if let Some(n) = blacklists {
        parts.push(format!("Blocklists: {n}"));
    }
    if let Some(n) = ipqs {
        parts.push(format!("IPQS fraud score: {n}"));
    }
    parts.join(" · ")
}

fn yes_no(flag: Option<bool>) -> &'static str {
    match flag {
        Some(true) => "yes",
        Some(false) => "no",
        None => "not reported",
    }
}

fn read_score_and_grade(value: &Value) -> (Option<u8>, Option<String>) {
    for key in ["score", "purity"] {
        if let Some(obj) = value.get(key).filter(|v| v.is_object()) {
            let score = obj
                .get("value")
                .and_then(as_score)
                .or_else(|| obj.get("score").and_then(as_score));
            let grade = obj
                .get("grade")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            if score.is_some() || grade.is_some() {
                return (score, grade);
            }
        }
    }
    let score = value.get("score").and_then(as_score);
    let grade = value
        .get("grade")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    (score, grade)
}

fn as_score(value: &Value) -> Option<u8> {
    let n = value
        .as_u64()
        .or_else(|| value.as_i64().and_then(|i| u64::try_from(i).ok()))?;
    u8::try_from(n).ok().filter(|n| *n <= 100)
}

fn flag(risk: Option<&Value>, root: &Value, names: &[&str]) -> Option<bool> {
    for name in names {
        if let Some(v) = risk.and_then(|r| r.get(*name)) {
            if let Some(b) = v.as_bool() {
                return Some(b);
            }
        }
        if let Some(v) = root.get(*name) {
            if let Some(b) = v.as_bool() {
                return Some(b);
            }
        }
    }
    None
}

fn count_field(risk: Option<&Value>, root: &Value, names: &[&str]) -> Option<u64> {
    for name in names {
        if let Some(n) = risk.and_then(|r| r.get(*name)).and_then(as_count) {
            return Some(n);
        }
        if let Some(n) = root.get(*name).and_then(as_count) {
            return Some(n);
        }
    }
    None
}

fn as_count(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_i64().and_then(|i| u64::try_from(i).ok()))
}

fn dnsbl_hits(root: &Value) -> Option<u64> {
    root.get("dnsbl")
        .and_then(|d| d.get("hits"))
        .and_then(as_count)
}

fn read_ipqs(root: &Value) -> Option<u8> {
    let candidates = [
        root.pointer("/ipqs/ipqs_fraud_score"),
        root.pointer("/ipqs/fraud_score"),
        root.pointer("/ipqs_reference/ipqs_fraud_score"),
        root.get("ipqs_fraud_score"),
        root.pointer("/risk/ipqs_fraud_score"),
    ];
    candidates.into_iter().flatten().find_map(as_score)
}

pub fn normalize_ip(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let ip: IpAddr = trimmed.parse().ok()?;
    Some(ip.to_string())
}

/// Where a cleanip.io request is allowed to emerge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookupRoute {
    /// The profile has no proxy, so this machine is the exit.
    Direct,
    /// HTTP or SOCKS upstream. The request must use the tunnel.
    Tunnel,
    /// Layer-3 tunnel this process cannot dial. Do not fall back to direct.
    Unsupported,
}

pub fn lookup_route(kind: Option<&str>) -> LookupRoute {
    match kind.map(|k| k.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") => LookupRoute::Direct,
        Some("http") | Some("socks5") => LookupRoute::Tunnel,
        _ => LookupRoute::Unsupported,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(score: u8, grade: &str) -> String {
        format!(
            r#"{{
                "ok": true,
                "ip": "203.0.113.5",
                "score": {{ "value": {score}, "grade": "{grade}" }},
                "risk": {{
                    "proxy": false,
                    "vpn": true,
                    "tor": false,
                    "abuse_reports": 4,
                    "blacklists": 1
                }},
                "ipqs": {{ "ipqs_fraud_score": 82 }}
            }}"#
        )
    }

    #[test]
    fn grades_map_to_pass_warn_fail_at_the_published_floors() {
        assert_eq!(grade_for_score(100), "A+");
        assert_eq!(grade_for_score(SCORE_A_PLUS_MIN), "A+");
        assert_eq!(grade_for_score(SCORE_A_PLUS_MIN - 1), "A");
        assert_eq!(grade_for_score(SCORE_A_MIN), "A");
        assert_eq!(grade_for_score(SCORE_B_MIN), "B");
        assert_eq!(grade_for_score(SCORE_C_MIN), "C");
        assert_eq!(grade_for_score(SCORE_D_MIN), "D");
        assert_eq!(grade_for_score(SCORE_D_MIN - 1), "F");
        assert_eq!(status_for_grade("A+"), Some(CleanIpStatus::Pass));
        assert_eq!(status_for_grade("a"), Some(CleanIpStatus::Pass));
        assert_eq!(status_for_grade("B"), Some(CleanIpStatus::Warn));
        assert_eq!(status_for_grade("C"), Some(CleanIpStatus::Warn));
        assert_eq!(status_for_grade("D"), Some(CleanIpStatus::Fail));
        assert_eq!(status_for_grade("F"), Some(CleanIpStatus::Fail));
    }

    #[test]
    fn mocked_report_keeps_score_flags_ipqs_and_the_public_link() {
        let parsed = parse_response(200, &sample(71, "B"), Some("203.0.113.5"));
        assert_eq!(parsed.status, CleanIpStatus::Warn);
        assert_eq!(parsed.score, Some(71));
        assert_eq!(parsed.grade.as_deref(), Some("B"));
        assert_eq!(parsed.proxy, Some(false));
        assert_eq!(parsed.vpn, Some(true));
        assert_eq!(parsed.tor, Some(false));
        assert_eq!(parsed.abuse_reports, Some(4));
        assert_eq!(parsed.blacklists, Some(1));
        assert_eq!(parsed.ipqs_score, Some(82));
        assert_eq!(
            parsed.report_url.as_deref(),
            Some("https://cleanip.io/203.0.113.5")
        );
        assert!(parsed.flags_summary.contains("VPN: yes"));
        assert!(parsed.flags_summary.contains("IPQS fraud score: 82"));
        let finding = parsed.finding().unwrap();
        assert_eq!(finding.check, CHECK_ID);
        assert_eq!(finding.severity, Severity::Warning);
    }

    #[test]
    fn a_plus_passes_and_d_fails_without_calling_the_network() {
        let pass = parse_response(200, &sample(95, "A+"), Some("203.0.113.5"));
        assert_eq!(pass.status, CleanIpStatus::Pass);
        assert!(pass.finding().is_none());
        let fail = parse_response(200, &sample(30, "D"), Some("203.0.113.5"));
        assert_eq!(fail.status, CleanIpStatus::Fail);
        assert_eq!(fail.finding().unwrap().severity, Severity::Fatal);
        let f = parse_response(200, &sample(12, "F"), Some("203.0.113.5"));
        assert_eq!(f.status, CleanIpStatus::Fail);
    }

    #[test]
    fn missing_grade_uses_the_score_bands() {
        let body = r#"{"ok":true,"ip":"203.0.113.5","score":{"value":81}}"#;
        let parsed = parse_response(200, body, Some("203.0.113.5"));
        assert_eq!(parsed.status, CleanIpStatus::Pass);
        assert_eq!(parsed.grade.as_deref(), Some("A"));
        assert!(parsed.ipqs_score.is_none());
    }

    #[test]
    fn rate_limit_and_bad_key_are_unknown_not_fail() {
        let limited = parse_response(
            429,
            r#"{"ok":false,"code":"ip_quota_daily","error":"quota"}"#,
            Some("203.0.113.5"),
        );
        assert_eq!(limited.status, CleanIpStatus::Unknown);
        assert!(limited.finding().is_none());
        assert_eq!(
            limited.report_url.as_deref(),
            Some("https://cleanip.io/203.0.113.5")
        );
        let denied = parse_response(
            401,
            r#"{"ok":false,"code":"invalid_api_key"}"#,
            Some("198.51.100.8"),
        );
        assert_eq!(denied.status, CleanIpStatus::Unknown);
        let garbage = parse_response(200, "<html>nope</html>", Some("203.0.113.5"));
        assert_eq!(garbage.status, CleanIpStatus::Unknown);
    }

    #[test]
    fn a_mismatched_ip_is_not_scored() {
        let parsed = parse_response(200, &sample(95, "A+"), Some("198.51.100.9"));
        assert_eq!(parsed.status, CleanIpStatus::Unknown);
        assert_eq!(parsed.ip.as_deref(), Some("198.51.100.9"));
        assert!(parsed.score.is_none());
    }

    #[test]
    fn lookup_urls_and_routes_do_not_treat_a_tunnel_as_direct() {
        assert_eq!(
            lookup_url(Some("8.8.8.8")).as_deref(),
            Some("https://api.cleanip.io/api/v2/8.8.8.8?detail=full&lang=en")
        );
        assert_eq!(
            lookup_url(None).as_deref(),
            Some("https://api.cleanip.io/api/v2/me?detail=full&lang=en")
        );
        assert!(lookup_url(Some("not an ip")).is_none());
        assert_eq!(lookup_route(None), LookupRoute::Direct);
        assert_eq!(lookup_route(Some("socks5")), LookupRoute::Tunnel);
        assert_eq!(lookup_route(Some("http")), LookupRoute::Tunnel);
        assert_eq!(lookup_route(Some("wireguard")), LookupRoute::Unsupported);
        assert_ne!(lookup_route(Some("socks5")), LookupRoute::Direct);
    }

    #[test]
    fn unknown_without_an_ip_has_no_report_link() {
        let skipped = CleanIpAssessment::unknown(None, "no exit IP yet");
        assert_eq!(skipped.status, CleanIpStatus::Unknown);
        assert!(skipped.report_url.is_none());
        assert!(skipped.finding().is_none());
    }
}
