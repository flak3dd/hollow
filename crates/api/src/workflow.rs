//! Helpers for the agent Run view, guardrails, and profile context.
//!
//! Kept out of `agent.rs` so the loop file stays reviewable and so the later
//! merge with `agent-fixes` has a smaller conflict surface.

use crate::agent::Decision;
use hollow_cdp::{PageSnapshot, Ref};
use serde::{Deserialize, Serialize};

/// Per-task confirmation gates. Submit, payment and post default to asking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TaskGuardrails {
    /// Pause before submitting a form (including sign-in).
    #[serde(default = "default_true")]
    pub ask_before_submit: bool,
    /// Pause before a payment or checkout click.
    #[serde(default = "default_true")]
    pub ask_before_payment: bool,
    /// Pause before posting, publishing or sending.
    #[serde(default = "default_true")]
    pub ask_before_post: bool,
    /// Pause before navigating off the start site.
    #[serde(default)]
    pub ask_before_leave_site: bool,
    /// Pause before the agent marks the task done.
    #[serde(default)]
    pub ask_before_finish: bool,
}

fn default_true() -> bool {
    true
}

impl Default for TaskGuardrails {
    fn default() -> Self {
        Self {
            ask_before_submit: true,
            ask_before_payment: true,
            ask_before_post: true,
            ask_before_leave_site: false,
            ask_before_finish: false,
        }
    }
}

impl TaskGuardrails {
    /// Disables all optional confirmation pauses while preserving the unconditional
    /// `SensitiveRead` prompt-injection cookie/storage boundary.
    pub fn none() -> Self {
        Self {
            ask_before_submit: false,
            ask_before_payment: false,
            ask_before_post: false,
            ask_before_leave_site: false,
            ask_before_finish: false,
        }
    }

    pub fn requires(&self, risk: ActionRisk) -> bool {
        match risk {
            ActionRisk::None => false,
            ActionRisk::Submit => self.ask_before_submit,
            ActionRisk::Payment => self.ask_before_payment,
            ActionRisk::Post => self.ask_before_post,
            ActionRisk::LeaveSite => self.ask_before_leave_site,
            ActionRisk::Finish => self.ask_before_finish,
            // Not a preference: there is no setting that lets the agent read
            // session material unattended.
            ActionRisk::SensitiveRead => true,
        }
    }
}

/// How the final result should be shaped.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum OutputFormat {
    #[default]
    Text,
    Table,
    Json,
}

impl OutputFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Table => "table",
            Self::Json => "json",
        }
    }

    pub fn prompt_instruction(self, schema: Option<&serde_json::Value>) -> Option<String> {
        match self {
            Self::Text => None,
            Self::Table => Some(
                "When you finish, put the result in a markdown table (header row, then one row per item). Do not wrap it in a code fence."
                    .into(),
            ),
            Self::Json => {
                let schema_note = schema
                    .map(|s| format!(" Match this JSON schema: {s}"))
                    .unwrap_or_default();
                Some(format!(
                    "When you finish, return only a JSON object or array.{schema_note}"
                ))
            }
        }
    }
}

/// Non-secret facts about the profile, for the model's prompt.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileContext {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_country: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

impl ProfileContext {
    pub fn render(&self) -> String {
        let mut lines = vec!["PROFILE CONTEXT:".to_string()];
        if !self.name.trim().is_empty() {
            lines.push(format!("name: {}", self.name.trim()));
        }
        if let Some(c) = self
            .expected_country
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            lines.push(format!("expected exit country: {c}"));
        }
        if let Some(tz) = self
            .timezone
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            lines.push(format!("timezone: {tz}"));
        }
        if let Some(lang) = self
            .language
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            lines.push(format!("language: {lang}"));
        }
        lines.push(
            "If the task is to verify egress, geo, timezone or language, compare what the page shows against this context and report pass or fail.".into(),
        );
        lines.join("\n")
    }

    pub fn is_empty(&self) -> bool {
        self.name.trim().is_empty()
            && self
                .expected_country
                .as_deref()
                .is_none_or(|s| s.trim().is_empty())
            && self.timezone.as_deref().is_none_or(|s| s.trim().is_empty())
            && self.language.as_deref().is_none_or(|s| s.trim().is_empty())
    }
}

/// Kind of consequential action that may need an operator's approval.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActionRisk {
    None,
    Submit,
    Payment,
    Post,
    LeaveSite,
    Finish,
    /// Agent-run JavaScript that touches cookies, web storage, IndexedDB or
    /// the credentials APIs. Always needs a person, whatever the guardrails
    /// say: a page can ask the model to read them (prompt injection), and
    /// what comes back is session material.
    SensitiveRead,
}

