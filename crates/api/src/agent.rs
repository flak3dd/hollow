//! Agentic browser automation: a task in words, a browser driven to finish it.
//!
//! # What this module is
//!
//! Everything else in Hollow is a thing a *person* does to a browser: launch
//! it, theme it, check it. This is the thing a *model* does: read a page,
//! choose one action, see the result, repeat, until the task is done. The loop
//! is the whole feature - there is no planner, no graph, no orchestration
//! language. A page state goes in, one action comes out, the action happens,
//! and the next page state goes in.
//!
//! The pieces it is built from all already existed, which is why this module
//! is mostly assembly:
//!
//! * [`hollow_cdp`]'s observation - a bounded [`PageSnapshot`] with opaque
//!   element refs - is exactly the "describe a page to something that was not
//!   written by the same team" primitive an agent needs. The model never
//!   writes selectors and never writes the extraction script; it picks among
//!   refs the engine itself vouched for.
//! * [`hollow_cdp`]'s `click_ref`/`fill_ref` act through those refs with the
//!   engine's own hit-testing, so an overlay swallowing a click is a reported
//!   error rather than a silent "success".
//! * The launcher starts the profile's browser if it is not already up, so
//!   "run a task on this profile" is one call whether the browser is running
//!   or not.
//!
//! # What the model is allowed to do
//!
//! The action space is closed and small on purpose. `navigate`, `click`,
//! `fill`, `extract` (a JavaScript expression, evaluated in the page), and the
//! two terminal answers, `done` and `fail`. A closed space is auditable:
//! every step a task took is one of six things, recorded with its outcome, so
//! the step list a caller reads *is* what the model did - there is no
//! unrecorded capability a prompt could talk it into.
//!
//! # The loop's own bounds
//!
//! A model driving a browser is an unbounded loop unless something stops it, so
//! three bounds apply and all of them end the task rather than silently
//! trimming it:
//!
//! * a **step budget** - one page, one action, per step, capped.
//! * a **timeout per model call** - a wedged provider fails the task rather
//!   than parking it forever.
//! * **cancellation** - the registry records every live task, and a cancel
//!   lands between steps, so a task a user regrets is a task that stops.
//!
//! # Credentials
//!
//! The model provider's key is a credential like any other: it is stored in
//! `agent.json` in the data root with mode `0600`, or supplied through
//! `HOLLOW_AGENT_API_KEY` for scripted runs. Users may save several named
//! local endpoints (base URL + model + optional key) and pick which one is
//! active; env overrides still win for a single run. Keys are written through
//! the config route and never read back - the view reports only whether one
//! is set, the same shape the proxy store uses for its passwords.

use crate::launch::Launcher;
use crate::service::Service;
use hollow_cdp::{CdpClient, ObserveOptions, PageSnapshot, RefTable};
use hollow_core::ProfileId;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use time::OffsetDateTime;
use tokio::sync::Mutex;
use uuid::Uuid;

/// Maximum length of a task description, in bytes.
///
/// A task a person can state in a paragraph is the intended use; anything near
/// this limit is a document, not a task.
pub const MAX_TASK_BYTES: usize = 4096;

/// Default and hard cap on steps. The default is generous for a multi-page
/// flow and small enough that a confused model terminates on its own.
pub const DEFAULT_MAX_STEPS: u32 = 24;
pub const MAX_STEPS_CAP: u32 = 64;

/// How many recent steps the model sees, so a long task does not price itself
/// out of its own context window.
const HISTORY_FOR_PROMPT: usize = 8;

/// Element lines the prompt will carry, after the snapshot's own cap.
const ELEMENT_LINES_FOR_PROMPT: usize = 150;

/// Page text the prompt will carry. The snapshot holds up to 8 000; 4 800
/// covers full diagnostic tables (such as AmIUnique's HTTP + JS + WebGL
/// attributes) in a single observation without needing a follow-up extract.
const TEXT_FOR_PROMPT: usize = 4_800;

/// Maximum characters of a step outcome (e.g. an `extract` result) carried
/// into the history and next-step prompt.
const EXTRACT_CHARS_FOR_PROMPT: usize = 4_800;

/// Maximum length of a model `thought` string, in bytes.
const MAX_THOUGHT_BYTES: usize = 4096;

/// How long one model call may take before the task fails.
const LLM_TIMEOUT: Duration = Duration::from_secs(120);

/// Finished tasks kept for reading back, so a list is a history and not a
/// ledger that grows forever. Pruned oldest-first.
const MAX_FINISHED_TASKS: usize = 100;

// ---------------------------------------------------------------------------
// The action space
// ---------------------------------------------------------------------------

/// One action the model chose, exactly as it will be recorded and executed.
///
/// Serialized with a `tag` on the `action` field, because that is the wire
/// shape the prompt promises and the shape the step list shows: a person
/// reading a task's history sees `{"action":"click","reference":"e7"}`, not
/// an enum variant name they have to look up.
/// A site credential the agent may use during the task.
///
/// Passwords are serialized (sent in task specs and recorded in step
/// prompts) but never persisted to the database — they live only for the
/// duration of the task, in the same way the task text does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SiteCredential {
    /// The site this credential belongs to, e.g. `https://example.com`.
    pub site: String,
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Decision {
    Navigate {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    Click {
        reference: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    Fill {
        reference: String,
        value: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    Extract {
        expression: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    Done {
        #[serde(default)]
        result: String,
    },
    Fail {
        reason: String,
    },
}

impl Decision {
    /// The word the step list shows for the action kind.
    pub fn kind(&self) -> &'static str {
        match self {
            Decision::Navigate { .. } => "navigate",
            Decision::Click { .. } => "click",
            Decision::Fill { .. } => "fill",
            Decision::Extract { .. } => "extract",
            Decision::Done { .. } => "done",
            Decision::Fail { .. } => "fail",
        }
    }

    /// The model's stated reason for the action, when it gave one.
    pub fn thought(&self) -> Option<&str> {
        match self {
            Decision::Navigate { thought, .. }
            | Decision::Click { thought, .. }
            | Decision::Fill { thought, .. }
            | Decision::Extract { thought, .. } => thought.as_deref(),
            _ => None,
        }
    }

    fn validate(&self) -> Result<(), String> {
        let cap = |s: &str, max: usize, what: &str| {
            if s.len() > max {
                Err(format!(
                    "the {what} is {} bytes, over the {max} byte cap",
                    s.len()
                ))
            } else {
                Ok(())
            }
        };
        if let Some(thought) = self.thought() {
            cap(thought, MAX_THOUGHT_BYTES, "thought")?;
        }
        match self {
            Decision::Navigate { url, .. } => {
                let trimmed = url.trim();
                if trimmed.is_empty() {
                    return Err("navigate needs a url".into());
                }
                let lower = trimmed.to_ascii_lowercase();
                if !lower.starts_with("https://") && !lower.starts_with("http://") {
                    return Err("navigate url must start with http:// or https://".into());
                }
                cap(url, 2048, "url")
            }
            Decision::Click { reference, .. } => {
                if reference.trim().is_empty() {
                    return Err("click needs a reference".into());
                }
                cap(reference, 64, "reference")
            }
            Decision::Fill {
                reference, value, ..
            } => {
                if reference.trim().is_empty() {
                    return Err("fill needs a reference".into());
                }
                cap(reference, 64, "reference")?;
                cap(value, 8192, "value")
            }
            Decision::Extract { expression, .. } => {
                if expression.trim().is_empty() {
                    return Err("extract needs an expression".into());
                }
                cap(expression, 2048, "expression")
            }
            Decision::Done { result } => cap(result, 16_384, "result"),
            Decision::Fail { reason } => {
                if reason.trim().is_empty() {
                    return Err("fail needs a reason".into());
                }
                cap(reason, 2048, "reason")
            }
        }
    }
}

/// Parses a model reply into a [`Decision`].
///
/// Models are told to answer with JSON and mostly do; the rest answer with
/// JSON in a Markdown fence, or with a sentence around it. Stripping the
/// fence and taking the outermost braces is the tolerant read, and anything
/// that still does not parse fails the task with the reply echoed - which is
/// diagnosable in a step list in a way "internal error" is not.
pub fn parse_decision(reply: &str) -> Result<Decision, String> {
    let mut body = reply.trim();
    if body.contains("<think>") && !body.contains("</think>") {
        return Err("the reply contained an unclosed <think> block".into());
    }
    if let Some((_, after_think)) = body.rsplit_once("</think>") {
        let trimmed = after_think.trim();
        if trimmed.contains('{') {
            body = trimmed;
        }
    }
    // A fenced answer: ```json {...} ``` or ``` {...} ```.
    if body.starts_with("```") {
        body = body.trim_start_matches('`');
        // The language tag, if any.
        if let Some(rest) = body.strip_prefix("json") {
            body = rest;
        } else {
            body = body.trim_start_matches("json");
        }
        body = body.trim_end_matches('`').trim();
    }
    let first_open = body.find('{').ok_or("the reply contained no JSON object")?;
    let last_close = body.rfind('}').ok_or("the reply's JSON was not closed")?;
    if last_close < first_open {
        return Err("the reply's JSON was not closed".into());
    }

    // Scan each `{` offset with a streaming deserializer so replies wrapped in
    // doubled template braces (`{{"action":...}` or `{{"action":...}}`),
    // preceded by prose with braces, or carrying JS expressions with `{...}`
    // still resolve to the first valid `Decision` object.
    let mut last_err = None;
    for (idx, _) in body.match_indices('{') {
        let tail = &body[idx..];
        if let Some(decision) = try_parse_decision_candidate(tail, &mut last_err)? {
            return Ok(decision);
        }
        // Repair a missing closing quote before the final `}` that some local
        // fine-tuned models omit at the end of a long `thought` string.
        if tail.ends_with('}') && !tail.ends_with("\"}}") {
            let without_brace = tail[..tail.len() - 1].trim_end();
            if !without_brace.ends_with('"') {
                let repaired = format!("{without_brace}\"}}");
                if let Some(decision) = try_parse_decision_candidate(&repaired, &mut last_err)? {
                    return Ok(decision);
                }
            }
        }
    }

    let slice = &body[first_open..=last_close];
    let err = last_err.unwrap_or_else(|| serde_json::from_str::<Decision>(slice).unwrap_err());
    Err(format!("could not read the action ({err}): {reply}"))
}

fn try_parse_decision_candidate(
    candidate: &str,
    last_err: &mut Option<serde_json::Error>,
) -> Result<Option<Decision>, String> {
    let mut stream = serde_json::Deserializer::from_str(candidate).into_iter::<Decision>();
    if let Some(res) = stream.next() {
        match res {
            Ok(decision) => {
                decision.validate()?;
                return Ok(Some(decision));
            }
            Err(e) => {
                // Fine-tuned browser-agent models (such as UI-Venus) sometimes
                // emit `{"action":"screenshot",...}`, `{"action":"wait",...}`, or
                // `{"action":"scroll",...}` when waiting for an SPA to hydrate.
                // Map those non-destructive observation verbs to an `extract` of
                // the visible body text so the task advances to the next snapshot.
                let mut val_stream =
                    serde_json::Deserializer::from_str(candidate).into_iter::<serde_json::Value>();
                if let Some(Ok(v)) = val_stream.next() {
                    if let Some(action) = v.get("action").and_then(|a| a.as_str()) {
                        if matches!(action, "screenshot" | "wait" | "scroll") {
                            let thought = v
                                .get("thought")
                                .and_then(|t| t.as_str())
                                .map(str::to_string);
                            let expression = if action == "wait" {
                                "/*wait*/ document.body ? document.body.innerText.slice(0, 4000) : ''"
                            } else {
                                "document.body ? document.body.innerText.slice(0, 4000) : ''"
                            };
                            let decision = Decision::Extract {
                                expression: expression.into(),
                                thought,
                            };
                            decision.validate()?;
                            return Ok(Some(decision));
                        }
                    }
                }
                if last_err.is_none() || candidate.starts_with("{\"action\"") {
                    *last_err = Some(e);
                }
            }
        }
    }
    Ok(None)
}

// ---------------------------------------------------------------------------
// The prompt
// ---------------------------------------------------------------------------

/// The system prompt: the contract, stated once.
///
/// Everything the model needs to act is in here or in the per-step user
/// message: the action space as literal JSON, the ref semantics, and the
/// instruction to answer with exactly one action. Kept as a `const` so there
/// is exactly one copy of the contract to read.
const SYSTEM_PROMPT: &str = r#"You drive a real web browser, one action at a time.

You are shown a snapshot of the current page: its URL, title, some visible text, and the interactive elements. Each element has a `ref` id (like e7). Only refs from the current snapshot are valid.

Reply with exactly ONE action as JSON and nothing else:
{"action":"navigate","url":"https://example.com","thought":"why"}
{"action":"click","reference":"e7","thought":"why"}
{"action":"fill","reference":"e3","value":"text to type","thought":"why"}
{"action":"extract","expression":"document.title","thought":"why"}
{"action":"done","result":"the final answer to the task"}
{"action":"fail","reason":"why the task cannot be done"}

Rules:
- After every action you will see the next snapshot. Refs change with it; never reuse a ref from an earlier snapshot.
- Act on elements through their refs. Only navigate when the page offers no link to what you need.
- `extract` runs one JavaScript expression in the page and shows you its value in the next step's history. Use it to read things the snapshot does not show.
- Choose `done` as soon as the task is complete, with a concise result answering the task. Choose `fail` only when it genuinely cannot be done.
- If a step reports an error, read it and adapt; do not repeat the same action unchanged."#;

fn extract_host_lower(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let after_scheme = if let Some(idx) = trimmed.find("://") {
        let scheme = &trimmed[..idx];
        if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
            return None;
        }
        &trimmed[idx + 3..]
    } else {
        trimmed
    };
    let authority = after_scheme
        .split(&['/', '?', '#'][..])
        .next()
        .unwrap_or("")
        .trim();
    if authority.is_empty() {
        return None;
    }
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, h)| h)
        .unwrap_or(authority);
    let host = if let Some(rest) = host_port.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    let normalized = host.trim_end_matches('.').to_ascii_lowercase();
    let normalized = normalized
        .strip_prefix("www.")
        .unwrap_or(&normalized)
        .to_string();
    (!normalized.is_empty()).then_some(normalized)
}

