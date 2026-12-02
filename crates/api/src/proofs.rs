//! External Completion Proof Adapters, Risk-Tiered Closure Policies, and
//! Non-Bypass Challenge / Human-Gate Detection (`Pillar 3` & `Pillar 5`).

use hollow_cdp::{get_all_cookies, CdpClient, Locator, PageSnapshot};
use serde::{Deserialize, Serialize};

/// Risk-stratified closure tier (`reliable-autonomy` §2).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ClosureTier {
    /// Machine-provable completion transitions directly to `done`.
    #[default]
    Auto,
    /// Machine-provable completion emits an operator digest notification.
    Skim,
    /// Requires explicit operator confirmation (`POST /tasks/{id}/resume`) before
    /// consequential steps or final closure.
    HumanGate,
}

impl ClosureTier {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Skim => "skim",
            Self::HumanGate => "human_gate",
        }
    }
}

/// Timeout behavior when a task sits in `awaiting_human` (`Decision A3`).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum HumanTimeoutPolicy {
    /// Default (`Decision A3`): release the automation lease while leaving the
    /// live browser window open so an active 2FA/session is never killed.
    #[default]
    DetachKeepBrowser,
    /// Stop the browser when the human-gate lease expires.
    StopBrowser,
}

/// Metadata attached to a task paused in `awaiting_human`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct HumanGateView {
    /// `"challenge"`, `"two_factor"`, `"consequential_action"`, or `"agent_requested"`.
    pub kind: String,
    pub reason: String,
    pub observed_url: String,
    pub triggered_at: String,
    pub lease_expires_at: String,
    pub timeout_policy: HumanTimeoutPolicy,
}

/// Declarative world-truth assertions evaluated before `verifying -> done`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProofSpec {
    /// Active browser URL matches a glob pattern (e.g. `"https://*/dashboard*"`).
    UrlMatches { pattern: String },
    /// Document title contains substring (case-insensitive).
    TitleContains { substring: String },
    /// Visible page `innerText` contains substring.
    PageTextContains { substring: String },
    /// Visible page `innerText` does NOT contain substring (e.g. `"Invalid password"`).
    PageTextExcludes { substring: String },
    /// Locator resolves to an element in the live DOM.
    SelectorPresent { selector: String },
    /// Locator does NOT resolve to any element in the live DOM (e.g. `".error-toast"`).
    SelectorAbsent { selector: String },
    /// Cookie with `name` (and optional `domain_suffix`) exists in the browser jar.
    CookiePresent {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        domain_suffix: Option<String>,
    },
    /// Task `result` string parses as valid JSON (and optionally contains top-level `required_keys`).
    ResultJson {
        #[serde(default)]
        required_keys: Vec<String>,
    },
}