impl ActionRisk {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Submit => "submit",
            Self::Payment => "payment",
            Self::Post => "post",
            Self::LeaveSite => "leave_site",
            Self::Finish => "finish",
            Self::SensitiveRead => "sensitive_read",
        }
    }

    pub fn gate_kind(self) -> String {
        format!("approval:{}", self.as_str())
    }
}

/// A pending 'Ask me before…' card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PendingApproval {
    pub risk: ActionRisk,
    /// Plain-language description of the exact action, e.g. `Click 'Place order' button`.
    pub label: String,
    /// Page URL at the moment of the ask.
    pub url: String,
}

/// Find a snapshot element by its ref id (`e7`).
pub fn resolve_ref<'a>(page: &'a PageSnapshot, id: &str) -> Option<&'a Ref> {
    page.elements.iter().find(|e| e.id == id)
}

/// A step title in plain words, resolving refs when a snapshot is available.
pub fn plain_label(decision: &Decision, page: Option<&PageSnapshot>) -> String {
    let phrase = |reference: &str| -> String {
        page.and_then(|p| resolve_ref(p, reference))
            .map(element_phrase)
            .unwrap_or_else(|| format!("element {reference}"))
    };
    match decision {
        Decision::Navigate { url, .. } => format!("Go to {}", preview(url, 160)),
        Decision::Click { reference, .. } => format!("Click {}", phrase(reference)),
        Decision::Fill { reference, .. } => format!("Fill {}", phrase(reference)),
        Decision::Press { reference, key, .. } => match reference {
            Some(r) => format!("Press {key} on {}", phrase(r)),
            None => format!("Press {key}"),
        },
        Decision::Select {
            reference, option, ..
        } => format!("Select '{}' on {}", preview(option, 60), phrase(reference)),
        Decision::Toggle { reference, .. } => format!("Toggle {}", phrase(reference)),
        Decision::Hover { reference, .. } => format!("Hover {}", phrase(reference)),
        Decision::Scroll {
            reference,
            dx,
            dy,
            edge,
            ..
        } => {
            if let Some(edge) = edge {
                format!("Scroll to {edge}")
            } else if let Some(r) = reference {
                format!("Scroll {} ({dx:.0},{dy:.0})", phrase(r))
            } else if *dy > 0.0 {
                "Scroll down".into()
            } else if *dy < 0.0 {
                "Scroll up".into()
            } else if *dx > 0.0 {
                "Scroll right".into()
            } else if *dx < 0.0 {
                "Scroll left".into()
            } else {
                "Scroll".into()
            }
        }
        Decision::Wait { kind, .. } => match kind.as_str() {
            "network_idle" => "Wait for the page to settle".into(),
            other => format!("Wait ({other})"),
        },
        Decision::SwitchTab { target_id, .. } => format!("Switch tab {target_id}"),
        Decision::NewTab { url, .. } => match url {
            Some(u) => format!("Open a new tab at {}", preview(u, 140)),
            None => "Open a new tab".into(),
        },
        Decision::CloseTab { target_id, .. } => format!("Close tab {target_id}"),
        Decision::UploadFile {
            reference, files, ..
        } => format!(
            "Upload {} file{} on {}",
            files.len(),
            if files.len() == 1 { "" } else { "s" },
            phrase(reference)
        ),
        Decision::HandleDialog { accept, .. } => {
            if *accept {
                "Accept the dialog".into()
            } else {
                "Dismiss the dialog".into()
            }
        }
        Decision::Extract { expression, .. } if touches_sensitive_storage(expression) => format!(
            "Run page JavaScript that reads cookies, storage or credentials: {}",
            preview(expression, 100)
        ),
        Decision::Extract { expression, .. } => format!("Extract {}", preview(expression, 100)),
        Decision::Read { reference, .. } => match reference {
            Some(r) => format!("Read {}", phrase(r)),
            None => "Read the page text".into(),
        },
        Decision::Screenshot { format, .. } => format!("Capture a {format} screenshot"),
        Decision::StageFills { .. }
        | Decision::UpdateWorkspace { .. }
        | Decision::InvokePlaybook { .. }
        | Decision::RequestAutofill { .. } => decision.brief_label(),
        Decision::RequestHuman { kind, .. } => format!("Needs you ({kind})"),
        Decision::Done { .. } => "Done".into(),
        Decision::Fail { reason } => format!("Fail: {}", preview(reason, 120)),
    }
}

fn element_phrase(r: &Ref) -> String {
    let role = role_word(&r.role, &r.tag);
    let name = r.name.trim();
    if name.is_empty() {
        format!("the {role}")
    } else {
        format!("'{name}' {role}")
    }
}