fn credential_matches_page(page_url: &str, site: &str) -> bool {
    let trimmed = page_url.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("about:blank") {
        return true;
    }
    let Some(page_host) = extract_host_lower(trimmed) else {
        return false;
    };
    let Some(site_host) = extract_host_lower(site) else {
        return false;
    };
    page_host == site_host || page_host.ends_with(&format!(".{site_host}"))
}

/// The per-step user message: the task, the recent history, the page,
/// and any site credentials matching the current page.
pub fn build_user_message(
    task: &str,
    history: &[StepRecord],
    page: &PageSnapshot,
    credentials: &[SiteCredential],
) -> String {
    let mut out = String::with_capacity(4096);
    out.push_str("TASK: ");
    out.push_str(task.trim());
    out.push_str("\n\n");

    if !history.is_empty() {
        out.push_str("PREVIOUS STEPS:\n");
        out.push_str(&describe_history(history, HISTORY_FOR_PROMPT));
        out.push_str("\n\n");
    }

    let matching_credentials: Vec<&SiteCredential> = credentials
        .iter()
        .filter(|c| credential_matches_page(&page.url, &c.site))
        .collect();
    if !matching_credentials.is_empty() {
        out.push_str("AVAILABLE CREDENTIALS:\n");
        for c in matching_credentials {
            out.push_str(&format!("  site: {}\n", c.site));
            out.push_str(&format!("  username: {}\n", c.username));
            out.push_str(&format!("  password: {}\n\n", c.password));
        }
    }

    out.push_str("CURRENT PAGE:\n");
    out.push_str(&describe_page(page));
    out
}

/// The page, compacted for a context window.
fn describe_page(page: &PageSnapshot) -> String {
    let mut out = String::with_capacity(2048);
    out.push_str("url: ");
    out.push_str(&page.url);
    out.push('\n');
    if !page.title.is_empty() {
        out.push_str("title: ");
        out.push_str(&page.title);
        out.push('\n');
    }
    if let Some(dialog) = &page.dialog {
        out.push_str(&format!(
            "dialog open ({}) {:?} - it is auto-accepted; the page continues after it\n",
            dialog.kind, dialog.message
        ));
    }
    if !page.text.is_empty() {
        let text: String = page.text.chars().take(TEXT_FOR_PROMPT).collect();
        out.push_str("text: ");
        out.push_str(&text.replace('\n', " "));
        if page.text.chars().count() > TEXT_FOR_PROMPT {
            out.push_str(" [text truncated]");
        }
        out.push('\n');
    }
    out.push_str("elements:\n");
    for line in page
        .elements
        .iter()
        .take(ELEMENT_LINES_FOR_PROMPT)
        .map(element_line)
    {
        out.push_str("  ");
        out.push_str(&line);
        out.push('\n');
    }
    if page.elements.len() > ELEMENT_LINES_FOR_PROMPT {
        out.push_str(&format!(
            "  [{} more elements omitted]\n",
            page.elements.len() - ELEMENT_LINES_FOR_PROMPT
        ));
    }
    if page.truncated || page.omitted_elements > 0 {
        out.push_str(&format!(
            "  [snapshot itself is a summary: {} elements omitted]\n",
            page.omitted_elements
        ));
    }
    out
}

/// One element, one line, nothing the model cannot act on.
fn element_line(r: &hollow_cdp::Ref) -> String {
    let mut s = format!("{} {} \"{}\"", r.id, r.role, r.name.replace('"', "'"));
    // The tag disambiguates a generic role; a named role needs no help.
    if r.role == "generic" && !r.tag.is_empty() {
        s.push_str(&format!(" <{}>", r.tag));
    }
    if let Some(v) = &r.value {
        let v: String = v.chars().take(80).collect();
        s.push_str(&format!(" value=\"{}\"", v.replace('"', "'")));
    }
    if r.checked == Some(true) {
        s.push_str(" [checked]");
    }
    if r.selected == Some(true) {
        s.push_str(" [selected]");
    }
    if r.expanded == Some(true) {
        s.push_str(" [expanded]");
    }
    if r.disabled == Some(true) {
        s.push_str(" [disabled]");
    }
    s
}

/// The recent history, as the model sees it.
///
/// An `extract` shows its value, because that is the point of the action; a
/// failed action shows its error, because adapting to errors is the model's
/// job. Outcomes are capped so one verbose step cannot crowd out the page.
fn describe_history(history: &[StepRecord], limit: usize) -> String {
    let start = history.len().saturating_sub(limit);
    let mut out = String::new();
    for step in &history[start..] {
        let action =
            serde_json::to_string(&step.action).unwrap_or_else(|_| step.action.kind().into());
        out.push_str(&format!("{}. {}", step.index, action));
        if let Some(thought) = step.thought() {
            if !thought.is_empty() {
                out.push_str(&format!(" - {thought}"));
            }
        }
        let outcome: String = step
            .outcome
            .chars()
            .take(EXTRACT_CHARS_FOR_PROMPT)
            .collect();
        out.push_str(&format!("\n   -> {outcome}\n"));
    }
    out
}

// ---------------------------------------------------------------------------
// The browser, behind a trait the tests can fake
// ---------------------------------------------------------------------------