impl ProofSpec {
    /// Human-readable completion requirement injected upfront into the agent prompt
    /// so the model can satisfy proofs (especially `result_json` keys) on its first `done`.
    pub fn prompt_requirement(&self) -> String {
        match self {
            ProofSpec::UrlMatches { pattern } => {
                format!("Active URL must match pattern {pattern:?}")
            }
            ProofSpec::TitleContains { substring } => {
                format!("Document title must contain {substring:?}")
            }
            ProofSpec::PageTextContains { substring } => {
                format!("Visible page text must contain {substring:?}")
            }
            ProofSpec::PageTextExcludes { substring } => {
                format!("Visible page text must NOT contain {substring:?}")
            }
            ProofSpec::SelectorPresent { selector } => {
                format!("CSS selector {selector:?} must exist on the page")
            }
            ProofSpec::SelectorAbsent { selector } => {
                format!("CSS selector {selector:?} must NOT exist on the page")
            }
            ProofSpec::CookiePresent {
                name,
                domain_suffix,
            } => match domain_suffix.as_deref() {
                Some(suffix) if !suffix.trim().is_empty() => {
                    format!("Cookie {name:?} (domain {suffix:?}) must be present")
                }
                _ => format!("Cookie {name:?} must be present"),
            },
            ProofSpec::ResultJson { required_keys } => {
                if required_keys.is_empty() {
                    "Final `done.result` MUST be a valid JSON object".to_string()
                } else {
                    format!(
                        "Final `done.result` MUST be valid JSON with top-level keys: {}",
                        required_keys.join(", ")
                    )
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ProofResult {
    pub spec: ProofSpec,
    pub passed: bool,
    pub detail: String,
}

/// Evaluates a list of [`ProofSpec`]s against a live [`CdpClient`] and candidate `result`.
pub async fn evaluate_proofs_live(
    client: &CdpClient,
    proofs: &[ProofSpec],
    candidate_result: Option<&str>,
) -> Vec<ProofResult> {
    let mut out = Vec::with_capacity(proofs.len());
    let url = client.current_url().await.unwrap_or_default();
    let title = client.current_title().await.unwrap_or_default();

    for spec in proofs {
        let res = match spec {
            ProofSpec::UrlMatches { pattern } => {
                let ok = hollow_cdp::network::glob_match(pattern, &url);
                ProofResult {
                    spec: spec.clone(),
                    passed: ok,
                    detail: if ok {
                        format!("url {url:?} matched {pattern:?}")
                    } else {
                        format!("url {url:?} did not match {pattern:?}")
                    },
                }
            }
            ProofSpec::TitleContains { substring } => {
                let ok = title
                    .to_ascii_lowercase()
                    .contains(&substring.to_ascii_lowercase());
                ProofResult {
                    spec: spec.clone(),
                    passed: ok,
                    detail: if ok {
                        format!("title {title:?} contains {substring:?}")
                    } else {
                        format!("title {title:?} missing {substring:?}")
                    },
                }
            }
            ProofSpec::PageTextContains { substring } => {
                let ok = client.page_contains_text(substring).await.unwrap_or(false);
                ProofResult {
                    spec: spec.clone(),
                    passed: ok,
                    detail: if ok {
                        format!("page text contains {substring:?}")
                    } else {
                        format!("page text missing {substring:?}")
                    },
                }
            }
            ProofSpec::PageTextExcludes { substring } => {
                let present = client.page_contains_text(substring).await.unwrap_or(false);
                ProofResult {
                    spec: spec.clone(),
                    passed: !present,
                    detail: if !present {
                        format!("page text excludes {substring:?}")
                    } else {
                        format!("forbidden text {substring:?} is visible on page")
                    },
                }
            }
            ProofSpec::SelectorPresent { selector } => {
                let ok = client.resolve(&Locator::new(selector)).await.is_ok();
                ProofResult {
                    spec: spec.clone(),
                    passed: ok,
                    detail: if ok {
                        format!("selector {selector:?} resolved")
                    } else {
                        format!("selector {selector:?} not found")
                    },
                }
            }
            ProofSpec::SelectorAbsent { selector } => {
                let present = client.resolve(&Locator::new(selector)).await.is_ok();
                ProofResult {
                    spec: spec.clone(),
                    passed: !present,
                    detail: if !present {
                        format!("selector {selector:?} confirmed absent")
                    } else {
                        format!("forbidden selector {selector:?} is present")
                    },
                }
            }
            ProofSpec::CookiePresent {
                name,
                domain_suffix,
            } => {
                let cookies = get_all_cookies(client).await.unwrap_or_default();
                let ok = cookies.iter().any(|c| {
                    c.name == *name
                        && domain_suffix.as_deref().is_none_or(|suf| {
                            let d = c.domain.trim_start_matches('.').to_ascii_lowercase();
                            let s = suf.trim_start_matches('.').to_ascii_lowercase();
                            d == s || d.ends_with(&format!(".{s}"))
                        })
                });
                ProofResult {
                    spec: spec.clone(),
                    passed: ok,
                    detail: if ok {
                        format!("cookie {name:?} present in jar")
                    } else {
                        format!("cookie {name:?} missing from jar")
                    },
                }
            }
            ProofSpec::ResultJson { required_keys } => {
                evaluate_json_proof(spec, candidate_result, required_keys)
            }
        };
        out.push(res);
    }
    out
}

/// Evaluates snapshot-only proofs in unit tests where no live `CdpClient` is attached.
pub fn evaluate_proofs_snapshot(
    page: &PageSnapshot,
    proofs: &[ProofSpec],
    candidate_result: Option<&str>,
) -> Vec<ProofResult> {
    proofs
        .iter()
        .map(|spec| match spec {
            ProofSpec::UrlMatches { pattern } => {
                let ok = hollow_cdp::network::glob_match(pattern, &page.url);
                ProofResult {
                    spec: spec.clone(),
                    passed: ok,
                    detail: format!("url {:?} vs {:?}", page.url, pattern),
                }
            }
            ProofSpec::TitleContains { substring } => {
                let ok = page
                    .title
                    .to_ascii_lowercase()
                    .contains(&substring.to_ascii_lowercase());
                ProofResult {
                    spec: spec.clone(),
                    passed: ok,
                    detail: format!("title {:?} vs {:?}", page.title, substring),
                }
            }
            ProofSpec::PageTextContains { substring } => {
                let ok = page.text.contains(substring);
                ProofResult {
                    spec: spec.clone(),
                    passed: ok,
                    detail: format!("text check for {substring:?}: {ok}"),
                }
            }
            ProofSpec::PageTextExcludes { substring } => {
                let ok = !page.text.contains(substring);
                ProofResult {
                    spec: spec.clone(),
                    passed: ok,
                    detail: format!("text exclusion check for {substring:?}: {ok}"),
                }
            }
            ProofSpec::ResultJson { required_keys } => {
                evaluate_json_proof(spec, candidate_result, required_keys)
            }
            other => ProofResult {
                spec: other.clone(),
                passed: true,
                detail: "skipped live-only proof on synthetic driver".into(),
            },
        })
        .collect()
}

fn evaluate_json_proof(
    spec: &ProofSpec,
    candidate_result: Option<&str>,
    required_keys: &[String],
) -> ProofResult {
    let raw = candidate_result.unwrap_or("").trim();
    match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(val) => {
            if required_keys.is_empty() {
                ProofResult {
                    spec: spec.clone(),
                    passed: true,
                    detail: "result is valid JSON".into(),
                }
            } else if let Some(obj) = val.as_object() {
                let missing: Vec<&str> = required_keys
                    .iter()
                    .filter(|k| !obj.contains_key(*k))
                    .map(String::as_str)
                    .collect();
                if missing.is_empty() {
                    ProofResult {
                        spec: spec.clone(),
                        passed: true,
                        detail: "result JSON contains all required keys".into(),
                    }
                } else {
                    ProofResult {
                        spec: spec.clone(),
                        passed: false,
                        detail: format!(
                            "result JSON missing required keys: {}",
                            missing.join(", ")
                        ),
                    }
                }
            } else {
                ProofResult {
                    spec: spec.clone(),
                    passed: false,
                    detail: "result JSON is not an object".into(),
                }
            }
        }
        Err(e) => ProofResult {
            spec: spec.clone(),
            passed: false,
            detail: format!("result is not valid JSON: {e}"),
        },
    }
}

/// Deterministic detector for anti-bot interstitials / human-verification gates.
///
/// Hollow NEVER attempts to solve, click through, or bypass CAPTCHAs or
/// human-verification challenges; detecting one immediately pauses the task into
/// `awaiting_human` so the human operator can inspect or complete it directly
/// in the profile window.
pub fn detect_challenge_gate(page: &PageSnapshot) -> Option<(String, String)> {
    let title_lower = page.title.to_ascii_lowercase();
    let text_lower = page.text.to_ascii_lowercase();

    let is_challenge_interstitial = title_lower == "just a moment..."
        || title_lower.contains("attention required! | cloudflare")
        || (text_lower.contains("verify you are human")
            && (text_lower.contains("cloudflare")
                || text_lower.contains("ray id")
                || text_lower.contains("turnstile")
                || text_lower.contains("security check")))
        || page.elements.iter().any(|e| {
            let n = e.name.to_ascii_lowercase();
            n.contains("cf-turnstile")
                || n.contains("hcaptcha")
                || n.contains("recaptcha challenge")
                || n == "i am human"
        });

    if is_challenge_interstitial {
        return Some((
            "challenge".to_string(),
            "Human verification challenge detected on page; automation paused for direct operator review in the profile window.".to_string(),
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turnstile_interstitial_triggers_immediate_human_gate() {
        let snap = PageSnapshot {
            url: "https://protected.example.com/".into(),
            title: "Just a moment...".into(),
            text: "Verify you are human by completing the action below. Ray ID: 1234".into(),
            elements: vec![],
            truncated: false,
            omitted_elements: 0,
            omitted_text: 0,
            dialog: None,
        };
        let (kind, reason) = detect_challenge_gate(&snap).expect("should detect challenge");
        assert_eq!(kind, "challenge");
        assert!(reason.contains("paused"));
    }

    #[test]
    fn result_json_proof_checks_keys() {
        let spec = ProofSpec::ResultJson {
            required_keys: vec!["ip".into(), "country".into()],
        };
        let pass = evaluate_json_proof(
            &spec,
            Some(r#"{"ip":"1.2.3.4","country":"AU"}"#),
            &["ip".into(), "country".into()],
        );
        assert!(pass.passed);
        let fail = evaluate_json_proof(
            &spec,
            Some(r#"{"ip":"1.2.3.4"}"#),
            &["ip".into(), "country".into()],
        );
        assert!(!fail.passed);
        assert!(fail.detail.contains("country"));
    }
}