fn role_word(role: &str, tag: &str) -> String {
    match role {
        "button" => "button".into(),
        "link" => "link".into(),
        "textbox" | "searchbox" | "combobox" => "field".into(),
        "checkbox" => "checkbox".into(),
        "radio" => "radio button".into(),
        "menuitem" => "menu item".into(),
        "tab" => "tab".into(),
        "heading" => "heading".into(),
        "generic" if !tag.is_empty() => tag.to_string(),
        other => other.to_string(),
    }
}

fn preview(s: &str, max: usize) -> String {
    let collapsed: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for (i, ch) in collapsed.chars().enumerate() {
        if i >= max {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

/// Classify a decision as a submit, payment, post, or leave-site risk.
pub fn classify_risk(
    decision: &Decision,
    page: Option<&PageSnapshot>,
    start_host: Option<&str>,
) -> ActionRisk {
    match decision {
        Decision::Done { .. } => ActionRisk::Finish,
        Decision::Navigate { url, .. } => leave_or_none(url, start_host),
        Decision::NewTab { url: Some(url), .. } => leave_or_none(url, start_host),
        Decision::Click { reference, .. } | Decision::Toggle { reference, .. } => {
            classify_element_text(element_haystack(page, reference))
        }
        Decision::Press { reference, key, .. } => {
            let hay = reference
                .as_deref()
                .map(|r| element_haystack(page, r))
                .unwrap_or_default();
            let risk = classify_element_text(hay);
            if risk != ActionRisk::None {
                return risk;
            }
            if key.eq_ignore_ascii_case("enter") || key.eq_ignore_ascii_case("return") {
                enter_risk(page, reference.as_deref())
            } else {
                ActionRisk::None
            }
        }
        Decision::Select {
            reference, option, ..
        } => {
            let mut hay = element_haystack(page, reference);
            hay.push(' ');
            hay.push_str(option);
            classify_element_text(hay)
        }
        Decision::HandleDialog { accept: true, .. } => ActionRisk::Submit,
        Decision::Extract { expression, .. } if touches_sensitive_storage(expression) => {
            ActionRisk::SensitiveRead
        }
        _ => ActionRisk::None,
    }
}

/// Names that reach session or credential material from page JavaScript.
/// Matched after folding case and stripping quotes, brackets, dots, `+` and
/// whitespace, so `document['coo' + 'kie']` and `window["local"+"Storage"]`
/// are caught as well as the plain spellings.
const SENSITIVE_JS_NAMES: &[&str] = &[
    "cookie",
    "localstorage",
    "sessionstorage",
    "indexeddb",
    "credentials",
    "passwordcredential",
    "federatedcredential",
    "publickeycredential",
    "cookiestore",
    "webkitstorageinfo",
    "storagebuckets",
];

/// Ways to build code or names at run time, which would let an expression
/// spell a denied name without writing it. Matched on the folded text with
/// whitespace removed.
const DYNAMIC_JS_MARKERS: &[&str] = &[
    "eval(",
    "function(\"",
    "function('",
    "function(`",
    "newfunction",
    "constructor",
    "atob(",
    "fromcharcode",
    "fromcodepoint",
    "import(",
    "\\x",
    "\\u",
    "settimeout(\"",
    "settimeout('",
];

/// Whether an agent `extract` expression reads cookies, web storage,
/// IndexedDB or credentials, or builds code at run time in a way that could.
/// A denylist cannot prove JavaScript safe; it catches the direct and the
/// lightly obfuscated forms, and anything it flags waits for a person.
pub fn touches_sensitive_storage(expression: &str) -> bool {
    let lower = expression.to_lowercase();
    let squeezed: String = lower.chars().filter(|c| !c.is_whitespace()).collect();
    let folded: String = squeezed
        .chars()
        .filter(|c| {
            !matches!(
                c,
                '\'' | '"' | '`' | '[' | ']' | '.' | '+' | '(' | ')' | ',' | '?'
            )
        })
        .collect();
    SENSITIVE_JS_NAMES.iter().any(|n| folded.contains(n))
        || DYNAMIC_JS_MARKERS.iter().any(|m| squeezed.contains(m))
}

fn leave_or_none(url: &str, start_host: Option<&str>) -> ActionRisk {
    let Some(start) = start_host.map(str::trim).filter(|s| !s.is_empty()) else {
        return ActionRisk::None;
    };
    match (
        host_of(url),
        host_of(start).or_else(|| Some(start.to_ascii_lowercase())),
    ) {
        (Some(host), Some(allowed)) if !host_matches(&host, &allowed) => ActionRisk::LeaveSite,
        _ => ActionRisk::None,
    }
}

pub fn host_of(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let after_scheme = if let Some(rest) = raw.split_once("://") {
        rest.1
    } else {
        raw
    };
    let hostport = after_scheme.split('/').next().unwrap_or(after_scheme);
    let host = if let Some(rest) = hostport.strip_prefix('[') {
        rest.split(']').next()?.to_string()
    } else {
        hostport.split(':').next().unwrap_or(hostport).to_string()
    };
    let host = host.trim().trim_start_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

fn host_matches(host: &str, allowed: &str) -> bool {
    let host = host.trim_start_matches('.').to_ascii_lowercase();
    let allowed = host_of(allowed)
        .unwrap_or_else(|| allowed.trim().trim_start_matches('.').to_ascii_lowercase());
    host == allowed || host.ends_with(&format!(".{allowed}"))
}

/// Risk of pressing Enter where the target's own text did not already match.
///
/// Enter submits only the form its field belongs to, so a plain text box (a
/// todo input, a search field) is not a submit. It is one when the field
/// itself is a credential or payment field, or when the page has a control
/// that would take the Enter: a button that classifies as submit, payment or
/// post. The snapshot carries no form membership, so page context stands in
/// for it, and errs toward asking. Enter on a link or button only activates
/// that element, which was classified by its own text above.
fn enter_risk(page: Option<&PageSnapshot>, reference: Option<&str>) -> ActionRisk {
    let target = reference.and_then(|r| page.and_then(|p| resolve_ref(p, r)));
    if let Some(el) = target {
        let text_entry = matches!(
            el.role.to_ascii_lowercase().as_str(),
            "textbox" | "searchbox" | "combobox" | "spinbutton" | ""
        );
        if !text_entry {
            return ActionRisk::None;
        }
        let own = format!("{} {}", el.name, el.role).to_ascii_lowercase();
        if is_payment_field(&own) {
            return ActionRisk::Payment;
        }
        if is_credential_field(&own) {
            return ActionRisk::Submit;
        }
    }
    let Some(page) = page else {
        // No snapshot to judge by: keep the gate.
        return ActionRisk::Submit;
    };
    let mut worst = ActionRisk::None;
    let rank = |r: ActionRisk| match r {
        ActionRisk::Payment => 3,
        ActionRisk::Post => 2,
        ActionRisk::Submit => 1,
        _ => 0,
    };
    for el in &page.elements {
        if target.is_some_and(|t| t.id == el.id) {
            continue;
        }
        let hay = format!("{} {} {}", el.name, el.role, el.tag).to_ascii_lowercase();
        let own = format!("{} {}", el.name, el.role).to_ascii_lowercase();
        let r = if el.role.eq_ignore_ascii_case("button") {
            classify_element_text(hay)
        } else if is_payment_field(&own) {
            ActionRisk::Payment
        } else if is_credential_field(&own) {
            ActionRisk::Submit
        } else {
            ActionRisk::None
        };
        if rank(r) > rank(worst) {
            worst = r;
        }
    }
    worst
}

fn words(s: &str) -> Vec<&str> {
    s.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect()
}

fn is_credential_field(text: &str) -> bool {
    let w = words(text);
    w.iter().any(|x| {
        matches!(
            *x,
            "password" | "passwd" | "passcode" | "pin" | "otp" | "totp" | "2fa" | "mfa"
        )
    }) || text.contains("one-time")
        || text.contains("verification code")
        || text.contains("security code")
        || text.contains("authentication code")
}

fn is_payment_field(text: &str) -> bool {
    let w = words(text);
    w.iter()
        .any(|x| matches!(*x, "cvv" | "cvc" | "cvv2" | "iban" | "routing"))
        || text.contains("card number")
        || text.contains("credit card")
        || text.contains("debit card")
        || text.contains("expiry")
        || text.contains("expiration")
}

fn element_haystack(page: Option<&PageSnapshot>, reference: &str) -> String {
    let Some(el) = page.and_then(|p| resolve_ref(p, reference)) else {
        return String::new();
    };
    format!("{} {} {}", el.name, el.role, el.tag).to_ascii_lowercase()
}

fn classify_element_text(hay: String) -> ActionRisk {
    if hay.is_empty() {
        return ActionRisk::None;
    }
    if matches_any(
        &hay,
        &[
            "place order",
            "complete purchase",
            "complete payment",
            "buy now",
            "pay now",
            "checkout",
            "add a card",
            "purchase",
            "pay ",
        ],
    ) {
        return ActionRisk::Payment;
    }
    if matches_any(
        &hay,
        &[
            "send message",
            "send email",
            "send tweet",
            "tweet",
            "publish",
            "post ",
            "share post",
        ],
    ) || hay == "post"
        || hay.starts_with("post ")
        || hay.ends_with(" post")
        || hay.contains(" post ")
        || hay.contains("send") && (hay.contains("message") || hay.contains("email"))
    {
        return ActionRisk::Post;
    }
    if matches_any(
        &hay,
        &[
            "submit",
            "sign in",
            "sign-in",
            "log in",
            "log-in",
            "login",
            "sign up",
            "sign-up",
            "register",
            "create account",
        ],
    ) {
        return ActionRisk::Submit;
    }
    ActionRisk::None
}

fn matches_any(hay: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| hay.contains(n))
}

/// Loopback or obviously local start URLs stay on instant input.
pub fn is_loopback_url(url: Option<&str>) -> bool {
    let Some(raw) = url.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let Some(host) = host_of(raw) else {
        return matches!(
            raw.to_ascii_lowercase().as_str(),
            "localhost" | "127.0.0.1" | "::1"
        );
    };
    matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1" | "0.0.0.0")
        || host.ends_with(".localhost")
        || host.starts_with("127.")
}

/// Auto input realism: natural typing on real sites, instant on loopback
/// (or when no start URL is known).
pub fn default_input_realism(url: Option<&str>) -> crate::sessions::InputRealismMode {
    if is_loopback_url(url) {
        crate::sessions::InputRealismMode::Instant
    } else if url.map(str::trim).is_some_and(|s| !s.is_empty()) {
        crate::sessions::InputRealismMode::NaturalSeeded
    } else {
        // No start URL: the page might already be a real site, so prefer natural.
        crate::sessions::InputRealismMode::NaturalSeeded
    }
}

/// A grouped failure the UI can attach one recovery action to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FailureClass {
    ModelOffline,
    Timeout,
    StepLimit,
    BrowserClosed,
    Challenge,
    ProxyAuth,
    Other,
}

impl FailureClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ModelOffline => "model_offline",
            Self::Timeout => "timeout",
            Self::StepLimit => "step_limit",
            Self::BrowserClosed => "browser_closed",
            Self::Challenge => "challenge",
            Self::ProxyAuth => "proxy_auth",
            Self::Other => "other",
        }
    }

    pub fn classify(error: &str) -> Self {
        let lower = error.to_ascii_lowercase();
        if lower.contains("step budget")
            || lower.contains("step limit")
            || lower.contains("exhausted before the task")
        {
            return Self::StepLimit;
        }
        if lower.contains("browser has been closed")
            || lower.contains("browser closed")
            || lower.contains("chrome has been closed")
            || lower.contains("could not attach to the browser")
            || lower.contains("could not reach the browser")
            || lower.contains("could not start the profile's browser")
            || lower.contains("target closed")
            || lower.contains("session closed")
            || lower.contains("websocket closed")
        {
            return Self::BrowserClosed;
        }
        if lower.contains("could not reach")
            || lower.contains("no llm model")
            || lower.contains("model not configured")
            || lower.contains("connection refused")
            || lower.contains("error sending request")
            || (lower.contains("model")
                && (lower.contains("offline")
                    || lower.contains("unreachable")
                    || lower.contains("timed out")
                    || lower.contains("timeout")))
        {
            return Self::ModelOffline;
        }
        if lower.contains("timed out") || lower.contains("timeout") {
            return Self::Timeout;
        }
        if lower.contains("captcha")
            || lower.contains("challenge")
            || lower.contains("turnstile")
            || lower.contains("hcaptcha")
        {
            return Self::Challenge;
        }
        if lower.contains("proxy")
            && (lower.contains("auth")
                || lower.contains("407")
                || lower.contains("password")
                || lower.contains("credentials")
                || lower.contains("rejected its stored"))
        {
            return Self::ProxyAuth;
        }
        Self::Other
    }

    pub fn message(self, raw: &str) -> String {
        match self {
            Self::ModelOffline => {
                "The model endpoint did not answer. Test it or switch to another model.".into()
            }
            Self::Timeout => "The task timed out before it finished.".into(),
            Self::StepLimit => {
                "The step limit was reached before the task finished. You can continue for more steps.".into()
            }
            Self::BrowserClosed => {
                "The browser closed while the task was running. Relaunch the profile and retry.".into()
            }
            Self::Challenge => {
                "The page asked for a check that the agent cannot complete. Open the window to continue.".into()
            }
            Self::ProxyAuth => {
                "The proxy rejected the stored credentials. Re-enter the password and retry.".into()
            }
            Self::Other => raw.to_string(),
        }
    }
}