/// What the loop needs a browser to do.
///
/// A trait rather than direct [`CdpClient`] calls so the loop's logic - the
/// bounds, the recording, the terminal states - is testable against a scripted
/// page without a real browser, while the production implementation is the
/// engine's own verbs and nothing more.
///
/// The returned futures are `Send` by declaration: the loop runs on a spawned
/// task, and a driver whose verbs were not sendable would only be discovered
/// at the spawn, far from the impl that broke it.
pub trait PageDriver: Sync {
    fn observe(
        &self,
    ) -> impl std::future::Future<Output = Result<(PageSnapshot, RefTable), String>> + Send;
    fn navigate(
        &self,
        url: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send;
    fn click(
        &self,
        table: &RefTable,
        reference: &str,
    ) -> impl std::future::Future<Output = Result<(), String>> + Send;
    fn fill(
        &self,
        table: &RefTable,
        reference: &str,
        value: &str,
    ) -> impl std::future::Future<Output = Result<(), String>> + Send;
    fn extract(
        &self,
        expression: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send;
}

// The `+ Send` on the RPITIT return is explicit: the loop runs on a
// spawned task and a !Send future would only be discovered at the spawn.
#[allow(clippy::manual_async_fn)]
impl PageDriver for CdpClient {
    fn observe(
        &self,
    ) -> impl std::future::Future<Output = Result<(PageSnapshot, RefTable), String>> + Send {
        async {
            self.observe(&ObserveOptions::default())
                .await
                .map_err(|e| e.to_string())
        }
    }
    fn navigate(
        &self,
        url: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        async {
            // If the browser is already at `url` (e.g. opened as the profile's
            // homepage at launch), skip issuing a duplicate `Page.navigate` that
            // would race in-flight overrides/reloads and wait for hydration instead.
            let already_there = self
                .current_url()
                .await
                .map(|cur| cur.trim_end_matches('/') == url.trim_end_matches('/'))
                .unwrap_or(false);
            let landed = if already_there {
                url.to_string()
            } else {
                // A generous timeout: the loop's own step budget, not this
                // navigation, is what bounds the task, and a slow first load on a
                // cold proxy is not the same failure as a dead one.
                match self.navigate(url, Duration::from_secs(45)).await {
                    Ok(u) => u,
                    Err(e) => {
                        let cur = self.current_url().await.unwrap_or_default();
                        if !cur.is_empty() && cur.trim_end_matches('/') == url.trim_end_matches('/')
                        {
                            cur
                        } else {
                            return Err(e.to_string());
                        }
                    }
                }
            };
            if url.starts_with("http://") || url.starts_with("https://") {
                // Allow client-rendered SPAs (such as AmIUnique's fingerprint
                // view) to finish hydrating their DOM text before `observe()`
                // takes the snapshot.
                let hydration_expr = "(() => { if (document.readyState !== 'complete' || !document.body) return 0; const t = (document.body.innerText || '').trim(); if (t.includes('Content is loading')) return 1; return t.length; })()";
                tokio::time::sleep(Duration::from_millis(2000)).await;
                let mut prev_len: usize = 0;
                let mut stable_ticks: u8 = 0;
                for _ in 0..15 {
                    let len = self
                        .extract_text(hydration_expr)
                        .await
                        .ok()
                        .and_then(|e| e.value.as_u64())
                        .unwrap_or(0) as usize;
                    if len >= 2000 || (len >= 200 && len == prev_len && stable_ticks >= 1) {
                        break;
                    }
                    if len > 1 && len == prev_len {
                        stable_ticks += 1;
                    } else {
                        stable_ticks = 0;
                    }
                    prev_len = len;
                    tokio::time::sleep(Duration::from_millis(600)).await;
                }
                if already_there && prev_len <= 1 {
                    let _ = self.navigate(url, Duration::from_secs(30)).await;
                    tokio::time::sleep(Duration::from_millis(2000)).await;
                    for _ in 0..10 {
                        let len = self
                            .extract_text(hydration_expr)
                            .await
                            .ok()
                            .and_then(|e| e.value.as_u64())
                            .unwrap_or(0) as usize;
                        if len >= 200 {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(600)).await;
                    }
                }
            }
            Ok(landed)
        }
    }
    fn click(
        &self,
        table: &RefTable,
        reference: &str,
    ) -> impl std::future::Future<Output = Result<(), String>> + Send {
        async {
            self.click_ref(table, reference)
                .await
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
    }
    fn fill(
        &self,
        table: &RefTable,
        reference: &str,
        value: &str,
    ) -> impl std::future::Future<Output = Result<(), String>> + Send {
        async {
            self.fill_ref(table, reference, value)
                .await
                .map_err(|e| e.to_string())
        }
    }
    fn extract(
        &self,
        expression: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        async {
            if expression.starts_with("/*wait*/") {
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
            self.extract_text(expression)
                .await
                .map(|e| {
                    e.value
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| e.value.to_string())
                })
                .map_err(|e| e.to_string())
        }
    }
}

// ---------------------------------------------------------------------------
// The decider
// ---------------------------------------------------------------------------

/// Chooses the next action, given the page and the history so far.
///
/// A trait for the same reason as [`PageDriver`]: the production decider is a
/// model call, and the tests' is a script. The loop does not care which.
///
/// `Send` on the returned future for the same reason as on the driver's.
pub trait Decider: Send {
    fn next_action(
        &mut self,
        page: &PageSnapshot,
        history: &[StepRecord],
    ) -> impl std::future::Future<Output = Result<Decision, String>> + Send;
}

/// The production decider: one chat-completions call per step.
///
/// Stateless between steps by choice - the history rides in the user message -
/// so a provider hiccup cannot corrupt a conversation, and every step's prompt
/// is rebuildable from the step list alone.
pub struct LlmDecider {
    task: String,
    config: AgentConfig,
    credentials: Vec<SiteCredential>,
    http: reqwest::Client,
}

impl LlmDecider {
    pub fn new(task: String, config: AgentConfig, credentials: Vec<SiteCredential>) -> Self {
        Self {
            task,
            config,
            credentials,
            http: reqwest::Client::builder()
                .timeout(LLM_TIMEOUT)
                .build()
                .unwrap_or_default(),
        }
    }

    /// One POST with auth when a key is set. An empty key is deliberate: a
    /// local, unauthenticated endpoint (a workstation model server) is a
    /// supported configuration, not an oversight.
    async fn post_json(
        &self,
        url: &str,
        body: serde_json::Value,
    ) -> Result<reqwest::Response, String> {
        let mut req = self.http.post(url).json(&body);
        if let Some(key) = &self.config.api_key {
            req = req.bearer_auth(key);
        }
        req.send()
            .await
            .map_err(|e| format!("the model call failed: {e}"))
    }
}

#[allow(clippy::manual_async_fn)]
impl Decider for LlmDecider {
    fn next_action(
        &mut self,
        page: &PageSnapshot,
        history: &[StepRecord],
    ) -> impl std::future::Future<Output = Result<Decision, String>> + Send {
        async {
            let user_msg = build_user_message(&self.task, history, page, &self.credentials);
            let reply = self.chat(SYSTEM_PROMPT, &user_msg).await?;
            match parse_decision(&reply) {
                Ok(d) => Ok(d),
                Err(_) => {
                    let retry_reply = self.chat(SYSTEM_PROMPT, &user_msg).await?;
                    parse_decision(&retry_reply)
                }
            }
        }
    }
}

impl LlmDecider {
    /// One chat-completions round trip.
    ///
    /// `response_format: json_object` is sent and then dropped on a 400,
    /// because the OpenAI-compatible world is wider than OpenAI and some
    /// members reject the field; a provider that does should still get to
    /// answer, with the prompt's own "JSON only" doing the enforcing.
    async fn chat(&self, system: &str, user: &str) -> Result<String, String> {
        let content = self
            .chat_with_model(&self.config.model, system, user)
            .await?;
        if content.trim_start().starts_with("[Specialist unavailable")
            && self.config.model != "SMART:DEEP>FLASH>V2L"
        {
            return self
                .chat_with_model("SMART:DEEP>FLASH>V2L", system, user)
                .await;
        }
        Ok(content)
    }

    async fn chat_with_model(
        &self,
        model: &str,
        system: &str,
        user: &str,
    ) -> Result<String, String> {
        let url = format!(
            "{}/chat/completions",
            self.config.base_url.trim_end_matches('/')
        );
        let messages = serde_json::json!([
            { "role": "system", "content": system },
            { "role": "user", "content": user },
        ]);

        let with_format = serde_json::json!({
            "model": model,
            "messages": messages,
            "temperature": 0.1,
            "max_tokens": 900,
            "response_format": { "type": "json_object" },
        });
        let mut resp = self.post_json(&url, with_format).await?;
        if resp.status().as_u16() == 400 {
            let plain = serde_json::json!({
                "model": model,
                "messages": messages,
                "temperature": 0.1,
                "max_tokens": 900,
            });
            resp = self.post_json(&url, plain).await?;
        }

        let status = resp.status();
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| format!("the model's reply was not JSON ({e})"))?;
        if !status.is_success() {
            let detail = body
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(|m| m.as_str())
                .or_else(|| body.get("detail").and_then(|d| d.as_str()))
                .unwrap_or("no detail given");
            return Err(format!("the model provider answered {status}: {detail}"));
        }
        body.pointer("/choices/0/message/content")
            .and_then(|c| c.as_str())
            .map(str::to_string)
            .ok_or_else(|| "the model's reply had no message content".into())
    }
}

// ---------------------------------------------------------------------------
// Provider configuration
// ---------------------------------------------------------------------------

/// Where the agent's model configuration lives, inside the data root.
const CONFIG_FILE: &str = "agent.json";

/// Cap on how many named local endpoints a user may save.
pub const MAX_LOCAL_ENDPOINTS: usize = 32;

/// One named OpenAI-compatible endpoint on the local network (or anywhere).
///
/// Users keep several of these — a workstation vLLM box, a LAN Ollama host,
/// a cloud-compatible relay — and pick which one local agent tasks use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct LocalEndpoint {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub model: String,
    /// Write-only in practice: stored here, never returned by any view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
}

/// The model provider, as the runner needs it.
///
/// OpenAI-compatible chat-completions, which is the intersection of the
/// providers a person is likely to point this at - hosted or local.
///
/// Flat `base_url` / `model` / `api_key` are the *active* values the runner
/// reads. Named [`LocalEndpoint`]s are the saved catalogue; selecting one
/// copies its fields into the flat active triple. Legacy `agent.json` files
/// that only have the flat fields still load: they are normalised into a
/// single "Default" endpoint on read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentConfig {
    pub base_url: String,
    pub model: String,
    /// Write-only in practice: loaded here, sent as a bearer header, never
    /// returned by any view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    /// Saved local endpoints the user can switch between.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub endpoints: Vec<LocalEndpoint>,
    /// Which endpoint is active. When set, its fields mirror the flat active
    /// triple (unless an env override wins at load time).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_endpoint_id: Option<String>,
}

/// The agent's default endpoint: the raw tailnet address of the gx10 box,
/// whose `:9999` port serves an OpenAI-compatible router.
///
/// A tailnet IP, not a name, because every name for that box is a trap: mDNS
/// does not cross the tailnet, so `gx10.local` never resolved from the Mac
/// (NXDOMAIN), and the MagicDNS short name `gx10` resolves to a second,
/// long-offline device of the same name. The IP is the device's tailnet
/// address and does not depend on DNS at all.
pub const DEFAULT_BASE_URL: &str = "http://100.67.13.78:9999/v1";
pub const DEFAULT_MODEL: &str = "UI-Venus";
pub const DEFAULT_ENDPOINT_ID: &str = "default";
pub const DEFAULT_ENDPOINT_NAME: &str = "Default";

impl Default for AgentConfig {
    fn default() -> Self {
        let endpoint = LocalEndpoint {
            id: DEFAULT_ENDPOINT_ID.into(),
            name: DEFAULT_ENDPOINT_NAME.into(),
            base_url: DEFAULT_BASE_URL.into(),
            model: DEFAULT_MODEL.into(),
            api_key: None,
        };
        Self {
            base_url: endpoint.base_url.clone(),
            model: endpoint.model.clone(),
            api_key: None,
            endpoints: vec![endpoint],
            active_endpoint_id: Some(DEFAULT_ENDPOINT_ID.into()),
        }
    }
}

impl AgentConfig {
    /// Reads `agent.json` without applying env overrides.
    ///
    /// Used by [`AgentRunner::set_config`] so a temporary `HOLLOW_AGENT_*`
    /// value cannot be written back into the data root on save.
    pub fn load_file(data_root: &Path) -> Self {
        let parsed: Option<Self> = std::fs::read_to_string(data_root.join(CONFIG_FILE))
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok());
        let mut cfg = parsed.unwrap_or_default();
        cfg.normalize_endpoints();
        cfg
    }

    /// The file, then the environment over it, per field.
    ///
    /// The environment wins so a scripted run can redirect the model without
    /// editing the data root. Env overrides apply to the *active* flat fields
    /// only; the saved endpoint catalogue is left alone.
    pub fn load(data_root: &Path) -> Self {
        let mut cfg = Self::load_file(data_root);
        cfg.apply_env_overrides();
        cfg
    }

    /// Ensures there is at least one endpoint and the active id points at one.
    ///
    /// Legacy files with only flat fields become a single "Default" endpoint.
    fn normalize_endpoints(&mut self) {
        if self.endpoints.is_empty() {
            self.endpoints.push(LocalEndpoint {
                id: DEFAULT_ENDPOINT_ID.into(),
                name: DEFAULT_ENDPOINT_NAME.into(),
                base_url: self.base_url.clone(),
                model: self.model.clone(),
                api_key: self.api_key.clone(),
            });
            self.active_endpoint_id = Some(DEFAULT_ENDPOINT_ID.into());
        }
        self.endpoints.retain(|e| !e.id.trim().is_empty());
        if self.endpoints.is_empty() {
            *self = Self::default();
            return;
        }
        let active_ok = self
            .active_endpoint_id
            .as_deref()
            .is_some_and(|id| self.endpoints.iter().any(|e| e.id == id));
        if !active_ok {
            self.active_endpoint_id = Some(self.endpoints[0].id.clone());
        }
        self.sync_active_from_endpoint();
    }

    fn sync_active_from_endpoint(&mut self) {
        let Some(id) = self.active_endpoint_id.clone() else {
            return;
        };
        if let Some(ep) = self.endpoints.iter().find(|e| e.id == id) {
            self.base_url = ep.base_url.clone();
            self.model = ep.model.clone();
            self.api_key = ep.api_key.clone();
        }
    }

    fn sync_endpoint_from_active(&mut self) {
        let Some(id) = self.active_endpoint_id.clone() else {
            return;
        };
        if let Some(ep) = self.endpoints.iter_mut().find(|e| e.id == id) {
            ep.base_url = self.base_url.clone();
            ep.model = self.model.clone();
            ep.api_key = self.api_key.clone();
        }
    }

    fn apply_env_overrides(&mut self) {
        if let Ok(v) = std::env::var("HOLLOW_AGENT_BASE_URL") {
            self.base_url = v;
        }
        if let Ok(v) = std::env::var("HOLLOW_AGENT_MODEL") {
            self.model = v;
        }
        if let Ok(v) = std::env::var("HOLLOW_AGENT_API_KEY") {
            self.api_key = (!v.trim().is_empty()).then(|| v.trim().to_string());
        }
    }

    pub fn save(&self, data_root: &Path) -> std::io::Result<()> {
        let path = data_root.join(CONFIG_FILE);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_vec_pretty(self)?;
        let tmp = data_root.join(format!(".agent.{}.tmp", Uuid::new_v4()));
        #[cfg(unix)]
        {
            use std::io::Write;
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)?;
            f.write_all(&body)?;
            f.sync_all()?;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        }
        #[cfg(not(unix))]
        {
            std::fs::write(&tmp, &body)?;
        }
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    pub fn view(&self) -> AgentConfigView {
        AgentConfigView {
            base_url: self.base_url.clone(),
            model: self.model.clone(),
            has_api_key: self
                .api_key
                .as_deref()
                .is_some_and(|k| !k.trim().is_empty()),
            endpoints: self
                .endpoints
                .iter()
                .map(|e| LocalEndpointView {
                    id: e.id.clone(),
                    name: e.name.clone(),
                    base_url: e.base_url.clone(),
                    model: e.model.clone(),
                    has_api_key: e.api_key.as_deref().is_some_and(|k| !k.trim().is_empty()),
                })
                .collect(),
            active_endpoint_id: self.active_endpoint_id.clone(),
        }
    }
}

/// One endpoint as the outside world is allowed to see it.
#[derive(Debug, Clone, PartialEq, Serialize, schemars::JsonSchema)]
pub struct LocalEndpointView {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub model: String,
    pub has_api_key: bool,
}

/// The config as the outside world is allowed to see it.
#[derive(Debug, Clone, PartialEq, Serialize, schemars::JsonSchema)]
pub struct AgentConfigView {
    pub base_url: String,
    pub model: String,
    pub has_api_key: bool,
    #[serde(default)]
    pub endpoints: Vec<LocalEndpointView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_endpoint_id: Option<String>,
}

/// A named endpoint as supplied by a client when replacing the catalogue.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct LocalEndpointInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    pub base_url: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
}

/// A config replacement, as supplied by a client.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
pub struct AgentConfigInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoints: Option<Vec<LocalEndpointInput>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_endpoint_id: Option<String>,
}

fn validate_base_url(base: &str) -> Result<String, String> {
    let trimmed = base.trim().trim_end_matches('/').to_string();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err("base_url must be an http(s) URL".into());
    }
    if trimmed.len() > 2048 {
        return Err("base_url is too long".into());
    }
    Ok(trimmed)
}

fn validate_model(model: &str) -> Result<String, String> {
    let trimmed = model.trim().to_string();
    if trimmed.is_empty() {
        return Err("model must not be empty".into());
    }
    if trimmed.len() > 128 {
        return Err("model name is too long".into());
    }
    Ok(trimmed)
}

fn validate_api_key(key: &str) -> Result<Option<String>, String> {
    let trimmed = key.trim().to_string();
    if trimmed.len() > 4096 {
        return Err("the api key is too long".into());
    }
    Ok((!trimmed.is_empty()).then_some(trimmed))
}

fn validate_endpoint_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim().to_string();
    if trimmed.is_empty() {
        return Err("endpoint name must not be empty".into());
    }
    if trimmed.len() > 128 {
        return Err("endpoint name is too long".into());
    }
    Ok(trimmed)
}

impl AgentConfigInput {
    pub fn apply_to(self, cfg: &mut AgentConfig) -> Result<(), String> {
        if let Some(inputs) = self.endpoints {
            if inputs.len() > MAX_LOCAL_ENDPOINTS {
                return Err(format!(
                    "at most {MAX_LOCAL_ENDPOINTS} local endpoints are allowed"
                ));
            }
            if inputs.is_empty() {
                return Err("at least one local endpoint is required".into());
            }
            let previous = cfg.endpoints.clone();
            let mut next = Vec::with_capacity(inputs.len());
            let mut seen_ids = std::collections::HashSet::new();
            for input in inputs {
                let name = validate_endpoint_name(&input.name)?;
                let base_url = validate_base_url(&input.base_url)?;
                let model = validate_model(&input.model)?;
                let id = match input.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    Some(id) => {
                        if id.len() > 64 {
                            return Err("endpoint id is too long".into());
                        }
                        id.to_string()
                    }
                    None => Uuid::new_v4().to_string(),
                };
                if !seen_ids.insert(id.clone()) {
                    return Err(format!("duplicate endpoint id `{id}`"));
                }
                let prev_key = previous
                    .iter()
                    .find(|e| e.id == id)
                    .and_then(|e| e.api_key.clone());
                let api_key = match &input.api_key {
                    Some(k) => validate_api_key(k)?,
                    None => prev_key,
                };
                next.push(LocalEndpoint {
                    id,
                    name,
                    base_url,
                    model,
                    api_key,
                });
            }
            cfg.endpoints = next;
            let active_ok = cfg
                .active_endpoint_id
                .as_deref()
                .is_some_and(|id| cfg.endpoints.iter().any(|e| e.id == id));
            if !active_ok {
                cfg.active_endpoint_id = Some(cfg.endpoints[0].id.clone());
            }
            cfg.sync_active_from_endpoint();
        }

        if let Some(active) = &self.active_endpoint_id {
            let trimmed = active.trim().to_string();
            if trimmed.is_empty() {
                return Err("active_endpoint_id must not be empty".into());
            }
            if !cfg.endpoints.iter().any(|e| e.id == trimmed) {
                return Err(format!("no endpoint with id `{trimmed}`"));
            }
            cfg.active_endpoint_id = Some(trimmed);
            cfg.sync_active_from_endpoint();
        }

        if let Some(base) = &self.base_url {
            cfg.base_url = validate_base_url(base)?;
        }
        if let Some(model) = &self.model {
            cfg.model = validate_model(model)?;
        }
        if let Some(key) = &self.api_key {
            cfg.api_key = validate_api_key(key)?;
        }

        cfg.sync_endpoint_from_active();
        cfg.normalize_endpoints();
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Tasks
// ---------------------------------------------------------------------------

/// Identifies a task. Fresh per run, like the gateway's session id: a
/// retried task is a new task, not a resurrection of the old one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TaskId(Uuid);

impl TaskId {
    fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl From<Uuid> for TaskId {
    fn from(u: Uuid) -> Self {
        Self(u)
    }
}

impl std::fmt::Display for TaskId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// What a caller may ask to run.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TaskSpec {
    /// The task, in words.
    pub task: String,
    /// Where to start. Omitted means "wherever the browser is now".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Step budget. Defaults to [`DEFAULT_MAX_STEPS`], capped at
    /// [`MAX_STEPS_CAP`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_steps: Option<u32>,
    /// Credentials for sites the task may need to log into.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub credentials: Vec<SiteCredential>,
}

impl TaskSpec {
    fn normalized(&self) -> Result<TaskSpec, AgentError> {
        let task = self.task.trim().to_string();
        if task.is_empty() {
            return Err(AgentError::BadRequest("the task is empty".into()));
        }
        if task.len() > MAX_TASK_BYTES {
            return Err(AgentError::BadRequest(format!(
                "the task is {} bytes, over the {} byte limit",
                task.len(),
                MAX_TASK_BYTES
            )));
        }
        let max_steps = match self.max_steps {
            None | Some(0) => DEFAULT_MAX_STEPS,
            Some(n) if n > MAX_STEPS_CAP => {
                return Err(AgentError::BadRequest(format!(
                    "max_steps is {n}, over the cap of {MAX_STEPS_CAP}"
                )))
            }
            Some(n) => n,
        };
        let explicit_url = self
            .url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .map(str::to_string)
            .or_else(|| extract_url_from_task(&task));
        Ok(TaskSpec {
            task,
            url: explicit_url,
            max_steps: Some(max_steps),
            credentials: self.credentials.clone(),
        })
    }
}

/// Extracts the first `http(s)://` URL mentioned in a task prompt when the
/// caller omitted the separate `url` field (e.g. `"Open https://amiunique.org/fingerprint and summarize..."`).
fn extract_url_from_task(task: &str) -> Option<String> {
    for token in task.split_whitespace() {
        let cleaned = token.trim_matches(|c: char| {
            matches!(
                c,
                '"' | '\'' | '(' | ')' | '[' | ']' | '<' | '>' | ',' | ';' | '.'
            )
        });
        if (cleaned.starts_with("https://") || cleaned.starts_with("http://"))
            && cleaned.len() > "https://".len()
            && cleaned.len() <= 2048
        {
            return Some(cleaned.to_string());
        }
    }
    None
}

/// One recorded step: what the model chose, and what happened.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepRecord {
    pub index: u32,
    /// The action as the model phrased it, verbatim JSON.
    pub action: Decision,
    /// What came of it: the page it produced, the value an extract read, or
    /// the error it failed with.
    pub outcome: String,
}

impl StepRecord {
    fn thought(&self) -> Option<&str> {
        self.action.thought()
    }
}

/// Where a task is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl TaskState {
    /// Whether the task can still make progress.
    pub fn is_live(self) -> bool {
        matches!(self, TaskState::Queued | TaskState::Running)
    }
}

/// A task as the outside world sees it: the whole step list, the result, the
/// error. One shape for "just started" and "finished an hour ago", so a
/// caller polls one endpoint and renders one view.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskView {
    pub id: TaskId,
    pub profile_id: ProfileId,
    pub state: TaskState,
    pub task: String,
    pub steps: Vec<StepRecord>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

/// The shared, lock-guarded body of one live task.
struct TaskShared {
    id: TaskId,
    profile_id: ProfileId,
    task: String,
    inner: Mutex<TaskInner>,
    cancelled: AtomicBool,
}