/// Accumulated token usage for a task, when the provider reported it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TokenUsage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
}

impl TokenUsage {
    pub fn add(&mut self, other: &TokenUsage) {
        self.prompt_tokens += other.prompt_tokens;
        self.completion_tokens += other.completion_tokens;
        self.total_tokens += other.total_tokens;
    }

    pub fn from_json(value: &serde_json::Value) -> Option<Self> {
        let usage = value.get("usage")?;
        let prompt = usage
            .get("prompt_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let completion = usage
            .get("completion_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let total = usage
            .get("total_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(prompt + completion);
        if prompt == 0 && completion == 0 && total == 0 {
            return None;
        }
        Some(Self {
            prompt_tokens: prompt,
            completion_tokens: completion,
            total_tokens: total,
        })
    }
}

/// Built-in recipes used to seed an empty recipe store (and as MCP fallbacks).
pub fn builtin_recipes() -> Vec<(&'static str, &'static str, &'static str)> {
    // name, prompt, variables (comma-separated)
    vec![
        (
            "Audit fingerprint",
            "Open https://amiunique.org/fingerprint and summarize the reported browser platform, user agent, timezone, and WebGL renderer.",
            "",
        ),
        (
            "Verify egress IP",
            "Open https://ipinfo.io/json and report the observed IP address, country, region, and ASN. Compare the country and (if shown) timezone against the profile context and report pass or fail.",
            "",
        ),
        (
            "Summarize page",
            "Summarize the main content and key takeaways of the active page.",
            "",
        ),
        (
            "Extract links",
            "List the top navigation and content links on the active page with their titles and URLs.",
            "",
        ),
    ]
}

/// Replace `{{name}}` placeholders in a recipe prompt.
pub fn expand_recipe(prompt: &str, vars: &[(String, String)]) -> String {
    let mut out = prompt.to_string();
    for (k, v) in vars {
        let needle = format!("{{{{{k}}}}}");
        out = out.replace(&needle, v);
    }
    out
}

/// Extract `{{identifier}}` names from a recipe prompt, in order of first appearance.
pub fn recipe_variables(prompt: &str) -> Vec<String> {
    let mut names = Vec::new();
    let bytes = prompt.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'{' && bytes[i + 1] == b'{' {
            if let Some(end) = prompt[i + 2..].find("}}") {
                let name = prompt[i + 2..i + 2 + end].trim();
                if !name.is_empty() && !names.iter().any(|n| n == name) {
                    names.push(name.to_string());
                }
                i += 2 + end + 2;
                continue;
            }
        }
        i += 1;
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use hollow_cdp::Ref;

    fn extract(expression: &str) -> Decision {
        Decision::Extract {
            expression: expression.into(),
            thought: None,
        }
    }

    #[test]
    fn extracts_that_touch_session_or_credential_material_are_sensitive() {
        for e in [
            "document.cookie",
            "document . cookie",
            "document['coo' + 'kie']",
            "window[\"local\"+\"Storage\"].getItem('token')",
            "localStorage.getItem('a')",
            "JSON.stringify(sessionStorage)",
            "indexedDB.databases()",
            "navigator.credentials.get({password: true})",
            "new PasswordCredential(document.forms[0])",
            "cookieStore.getAll()",
            "eval(atob('ZG9jdW1lbnQuY29va2ll'))",
            "Function('return this')()",
            "[].constructor.constructor('return 1')()",
            "document[String.fromCharCode(99,111,111,107,105,101)]",
            "document['\\x63ookie']",
        ] {
            assert!(touches_sensitive_storage(e), "{e}");
            assert_eq!(
                classify_risk(&extract(e), None, None),
                ActionRisk::SensitiveRead,
                "{e}"
            );
        }
    }

    #[test]
    fn ordinary_page_reading_extracts_are_not_sensitive() {
        for e in [
            "document.title",
            "document.querySelectorAll('article.product_pod').length",
            "[...document.querySelectorAll('.price_color')].map(e => e.textContent).join(', ')",
            "document.body.innerText.slice(0, 2000)",
            "Array.from(document.querySelectorAll('h3 a'), function (a) { return a.title; })",
            "document.querySelector('#echo').value",
        ] {
            assert!(!touches_sensitive_storage(e), "{e}");
            assert_eq!(
                classify_risk(&extract(e), None, None),
                ActionRisk::None,
                "{e}"
            );
        }
    }

    #[test]
    fn a_sensitive_read_needs_a_person_even_with_every_guardrail_off() {
        let off = TaskGuardrails {
            ask_before_submit: false,
            ask_before_payment: false,
            ask_before_post: false,
            ask_before_leave_site: false,
            ask_before_finish: false,
        };
        assert!(off.requires(ActionRisk::SensitiveRead));
        assert!(!off.requires(ActionRisk::Submit));
        assert_eq!(
            ActionRisk::SensitiveRead.gate_kind(),
            "approval:sensitive_read"
        );
        let label = plain_label(&extract("document.cookie"), None);
        assert!(label.contains("cookies, storage or credentials"), "{label}");
    }

    fn button(id: &str, name: &str) -> Ref {
        Ref {
            id: id.into(),
            role: "button".into(),
            name: name.into(),
            tag: "button".into(),
            dom_id: None,
            classes: Vec::new(),
            input_type: None,
            value: None,
            sensitive: None,
            checked: None,
            disabled: None,
            expanded: None,
            selected: None,
            in_viewport: true,
        }
    }

    fn page_with(elements: Vec<Ref>) -> PageSnapshot {
        PageSnapshot {
            url: "https://shop.example/checkout".into(),
            title: "Checkout".into(),
            text: String::new(),
            elements,
            truncated: false,
            omitted_elements: 0,
            omitted_text: 0,
            dialog: None,
        }
    }

    fn click(reference: &str) -> Decision {
        Decision::Click {
            reference: reference.into(),
            thought: None,
        }
    }

    #[test]
    fn plain_label_resolves_a_named_button() {
        let page = page_with(vec![button("e7", "Sign in")]);
        let label = plain_label(&click("e7"), Some(&page));
        assert_eq!(label, "Click 'Sign in' button");
    }

    #[test]
    fn plain_label_falls_back_to_the_ref() {
        let label = plain_label(&click("e7"), None);
        assert_eq!(label, "Click element e7");
    }

    #[test]
    fn payment_and_submit_and_post_are_classified() {
        let page = page_with(vec![
            button("e1", "Place order"),
            button("e2", "Sign in"),
            button("e3", "Send message"),
        ]);
        assert_eq!(
            classify_risk(&click("e1"), Some(&page), None),
            ActionRisk::Payment
        );
        assert_eq!(
            classify_risk(&click("e2"), Some(&page), None),
            ActionRisk::Submit
        );
        assert_eq!(
            classify_risk(&click("e3"), Some(&page), None),
            ActionRisk::Post
        );
        let nav = Decision::Navigate {
            url: "https://evil.example/".into(),
            thought: None,
        };
        assert_eq!(
            classify_risk(&nav, Some(&page), Some("shop.example")),
            ActionRisk::LeaveSite
        );
        assert_eq!(
            classify_risk(&nav, Some(&page), Some("evil.example")),
            ActionRisk::None
        );
    }

    fn textbox(id: &str, name: &str) -> Ref {
        Ref {
            role: "textbox".into(),
            tag: "input".into(),
            ..button(id, name)
        }
    }

    fn press(reference: Option<&str>, key: &str) -> Decision {
        Decision::Press {
            reference: reference.map(str::to_string),
            key: key.into(),
            ctrl: false,
            alt: false,
            shift: false,
            meta: false,
            thought: None,
        }
    }

    fn enter(reference: Option<&str>) -> Decision {
        press(reference, "Enter")
    }

    /// Regression (stress A01): Enter in a todo box was classed as a submit and
    /// stopped the task at an approval gate.
    #[test]
    fn enter_in_a_plain_text_box_is_not_a_submit() {
        let page = page_with(vec![
            textbox("e1", "What needs to be done?"),
            Ref {
                role: "link".into(),
                tag: "a".into(),
                ..button("e2", "real TodoMVC app.")
            },
        ]);
        assert_eq!(
            classify_risk(&enter(Some("e1")), Some(&page), None),
            ActionRisk::None
        );
        // Enter on a link just follows it; the link's own text decides.
        assert_eq!(
            classify_risk(&enter(Some("e2")), Some(&page), None),
            ActionRisk::None
        );
        // A search box with a harmless Search button is still not a gate.
        let search = page_with(vec![textbox("e1", "Search"), button("e2", "Search")]);
        assert_eq!(
            classify_risk(&enter(Some("e1")), Some(&search), None),
            ActionRisk::None
        );
    }

    #[test]
    fn enter_in_a_credential_field_is_still_a_submit() {
        let page = page_with(vec![textbox("e1", "Password")]);
        assert_eq!(
            classify_risk(&enter(Some("e1")), Some(&page), None),
            ActionRisk::Submit
        );
        let otp = page_with(vec![textbox("e1", "One-time code")]);
        assert_eq!(
            classify_risk(&enter(Some("e1")), Some(&otp), None),
            ActionRisk::Submit
        );
    }

    #[test]
    fn enter_in_a_payment_field_is_still_gated_as_payment() {
        let page = page_with(vec![textbox("e1", "Card number")]);
        assert_eq!(
            classify_risk(&enter(Some("e1")), Some(&page), None),
            ActionRisk::Payment
        );
    }

    #[test]
    fn enter_in_a_form_with_a_submit_control_is_gated() {
        // A username box beside a password field and a Log in button.
        let login = page_with(vec![
            textbox("e1", "Username"),
            textbox("e2", "Password"),
            button("e3", "Log in"),
        ]);
        assert_eq!(
            classify_risk(&enter(Some("e1")), Some(&login), None),
            ActionRisk::Submit
        );
        // A message box next to a Send message button posts on Enter.
        let composer = page_with(vec![textbox("e1", "Message"), button("e2", "Send message")]);
        assert_eq!(
            classify_risk(&enter(Some("e1")), Some(&composer), None),
            ActionRisk::Post
        );
        // Payment outranks submit when both are on the page.
        let checkout = page_with(vec![
            textbox("e1", "Name"),
            button("e2", "Submit"),
            button("e3", "Place order"),
        ]);
        assert_eq!(
            classify_risk(&enter(Some("e1")), Some(&checkout), None),
            ActionRisk::Payment
        );
    }

    #[test]
    fn enter_with_no_target_follows_the_page_and_defaults_to_asking_without_one() {
        let todo = page_with(vec![textbox("e1", "What needs to be done?")]);
        assert_eq!(
            classify_risk(&enter(None), Some(&todo), None),
            ActionRisk::None
        );
        let login = page_with(vec![textbox("e1", "Password"), button("e2", "Sign in")]);
        assert_eq!(
            classify_risk(&enter(None), Some(&login), None),
            ActionRisk::Submit
        );
        // No snapshot at all: keep the gate.
        assert_eq!(classify_risk(&enter(None), None, None), ActionRisk::Submit);
        // Other keys are never gated.
        let tab = press(None, "Tab");
        assert_eq!(classify_risk(&tab, Some(&login), None), ActionRisk::None);
    }

    #[test]
    fn guardrails_ask_by_default_for_submit_payment_and_post() {
        let g = TaskGuardrails::default();
        assert!(g.requires(ActionRisk::Submit));
        assert!(g.requires(ActionRisk::Payment));
        assert!(g.requires(ActionRisk::Post));
        assert!(!g.requires(ActionRisk::LeaveSite));
        assert!(!g.requires(ActionRisk::None));
    }

    #[test]
    fn loopback_urls_are_detected() {
        assert!(is_loopback_url(Some("http://127.0.0.1:3000/")));
        assert!(is_loopback_url(Some("http://localhost/login")));
        assert!(!is_loopback_url(Some("https://example.com")));
        assert!(!is_loopback_url(None));
        assert_eq!(
            default_input_realism(Some("https://example.com")),
            crate::sessions::InputRealismMode::NaturalSeeded
        );
        assert_eq!(
            default_input_realism(Some("http://127.0.0.1/")),
            crate::sessions::InputRealismMode::Instant
        );
    }

    #[test]
    fn failure_class_maps_step_limit_and_model() {
        assert_eq!(
            FailureClass::classify("the step budget of 24 was exhausted before the task completed"),
            FailureClass::StepLimit
        );
        assert_eq!(
            FailureClass::classify(
                "could not reach http://127.0.0.1:11434/chat/completions: error sending request"
            ),
            FailureClass::ModelOffline
        );
        assert_eq!(
            FailureClass::classify("the proxy rejected its stored password"),
            FailureClass::ProxyAuth
        );
    }

    #[test]
    fn profile_context_renders_without_secrets() {
        let ctx = ProfileContext {
            name: "Berlin Research".into(),
            expected_country: Some("DE".into()),
            timezone: Some("Europe/Berlin".into()),
            language: Some("de-DE".into()),
        };
        let text = ctx.render();
        assert!(text.contains("name: Berlin Research"));
        assert!(text.contains("expected exit country: DE"));
        assert!(text.contains("timezone: Europe/Berlin"));
        assert!(!text.to_ascii_lowercase().contains("password"));
        assert!(!text.contains("secret"));
    }

    #[test]
    fn recipe_variables_and_expansion() {
        let prompt = "Open {{url}} and search for {{query}} (again {{url}})";
        assert_eq!(
            recipe_variables(prompt),
            vec!["url".to_string(), "query".to_string()]
        );
        let out = expand_recipe(
            prompt,
            &[
                ("url".into(), "https://example.com".into()),
                ("query".into(), "widgets".into()),
            ],
        );
        assert_eq!(
            out,
            "Open https://example.com and search for widgets (again https://example.com)"
        );
    }

    #[test]
    fn usage_parses_from_provider_json() {
        let v = serde_json::json!({"usage":{"prompt_tokens":10,"completion_tokens":4,"total_tokens":14}});
        let u = TokenUsage::from_json(&v).unwrap();
        assert_eq!(u.total_tokens, 14);
        assert!(TokenUsage::from_json(&serde_json::json!({})).is_none());
    }
}