#[derive(Debug)]
struct TaskInner {
    state: TaskState,
    steps: Vec<StepRecord>,
    result: Option<String>,
    error: Option<String>,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

impl TaskShared {
    fn new(profile_id: ProfileId, task: String) -> Self {
        let now = OffsetDateTime::now_utc();
        Self {
            id: TaskId::new(),
            profile_id,
            task,
            inner: Mutex::new(TaskInner {
                state: TaskState::Queued,
                steps: Vec::new(),
                result: None,
                error: None,
                created_at: now,
                updated_at: now,
            }),
            cancelled: AtomicBool::new(false),
        }
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// The current view, under the lock, so a poll mid-step sees a
    /// consistent list rather than one being appended to.
    async fn view(&self) -> TaskView {
        let inner = self.inner.lock().await;
        TaskView {
            id: self.id,
            profile_id: self.profile_id,
            state: inner.state,
            task: self.task.clone(),
            steps: inner.steps.clone(),
            result: inner.result.clone(),
            error: inner.error.clone(),
            created_at: inner.created_at,
            updated_at: inner.updated_at,
        }
    }

    /// Records one step, stamping the task as running.
    async fn record(&self, step: StepRecord) {
        let mut inner = self.inner.lock().await;
        inner.state = TaskState::Running;
        inner.steps.push(step);
        inner.updated_at = OffsetDateTime::now_utc();
    }

    /// Ends the task. A terminal state already set wins, so a cancel that
    /// lands between the last action and the loop noticing does not overwrite
    /// `done` with `cancelled`.
    async fn finish(&self, state: TaskState, payload: Option<String>) {
        let mut inner = self.inner.lock().await;
        if !inner.state.is_live() {
            return;
        }
        inner.state = state;
        match state {
            TaskState::Done => inner.result = payload,
            TaskState::Failed | TaskState::Cancelled => inner.error = payload,
            _ => {}
        }
        inner.updated_at = OffsetDateTime::now_utc();
        tracing::info!(
            task = %self.id,
            profile = %self.profile_id,
            state = ?inner.state,
            "agent task finished"
        );
    }
}

/// Why a task operation failed.
///
/// Distinct kinds because the caller's remedy differs, the same reasoning as
/// [`crate::launch::LaunchError`].
#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    #[error("{0}")]
    BadRequest(String),

    #[error("no such profile")]
    NoSuchProfile,

    #[error("profile {0} already has a live task; cancel it first")]
    TaskAlreadyRunning(String),

    #[error("no such task")]
    NoSuchTask,

    #[error("could not store the agent configuration: {0}")]
    ConfigStore(String),
}

/// The bar's version of a start failure.
///
/// The bar is one line of text at the bottom of a page, not a client that can
/// render a typed error, so every variant becomes a sentence. A variant that
/// carries a message keeps it; the ones that carry an id drop it, because the
/// user is looking at the browser for that profile and does not need its UUID.
fn overlay_refusal(e: AgentError) -> String {
    match e {
        AgentError::TaskAlreadyRunning(_) => {
            "A task is already running on this profile. Cancel it first.".to_string()
        }
        AgentError::NoSuchProfile => "That profile no longer exists.".to_string(),
        AgentError::BadRequest(message) => message,
        other => other.to_string(),
    }
}

// ---------------------------------------------------------------------------
// The runner
// ---------------------------------------------------------------------------

/// Owns every task, live and finished.
///
/// Constructed once next to the [`Service`] and the [`Launcher`] and shared by
/// both front ends, so an HTTP start and an MCP start are the same operation
/// on the same registry - a task started from the panel is visible to a model
/// polling over MCP, and neither can invent a task the other cannot see.
///
/// **Lifetime:** the registry is in-memory for this `hollow-api` process.
/// `tokio::spawn` runs each task until Cancel, Done, or Failed. Closing a UI
/// pane does not cancel anything. Stopping or restarting `hollow-api` drops
/// live tasks with the process (no disk resume). Finished entries are kept
/// until pruned by [`MAX_FINISHED_TASKS`].
pub struct AgentRunner {
    launcher: Arc<Launcher>,
    service: Arc<Service>,
    data_root: PathBuf,
    tasks: Mutex<HashMap<TaskId, Arc<TaskShared>>>,
}

impl AgentRunner {
    pub fn new(
        launcher: Arc<Launcher>,
        service: Arc<Service>,
        data_root: impl Into<PathBuf>,
    ) -> Self {
        Self {
            launcher,
            service,
            data_root: data_root.into(),
            tasks: Mutex::new(HashMap::new()),
        }
    }

    /// The provider configuration as it stands right now.
    pub fn config(&self) -> AgentConfigView {
        AgentConfig::load(&self.data_root).view()
    }

    /// Replaces parts of the provider configuration and persists it.
    ///
    /// Reads the on-disk file without env overlays so a temporary
    /// `HOLLOW_AGENT_*` cannot be written back into `agent.json`.
    pub async fn set_config(&self, input: AgentConfigInput) -> Result<AgentConfigView, AgentError> {
        let mut cfg = AgentConfig::load_file(&self.data_root);
        input.apply_to(&mut cfg).map_err(AgentError::BadRequest)?;
        cfg.save(&self.data_root)
            .map_err(|e| AgentError::ConfigStore(e.to_string()))?;
        Ok(cfg.view())
    }

    /// Starts a task: validates, registers, and lets the loop run.
    ///
    /// The profile does not have to be running. That is the seamlessness the
    /// tab wants: "do this on that profile" is one call, and the browser
    /// coming up for it is the runner's business, not the caller's.
    pub async fn start(
        &self,
        profile_id: ProfileId,
        spec: TaskSpec,
    ) -> Result<TaskView, AgentError> {
        let credentials = spec.credentials.clone();
        let decider = LlmDecider::new(
            spec.task.clone(),
            AgentConfig::load(&self.data_root),
            credentials,
        );
        self.register_and_spawn(profile_id, spec, decider).await
    }

    /// The same, with a caller-supplied decider, for tests and e2e.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn start_with_decider(
        &self,
        profile_id: ProfileId,
        spec: TaskSpec,
        decider: impl Decider + 'static,
    ) -> Result<TaskView, AgentError> {
        self.register_and_spawn(profile_id, spec, decider).await
    }

    /// Runs the in-page bar's tasks: the loop behind `Launcher::set_overlay_runs`.
    ///
    /// Spawned rather than stored, because the receiver is a stream of work
    /// and the launcher already holds the sending half for the life of the
    /// process. Call this once, right after connecting the two, and before any
    /// browser is launched - a bar installed with nobody listening says so in
    /// the page rather than swallowing the task.
    ///
    /// A failure comes back as one sentence, because it is rendered in a small
    /// strip at the bottom of somebody else's web page: an error type name or
    /// a UUID is noise there.
    pub fn serve_overlay_runs(
        self: Arc<Self>,
        mut runs: tokio::sync::mpsc::UnboundedReceiver<hollow_gateway::OverlayRun>,
    ) {
        tokio::spawn(async move {
            while let Some(run) = runs.recv().await {
                // Checked before the task is registered, because the failure
                // this catches is the common first one - a browser launched
                // before any endpoint was configured - and a task that shows
                // "Started" and then fails on its first step reads as a broken
                // agent rather than a missing setting.
                let config = self.config();
                if config.base_url.trim().is_empty() || config.model.trim().is_empty() {
                    let _ = run.reply.send(Err(
                        "No model endpoint yet. Add one in Hollow, on the Agents tab.".to_string(),
                    ));
                    continue;
                }
                let outcome = self
                    .start(
                        run.profile,
                        TaskSpec {
                            task: run.task,
                            url: run.url,
                            max_steps: None,
                            credentials: Vec::new(),
                        },
                    )
                    .await
                    .map(|_| "Started. The steps appear in Hollow, on the Agent tab.".to_string())
                    .map_err(overlay_refusal);
                // A closed receiver means the page navigated away between the
                // click and now, which is not a failure worth logging.
                let _ = run.reply.send(outcome);
            }
        });
    }

    async fn register_and_spawn<D>(
        &self,
        profile_id: ProfileId,
        spec: TaskSpec,
        decider: D,
    ) -> Result<TaskView, AgentError>
    where
        D: Decider + Send + 'static,
    {
        let spec = spec.normalized()?;
        // Checked before anything is registered, so a bad id is a lookup
        // failure rather than a task that fails on its first step.
        self.service
            .get_profile(&profile_id)
            .await
            .map_err(|_| AgentError::NoSuchProfile)?;

        let mut tasks = self.tasks.lock().await;
        // One live task per profile: two models driving one browser is a
        // fight the step lists would record as mutual confusion.
        for t in tasks.values() {
            if t.profile_id == profile_id && t.inner.lock().await.state.is_live() {
                return Err(AgentError::TaskAlreadyRunning(t.id.to_string()));
            }
        }

        let shared = Arc::new(TaskShared::new(profile_id, spec.task.clone()));
        let view = shared.view().await;
        tasks.insert(shared.id, shared.clone());
        Self::prune(&mut tasks);

        let ctx = RunCtx {
            launcher: self.launcher.clone(),
            service: self.service.clone(),
        };
        tokio::spawn(async move {
            run_task(ctx, shared, spec, decider).await;
        });
        Ok(view)
    }

    /// Drops the oldest finished tasks over the cap, so the registry is a
    /// bounded history rather than a leak.
    fn prune(tasks: &mut HashMap<TaskId, Arc<TaskShared>>) {
        // Cheap and good enough: the map is small and this runs per start.
        if tasks.len() <= MAX_FINISHED_TASKS {
            return;
        }
        let mut finished: Vec<(TaskId, OffsetDateTime)> = tasks
            .iter()
            .filter_map(|(id, t)| {
                // Best effort, lock-free ordering: a task mid-step will simply
                // survive one extra prune, which harms nothing.
                t.inner
                    .try_lock()
                    .ok()
                    .filter(|i| !i.state.is_live())
                    .map(|i| (*id, i.updated_at))
            })
            .collect();
        finished.sort_by_key(|(_, at)| *at);
        let excess = tasks.len().saturating_sub(MAX_FINISHED_TASKS);
        for (id, _) in finished.into_iter().take(excess) {
            tasks.remove(&id);
        }
    }

    /// One task's current view.
    pub async fn get(&self, id: &TaskId) -> Result<TaskView, AgentError> {
        let task = self
            .tasks
            .lock()
            .await
            .get(id)
            .cloned()
            .ok_or(AgentError::NoSuchTask)?;
        Ok(task.view().await)
    }

    /// Every task, newest first by creation.
    pub async fn list(&self) -> Vec<TaskView> {
        let tasks = self.tasks.lock().await;
        let mut views = Vec::with_capacity(tasks.len());
        for t in tasks.values() {
            views.push(t.view().await);
        }
        views.sort_by_key(|v| std::cmp::Reverse(v.created_at));
        views
    }

    /// Cancels a task. Idempotent: a task already finished comes back with
    /// its final state rather than an error, because "cancel" after the fact
    /// is a question, not a race.
    pub async fn cancel(&self, id: &TaskId) -> Result<TaskView, AgentError> {
        let task = self
            .tasks
            .lock()
            .await
            .get(id)
            .cloned()
            .ok_or(AgentError::NoSuchTask)?;
        task.cancelled.store(true, Ordering::Relaxed);
        task.finish(TaskState::Cancelled, Some("cancelled".into()))
            .await;
        Ok(task.view().await)
    }
}

/// What the spawned loop needs from its owner.
struct RunCtx {
    launcher: Arc<Launcher>,
    service: Arc<Service>,
}

/// The task's life: acquire a browser, drive it, record everything.
async fn run_task<D: Decider + Send>(
    ctx: RunCtx,
    shared: Arc<TaskShared>,
    spec: TaskSpec,
    decider: D,
) {
    let mut decider = decider;

    // 1. A browser: the running one, or a fresh launch.
    let port = match ctx.launcher.debug_port(&shared.profile_id).await {
        Some(p) => p,
        None => {
            let profile = match ctx.service.get_profile(&shared.profile_id).await {
                Ok(p) => p,
                Err(_) => {
                    shared
                        .finish(
                            TaskState::Failed,
                            Some("the profile disappeared before the task started".into()),
                        )
                        .await;
                    return;
                }
            };
            let upstream = match ctx.service.profile_proxy(&shared.profile_id).await {
                Ok(u) => u,
                Err(e) => {
                    shared
                        .finish(
                            TaskState::Failed,
                            Some(format!("the profile's proxy could not be resolved: {e}")),
                        )
                        .await;
                    return;
                }
            };
            let identity = match profile.identity_id {
                Some(iid) => match ctx.service.get_identity(&iid).await {
                    Ok(i) => Some(i),
                    Err(e) => {
                        shared
                            .finish(
                                TaskState::Failed,
                                Some(format!("the profile's identity could not be resolved: {e}")),
                            )
                            .await;
                        return;
                    }
                },
                None => None,
            };
            match ctx
                .launcher
                .launch(&profile, upstream.as_ref(), identity.as_ref(), false)
                .await
            {
                Ok(l) => {
                    // The task launched the browser, so it drains staged
                    // cookie imports before the first page is attached — the
                    // same drain the launch route and tool do.
                    crate::cookies::apply_staged(&ctx.service, &ctx.launcher, &shared.profile_id)
                        .await;
                    l.debug_port
                }
                Err(e) => {
                    shared
                        .finish(
                            TaskState::Failed,
                            Some(format!("could not start the profile's browser: {e}")),
                        )
                        .await;
                    return;
                }
            }
        }
    };

    // 2. Attach. The dialog watcher comes with the attach, because a page
    //    that puts up an `alert()` blocks the very evaluate the next step
    //    depends on - the same deadlock the gateway's sessions guard against.
    let attached = async {
        let target = hollow_cdp::attach_first_page(port, Duration::from_secs(20)).await?;
        let client = CdpClient::connect(&target.ws_url).await?;
        if let Err(e) = client.setup().await {
            client.close().await;
            return Err(e);
        }
        let _ = hollow_cdp::DialogWatcher::spawn(
            &client,
            hollow_cdp::DialogPolicy::Accept,
            Some(String::new()),
        )
        .await;
        Ok::<CdpClient, hollow_cdp::CdpError>(client)
    }
    .await;
    let client = match attached {
        Ok(c) => c,
        Err(e) => {
            shared
                .finish(
                    TaskState::Failed,
                    Some(format!("could not attach to the browser: {e}")),
                )
                .await;
            return;
        }
    };

    drive_to_completion(&client, &mut decider, &spec, &shared).await;
    client.close().await;
}

/// How a loop ends.
#[allow(dead_code)]
enum Terminal {
    Done(String),
    Failed(String),
    Cancelled,
}

/// The loop proper, against any [`PageDriver`].
///
/// Separated from `run_task` so the bounds and the recording are testable
/// without a browser: everything browser-shaped goes through the driver, and
/// everything model-shaped through the decider. Applies the terminal state
/// itself, so every path out of the loop - including the bounds - leaves a
/// finished task rather than a live one a caller has to sweep up.
async fn drive_to_completion<D: Decider>(
    driver: &impl PageDriver,
    decider: &mut D,
    spec: &TaskSpec,
    shared: &TaskShared,
) -> Terminal {
    let max_steps = spec.max_steps.unwrap_or(DEFAULT_MAX_STEPS);

    // An optional starting URL is step zero, recorded like any other step so
    // the history a caller reads is the whole truth of where the task began.
    if let Some(url) = &spec.url {
        if shared.is_cancelled() {
            shared
                .finish(TaskState::Cancelled, Some("cancelled".into()))
                .await;
            return Terminal::Cancelled;
        }
        let outcome = match driver.navigate(url).await {
            Ok(_) => format!("navigated to {url}"),
            Err(e) => format!("could not navigate to {url}: {e}"),
        };
        shared
            .record(StepRecord {
                index: 0,
                action: Decision::Navigate {
                    url: url.clone(),
                    thought: Some("the starting url".into()),
                },
                outcome,
            })
            .await;
    }

    let mut index: u32 = 1;
    loop {
        if shared.is_cancelled() {
            shared
                .finish(TaskState::Cancelled, Some("cancelled".into()))
                .await;
            return Terminal::Cancelled;
        }
        if index > max_steps {
            let reason =
                format!("the step budget of {max_steps} was exhausted before the task completed");
            shared.finish(TaskState::Failed, Some(reason)).await;
            return Terminal::Failed(String::new());
        }

        let (page, refs) = match driver.observe().await {
            Ok(p) => p,
            // A browser that has gone away is a task that cannot continue,
            // not a step the model can recover from.
            Err(e) => {
                let reason = format!("could not observe the page: {e}");
                shared.finish(TaskState::Failed, Some(reason)).await;
                return Terminal::Failed(String::new());
            }
        };

        let history = {
            // The step list under the lock, copied out so the decider is not
            // holding the lock while it thinks.
            let inner = shared.inner.lock().await;
            inner.steps.clone()
        };
        let decision = match decider.next_action(&page, &history).await {
            Ok(d) => d,
            Err(e) => {
                shared.finish(TaskState::Failed, Some(e.clone())).await;
                return Terminal::Failed(e);
            }
        };
        if shared.is_cancelled() {
            shared
                .finish(TaskState::Cancelled, Some("cancelled".into()))
                .await;
            return Terminal::Cancelled;
        }

        let outcome = execute(driver, &refs, &decision).await;

        shared
            .record(StepRecord {
                index,
                action: decision.clone(),
                outcome,
            })
            .await;

        match decision {
            Decision::Done { result } => {
                shared.finish(TaskState::Done, Some(result)).await;
                return Terminal::Done(String::new());
            }
            Decision::Fail { reason } => {
                shared.finish(TaskState::Failed, Some(reason)).await;
                return Terminal::Failed(String::new());
            }
            _ => {}
        }
        index += 1;
    }
}

/// Performs one decision and reports what happened, in the model's terms.
async fn execute(driver: &impl PageDriver, refs: &RefTable, decision: &Decision) -> String {
    match decision {
        Decision::Navigate { url, .. } => match driver.navigate(url).await {
            Ok(_) => format!("navigated to {url}"),
            Err(e) => format!("navigation failed: {e}"),
        },
        Decision::Click { reference, .. } => match driver.click(refs, reference).await {
            Ok(_) => format!("clicked {reference}"),
            Err(e) => format!("could not click {reference}: {e}"),
        },
        Decision::Fill {
            reference, value, ..
        } => match driver.fill(refs, reference, value).await {
            Ok(_) => format!("filled {reference}"),
            Err(e) => format!("could not fill {reference}: {e}"),
        },
        Decision::Extract { expression, .. } => match driver.extract(expression).await {
            Ok(value) => {
                let shown: String = value.chars().take(EXTRACT_CHARS_FOR_PROMPT).collect();
                if value.chars().count() > EXTRACT_CHARS_FOR_PROMPT {
                    format!("{shown} [value truncated]")
                } else {
                    shown
                }
            }
            Err(e) => format!("the expression failed: {e}"),
        },
        // Terminal decisions are recorded, not executed; their outcome is the
        // task's result or error, set by the caller.
        Decision::Done { .. } => "task complete".into(),
        Decision::Fail { .. } => "task abandoned".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- decision parsing ----

    #[test]
    fn a_plain_json_reply_parses() {
        let d = parse_decision(r#"{"action":"click","reference":"e7","thought":"go"}"#).unwrap();
        assert_eq!(d.kind(), "click");
        assert_eq!(d.thought(), Some("go"));
    }

    #[test]
    fn a_fenced_reply_parses() {
        let d =
            parse_decision("```json\n{\"action\":\"done\",\"result\":\"all good\"}\n```").unwrap();
        assert_eq!(d.kind(), "done");
    }

    #[test]
    fn a_reply_with_prose_around_it_parses() {
        let d = parse_decision(
            r#"Sure! {"action":"navigate","url":"https://example.com"} hope that helps"#,
        )
        .unwrap();
        assert_eq!(d.kind(), "navigate");
    }

    #[test]
    fn double_braced_and_think_wrapped_replies_parse() {
        let d = parse_decision(
            r#"{{"action":"extract","expression":"document.body.innerText.slice(0,3000)","thought":"The snapshot shows no elements; read the page text to find the fingerprint attributes."}"#,
        )
        .unwrap();
        assert_eq!(d.kind(), "extract");
        assert_eq!(
            d.thought(),
            Some("The snapshot shows no elements; read the page text to find the fingerprint attributes.")
        );

        let d2 =
            parse_decision(r#"{{"action":"done","result":"Platform: Win32, UA: Chrome/133"}}"#)
                .unwrap();
        assert_eq!(d2.kind(), "done");

        let d3 = parse_decision(
            r#"<think>Let us inspect {a: 1} first.</think>{{"action":"extract","expression":"(() => { return { ok: true }; })()","thought":"check"}}"#,
        )
        .unwrap();
        assert_eq!(d3.kind(), "extract");

        let d4 = parse_decision(
            r#"{"action":"screenshot","thought":"Navigation completed but the text snapshot is empty. Capturing now.}"#,
        )
        .unwrap();
        assert_eq!(d4.kind(), "extract");
    }

    #[test]
    fn an_empty_value_fill_parses() {
        // Clearing a field is a valid action, so an empty value must not be
        // treated as a missing one.
        let d = parse_decision(r#"{"action":"fill","reference":"e3","value":""}"#).unwrap();
        assert_eq!(d.kind(), "fill");
    }

    #[test]
    fn garbage_fails_with_the_reply_echoed() {
        let err = parse_decision("the page looks fine to me").unwrap_err();
        assert!(err.contains("no JSON"), "{err}");
        // The echo is the diagnosability: a step list can show what the model
        // actually said instead of "internal error".
        let err = parse_decision("I think {oops}").unwrap_err();
        assert!(err.contains("oops"), "{err}");
    }

    #[test]
    fn an_unknown_action_is_refused() {
        assert!(parse_decision(r#"{"action":"delete","reference":"e1"}"#).is_err());
    }

    #[test]
    fn oversized_fields_are_refused() {
        let url = format!("https://x.test/{}", "a".repeat(3000));
        let d = Decision::Navigate { url, thought: None };
        assert!(d.validate().is_err());
    }

    // ---- the prompt ----

    fn snap() -> PageSnapshot {
        PageSnapshot {
            url: "https://example.com/".into(),
            title: "Example".into(),
            text: "hello world".into(),
            elements: vec![hollow_cdp::Ref {
                id: "e1".into(),
                role: "button".into(),
                name: "Save changes".into(),
                tag: "button".into(),
                value: None,
                checked: None,
                disabled: Some(true),
                expanded: None,
                selected: None,
                in_viewport: true,
            }],
            truncated: false,
            omitted_elements: 0,
            omitted_text: 0,
            dialog: None,
        }
    }

    #[test]
    fn the_prompt_carries_the_task_the_page_and_the_refs() {
        let msg = build_user_message("find the price", &[], &snap(), &[]);
        assert!(msg.contains("TASK: find the price"), "{msg}");
        assert!(msg.contains("url: https://example.com/"), "{msg}");
        assert!(msg.contains("e1 button \"Save changes\""), "{msg}");
        assert!(msg.contains("[disabled]"), "{msg}");
    }

    #[test]
    fn the_prompt_carries_history_with_extracts_and_errors() {
        let history = vec![
            StepRecord {
                index: 1,
                action: Decision::Extract {
                    expression: "document.title".into(),
                    thought: None,
                },
                outcome: "Example".into(),
            },
            StepRecord {
                index: 2,
                action: Decision::Click {
                    reference: "e9".into(),
                    thought: None,
                },
                outcome: "could not click e9: stale".into(),
            },
        ];
        let msg = build_user_message("t", &history, &snap(), &[]);
        assert!(msg.contains("-> Example"), "{msg}");
        assert!(msg.contains("could not click e9"), "{msg}");
    }

    #[test]
    fn a_long_history_is_bounded_in_the_prompt() {
        let history: Vec<_> = (0..40)
            .map(|i| StepRecord {
                index: i,
                action: Decision::Done { result: "r".into() },
                outcome: "ok".into(),
            })
            .collect();
        let msg = build_user_message("t", &history, &snap(), &[]);
        let recorded = msg.matches("\n   -> ").count();
        assert_eq!(
            recorded, HISTORY_FOR_PROMPT,
            "the prompt carried {recorded} steps, not the last {HISTORY_FOR_PROMPT}"
        );
    }

    #[test]
    fn quotes_in_names_cannot_break_out_of_the_element_line() {
        let mut s = snap();
        s.elements[0].name = "say \"hi\" now".into();
        let msg = build_user_message("t", &[], &s, &[]);
        // The line is for reading, not parsing, but keeping the quotes single
        // means a page cannot smuggle a fake element line into the prompt.
        assert!(msg.contains("say 'hi' now"), "{msg}");
    }

    // ---- config ----

    fn dir() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "hollow-agent-{}-{}",
            std::process::id(),
            Uuid::new_v4()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn config_round_trips_and_the_key_stays_out_of_the_view() {
        let d = dir();
        let mut cfg = AgentConfig::default();
        AgentConfigInput {
            api_key: Some("sk-test".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .unwrap();
        cfg.save(&d).unwrap();
        let loaded = AgentConfig::load(&d);
        assert_eq!(loaded.api_key.as_deref(), Some("sk-test"));
        assert_eq!(
            loaded.endpoints[0].api_key.as_deref(),
            Some("sk-test"),
            "key must live on the active endpoint entry too"
        );

        let view = serde_json::to_string(&loaded.view()).unwrap();
        assert!(view.contains("\"has_api_key\":true"), "{view}");
        assert!(!view.contains("sk-test"), "the key leaked: {view}");
        assert!(view.contains("\"endpoints\""), "{view}");
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_missing_config_is_the_default() {
        let d = dir();
        assert_eq!(AgentConfig::load(&d), AgentConfig::default());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn legacy_flat_agent_json_becomes_a_default_endpoint() {
        let d = dir();
        std::fs::write(
            d.join("agent.json"),
            r#"{"base_url":"http://lan.local:1234/v1","model":"legacy-model","api_key":"sk-legacy"}"#,
        )
        .unwrap();
        let loaded = AgentConfig::load_file(&d);
        assert_eq!(loaded.endpoints.len(), 1);
        assert_eq!(loaded.endpoints[0].name, DEFAULT_ENDPOINT_NAME);
        assert_eq!(loaded.base_url, "http://lan.local:1234/v1");
        assert_eq!(loaded.model, "legacy-model");
        assert_eq!(loaded.api_key.as_deref(), Some("sk-legacy"));
        assert_eq!(
            loaded.active_endpoint_id.as_deref(),
            Some(DEFAULT_ENDPOINT_ID)
        );
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn switching_active_endpoint_updates_the_flat_fields() {
        let mut cfg = AgentConfig::default();
        AgentConfigInput {
            endpoints: Some(vec![
                LocalEndpointInput {
                    id: Some("a".into()),
                    name: "Alpha".into(),
                    base_url: "http://a.local:1/v1".into(),
                    model: "model-a".into(),
                    api_key: Some("key-a".into()),
                },
                LocalEndpointInput {
                    id: Some("b".into()),
                    name: "Beta".into(),
                    base_url: "http://b.local:2/v1".into(),
                    model: "model-b".into(),
                    api_key: Some("key-b".into()),
                },
            ]),
            active_endpoint_id: Some("b".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .unwrap();
        assert_eq!(cfg.model, "model-b");
        assert_eq!(cfg.base_url, "http://b.local:2/v1");
        assert_eq!(cfg.api_key.as_deref(), Some("key-b"));

        AgentConfigInput {
            active_endpoint_id: Some("a".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .unwrap();
        assert_eq!(cfg.model, "model-a");
        assert_eq!(cfg.api_key.as_deref(), Some("key-a"));

        let view = cfg.view();
        assert_eq!(view.endpoints.len(), 2);
        assert_eq!(view.active_endpoint_id.as_deref(), Some("a"));
        assert!(!serde_json::to_string(&view).unwrap().contains("key-a"));
    }

    #[test]
    fn flat_field_edits_update_the_active_endpoint_entry() {
        let mut cfg = AgentConfig::default();
        AgentConfigInput {
            model: Some("llama3".into()),
            base_url: Some("http://127.0.0.1:8080/v1".into()),
            api_key: Some("k".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .unwrap();
        assert_eq!(cfg.model, "llama3");
        let active = cfg
            .endpoints
            .iter()
            .find(|e| Some(e.id.as_str()) == cfg.active_endpoint_id.as_deref())
            .unwrap();
        assert_eq!(active.model, "llama3");
        assert_eq!(active.base_url, "http://127.0.0.1:8080/v1");
        assert_eq!(active.api_key.as_deref(), Some("k"));
    }

    #[test]
    fn endpoint_key_merge_keeps_omitted_keys() {
        let mut cfg = AgentConfig::default();
        AgentConfigInput {
            endpoints: Some(vec![LocalEndpointInput {
                id: Some("a".into()),
                name: "A".into(),
                base_url: "http://a.local/v1".into(),
                model: "m".into(),
                api_key: Some("secret".into()),
            }]),
            active_endpoint_id: Some("a".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .unwrap();
        AgentConfigInput {
            endpoints: Some(vec![LocalEndpointInput {
                id: Some("a".into()),
                name: "A renamed".into(),
                base_url: "http://a.local/v1".into(),
                model: "m2".into(),
                api_key: None,
            }]),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .unwrap();
        assert_eq!(cfg.endpoints[0].api_key.as_deref(), Some("secret"));
        assert_eq!(cfg.endpoints[0].name, "A renamed");
        assert_eq!(cfg.model, "m2");
    }

    #[test]
    fn config_input_merges_and_validates() {
        let mut cfg = AgentConfig::default();
        AgentConfigInput {
            model: Some("llama3".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .unwrap();
        assert_eq!(cfg.model, "llama3");
        assert_eq!(
            cfg.base_url, DEFAULT_BASE_URL,
            "an omitted field must keep its value"
        );

        assert!(AgentConfigInput {
            base_url: Some("ftp://nope".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .is_err());

        AgentConfigInput {
            api_key: Some("".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .unwrap();
        assert!(cfg.api_key.is_none());
        AgentConfigInput {
            api_key: Some("k".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .unwrap();
        assert_eq!(cfg.api_key.as_deref(), Some("k"));
        AgentConfigInput::default().apply_to(&mut cfg).unwrap();
        assert_eq!(
            cfg.api_key.as_deref(),
            Some("k"),
            "omitting the key must keep it"
        );

        assert!(AgentConfigInput {
            active_endpoint_id: Some("missing".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .is_err());

        assert!(AgentConfigInput {
            endpoints: Some(vec![]),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .is_err());
    }

    // ---- the spec ----

    #[test]
    fn a_spec_is_normalized() {
        let spec = TaskSpec {
            task: "  do the thing  ".into(),
            url: Some("  ".into()),
            max_steps: Some(0),
            credentials: vec![],
        }
        .normalized()
        .unwrap();
        assert_eq!(spec.task, "do the thing");
        assert!(spec.url.is_none(), "a blank url means 'wherever it is'");
        assert_eq!(spec.max_steps, Some(DEFAULT_MAX_STEPS));

        let with_inline_url = TaskSpec {
            task: "Open https://amiunique.org/fingerprint and summarize the reported browser platform.".into(),
            url: None,
            max_steps: None,
            credentials: vec![],
        }
        .normalized()
        .unwrap();
        assert_eq!(
            with_inline_url.url.as_deref(),
            Some("https://amiunique.org/fingerprint")
        );

        assert!(TaskSpec {
            task: "   ".into(),
            ..Default::default()
        }
        .normalized()
        .is_err());
        assert!(TaskSpec {
            task: "x".repeat(MAX_TASK_BYTES + 1),
            ..Default::default()
        }
        .normalized()
        .is_err());
        assert!(TaskSpec {
            task: "x".into(),
            max_steps: Some(MAX_STEPS_CAP + 1),
            ..Default::default()
        }
        .normalized()
        .is_err());
    }

    // ---- the loop, against a scripted page and decider ----

    /// A page that never changes and records what was done to it.
    struct FakePage {
        actions: Arc<std::sync::Mutex<Vec<String>>>,
    }

    #[allow(clippy::manual_async_fn)]
    impl PageDriver for FakePage {
        fn observe(
            &self,
        ) -> impl std::future::Future<Output = Result<(PageSnapshot, RefTable), String>> + Send
        {
            async { Ok((snap(), RefTable::default())) }
        }
        fn navigate(
            &self,
            url: &str,
        ) -> impl std::future::Future<Output = Result<String, String>> + Send {
            let url = url.to_string();
            let actions = self.actions.clone();
            async move {
                actions.lock().unwrap().push(format!("navigate:{url}"));
                Ok(url)
            }
        }
        fn click(
            &self,
            _t: &RefTable,
            r: &str,
        ) -> impl std::future::Future<Output = Result<(), String>> + Send {
            let r = r.to_string();
            let actions = self.actions.clone();
            async move {
                actions.lock().unwrap().push(format!("click:{r}"));
                Ok(())
            }
        }
        fn fill(
            &self,
            _t: &RefTable,
            r: &str,
            v: &str,
        ) -> impl std::future::Future<Output = Result<(), String>> + Send {
            let (r, v) = (r.to_string(), v.to_string());
            let actions = self.actions.clone();
            async move {
                actions.lock().unwrap().push(format!("fill:{r}={v}"));
                Ok(())
            }
        }
        fn extract(
            &self,
            e: &str,
        ) -> impl std::future::Future<Output = Result<String, String>> + Send {
            let e = e.to_string();
            let actions = self.actions.clone();
            async move {
                actions.lock().unwrap().push(format!("extract:{e}"));
                Ok(format!("value-of-{e}"))
            }
        }
    }

    /// A decider reading from a script, so the loop's behaviour is the test.
    /// The script is chronological; an exhausted script is an error.
    struct Scripted(std::collections::VecDeque<Decision>);

    #[allow(clippy::manual_async_fn)]
    impl Decider for Scripted {
        fn next_action(
            &mut self,
            _page: &PageSnapshot,
            _history: &[StepRecord],
        ) -> impl std::future::Future<Output = Result<Decision, String>> + Send {
            async {
                self.0
                    .pop_front()
                    .ok_or_else(|| "script exhausted".to_string())
            }
        }
    }

    async fn run(script: Vec<Decision>, spec: TaskSpec) -> (TaskView, Vec<String>) {
        let page = Arc::new(FakePage {
            actions: Arc::new(std::sync::Mutex::new(Vec::new())),
        });
        let shared = Arc::new(TaskShared::new(ProfileId::new(), "t".into()));
        let mut decider = Scripted(script.into());
        drive_to_completion(&*page, &mut decider, &spec, &shared).await;
        let view = shared.view().await;
        let actions = page.actions.lock().unwrap().clone();
        (view, actions)
    }

    #[tokio::test]
    async fn a_scripted_task_clicks_fills_and_finishes() {
        let spec = TaskSpec {
            task: "t".into(),
            url: Some("https://start.test".into()),
            max_steps: Some(10),
            ..Default::default()
        }
        .normalized()
        .unwrap();
        let (view, actions) = run(
            vec![
                Decision::Click {
                    reference: "e1".into(),
                    thought: None,
                },
                Decision::Fill {
                    reference: "e1".into(),
                    value: "hello".into(),
                    thought: None,
                },
                Decision::Done {
                    result: "the answer".into(),
                },
            ],
            spec,
        )
        .await;

        assert_eq!(view.state, TaskState::Done);
        assert_eq!(view.result.as_deref(), Some("the answer"));
        // Step zero is the starting url; then click, fill, done.
        assert_eq!(
            actions,
            vec!["navigate:https://start.test", "click:e1", "fill:e1=hello",]
        );
        assert_eq!(view.steps.len(), 4, "start url + three decisions");
        assert_eq!(view.steps[0].action.kind(), "navigate");
        assert_eq!(view.steps[3].outcome, "task complete");
    }

    #[tokio::test]
    async fn an_extract_step_carries_its_value_into_the_history() {
        let spec = TaskSpec {
            task: "t".into(),
            url: None,
            max_steps: Some(4),
            ..Default::default()
        }
        .normalized()
        .unwrap();
        let (view, _actions) = run(
            vec![
                Decision::Extract {
                    expression: "document.title".into(),
                    thought: None,
                },
                Decision::Done {
                    result: "ok".into(),
                },
            ],
            spec,
        )
        .await;
        assert_eq!(view.steps[0].outcome, "value-of-document.title");
    }

    #[tokio::test]
    async fn the_step_budget_terminates_a_task_that_never_finishes() {
        let spec = TaskSpec {
            task: "t".into(),
            url: None,
            max_steps: Some(2),
            ..Default::default()
        }
        .normalized()
        .unwrap();
        let loop_forever = || Decision::Click {
            reference: "e1".into(),
            thought: None,
        };
        // Two clicks, then the budget is gone.
        let (view, actions) = run(vec![loop_forever(), loop_forever()], spec).await;
        assert_eq!(view.state, TaskState::Failed);
        assert!(
            view.error.unwrap().contains("step budget"),
            "a confused model must terminate on its own"
        );
        assert_eq!(actions.len(), 2);
    }

    #[tokio::test]
    async fn a_fail_decision_fails_the_task_with_the_models_reason() {
        let spec = TaskSpec {
            task: "t".into(),
            url: None,
            ..Default::default()
        }
        .normalized()
        .unwrap();
        let (view, _) = run(
            vec![Decision::Fail {
                reason: "the page wants a login".into(),
            }],
            spec,
        )
        .await;
        assert_eq!(view.state, TaskState::Failed);
        assert_eq!(view.error.as_deref(), Some("the page wants a login"));
    }

    #[tokio::test]
    async fn a_decider_error_fails_the_task_with_the_reason() {
        let spec = TaskSpec {
            task: "t".into(),
            url: None,
            ..Default::default()
        }
        .normalized()
        .unwrap();
        let page = FakePage {
            actions: Arc::new(std::sync::Mutex::new(Vec::new())),
        };
        let shared = Arc::new(TaskShared::new(ProfileId::new(), "t".into()));
        let mut decider = Scripted(vec![].into()); // empty script errors immediately
        let terminal = drive_to_completion(&page, &mut decider, &spec, &shared).await;
        assert!(matches!(terminal, Terminal::Failed(_)));
        assert_eq!(shared.view().await.state, TaskState::Failed);
    }

    #[tokio::test]
    async fn a_cancel_between_steps_stops_the_loop() {
        let spec = TaskSpec {
            task: "t".into(),
            url: None,
            ..Default::default()
        }
        .normalized()
        .unwrap();
        let page = FakePage {
            actions: Arc::new(std::sync::Mutex::new(Vec::new())),
        };
        let shared = Arc::new(TaskShared::new(ProfileId::new(), "t".into()));
        let mut decider = Scripted(vec![].into());
        shared.cancelled.store(true, Ordering::Relaxed);
        let terminal = drive_to_completion(&page, &mut decider, &spec, &shared).await;
        assert!(matches!(terminal, Terminal::Cancelled));
        assert_eq!(shared.view().await.state, TaskState::Cancelled);
    }

    // ---- the registry ----

    /// A runner with the pieces the registry needs and nothing that can start
    /// a browser: the launcher is never consulted unless a task gets past
    /// registration, and these tests do not let one.
    async fn runner() -> (AgentRunner, ProfileId) {
        let secrets = Arc::new(hollow_store::SecretBox::new(
            &hollow_store::MasterKey::from_bytes([7u8; 32]),
        ));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        let appearance = Arc::new(crate::appearance::Appearance::transient());
        let service = Arc::new(Service::new(conn, secrets, appearance));
        let dir = std::env::temp_dir().join(format!(
            "hollow-agent-runner-{}-{}",
            std::process::id(),
            Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let launcher = Arc::new(Launcher::new(&dir));
        let profile = service.create_profile("registry".into()).await.unwrap();
        (AgentRunner::new(launcher, service, dir), profile.id)
    }

    #[tokio::test]
    async fn one_live_task_per_profile() {
        let (runner, profile_id) = runner().await;
        // A live task planted the way the registry itself would: state Queued.
        let live = Arc::new(TaskShared::new(profile_id, "t".into()));
        runner.tasks.lock().await.insert(live.id, live.clone());

        let err = runner
            .start_with_decider(
                profile_id,
                TaskSpec {
                    task: "second".into(),
                    ..Default::default()
                },
                Scripted(vec![].into()),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, AgentError::TaskAlreadyRunning(_)));

        // Finish the live one, and a second start is fine again.
        live.finish(TaskState::Failed, Some("done for".into()))
            .await;
        let view = runner
            .start_with_decider(
                profile_id,
                TaskSpec {
                    task: "second".into(),
                    ..Default::default()
                },
                Scripted(vec![].into()),
            )
            .await
            .unwrap();
        assert_eq!(view.state, TaskState::Queued);

        let cancelled = runner.cancel(&view.id).await.unwrap();
        assert_eq!(cancelled.state, TaskState::Cancelled);
        assert!(
            runner.get(&view.id).await.is_ok(),
            "a cancelled task is still readable"
        );
        assert!(runner.get(&TaskId::new()).await.is_err());
    }

    #[tokio::test]
    async fn an_unknown_profile_cannot_start_a_task() {
        let (runner, _) = runner().await;
        assert!(matches!(
            runner
                .start_with_decider(
                    ProfileId::new(),
                    TaskSpec {
                        task: "t".into(),
                        ..Default::default()
                    },
                    Scripted(vec![].into()),
                )
                .await
                .unwrap_err(),
            AgentError::NoSuchProfile
        ));
    }

    /// The bar shows sentences, not error types. The two failures a user meets
    /// first - a second task on a busy profile, and a profile that has gone -
    /// must therefore read as instructions rather than as debug output.
    #[test]
    fn a_refusal_is_a_sentence_for_the_bar() {
        let busy = overlay_refusal(AgentError::TaskAlreadyRunning(TaskId::new().to_string()));
        assert!(busy.contains("already running"), "{busy}");
        assert!(
            !busy.contains(&TaskId::new().to_string()),
            "an id is noise in a strip at the bottom of a page: {busy}"
        );
        assert!(overlay_refusal(AgentError::NoSuchProfile).contains("no longer exists"));
        // A message that already names the problem is passed through as it is.
        assert_eq!(
            overlay_refusal(AgentError::BadRequest("the task is empty".into())),
            "the task is empty"
        );
    }

    #[test]
    fn security_hardening_guards_navigation_think_tags_thoughts_and_credentials() {
        // Navigate rejects non-http(s) URLs.
        let js_nav = Decision::Navigate {
            url: "javascript:alert(1)".into(),
            thought: None,
        };
        assert!(js_nav.validate().is_err());

        let file_nav = Decision::Navigate {
            url: "file:///etc/passwd".into(),
            thought: None,
        };
        assert!(file_nav.validate().is_err());

        // Overly long thoughts are rejected.
        let long_thought = Decision::Click {
            reference: "e1".into(),
            thought: Some("x".repeat(MAX_THOUGHT_BYTES + 1)),
        };
        assert!(long_thought.validate().is_err());

        // Unclosed <think> tag is rejected instead of parsing inner JSON.
        let unclosed = parse_decision(r#"<think>oops {"action":"done","result":"hi"}"#);
        assert!(unclosed.is_err());

        // Site credentials are only injected for matching hosts (or blank page).
        let creds = vec![SiteCredential {
            site: "https://app.example.com".into(),
            username: "alice".into(),
            password: "super-secret-password".into(),
        }];
        let mut s = snap();
        s.url = "https://evil.attacker.com/login".into();
        let on_attacker = build_user_message("log in", &[], &s, &creds);
        assert!(!on_attacker.contains("super-secret-password"));

        s.url = "https://sub.app.example.com/auth".into();
        let on_target = build_user_message("log in", &[], &s, &creds);
        assert!(on_target.contains("super-secret-password"));
    }
}
