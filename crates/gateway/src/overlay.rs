//! The in-page agent bar: a task field, in the browser the task runs in.
//!
//! # Why it is injected rather than an extension
//!
//! A Chrome extension is the other way to put UI on every page, and it is the
//! wrong one here. `--load-extension` is a startup flag, so the extension
//! would have to be installed before the browser starts and would then be
//! shared by every profile in the data root - every bar would have to discover
//! *which* profile it is in. And a content script is a second thing to keep
//! versioned against the browser. The watcher in [`super::overrides`] already
//! attaches to every target a launch produces, with `waitForDebuggerOnStart`,
//! which is exactly the moment before a page's first script runs; one more
//! set of commands on that session puts the bar in, and it is per session, so
//! it knows its profile by construction.
//!
//! # Why a binding rather than a fetch
//!
//! The obvious implementation is for the bar to `fetch` the API. It cannot,
//! for two reasons that compound:
//!
//! * **The token.** The bar runs in the page's world on somebody else's
//!   origin. A `fetch` would need the bearer token, and a token in a page's
//!   JavaScript is a token any script on that page can read - one hostile site
//!   and the whole API (every cookie, every profile) is the site's.
//! * **CORS.** The API sends no CORS headers on purpose, so the preflight
//!   alone would refuse the request.
//!
//! So the page never talks to the API at all. [`BINDING`] is a function the
//! *browser* puts on `window` when the session calls `Runtime.addBinding`; when
//! the page calls it, Chrome sends `Runtime.bindingCalled` down the watcher's
//! own connection, and Rust forwards the text to the task registry in-process.
//! Nothing is exposed to the page, and nothing crosses an origin.
//!
//! # What a page can and cannot do with it
//!
//! A page can call the binding itself, as often as it likes. That is a
//! nuisance and not a hole: the task text is capped, the registry refuses a
//! second live task on one profile, and one call is a pair of CDP round trips
//! on the user's own machine. The reverse channel ([`STATUS_FN`]) carries text
//! only and is rendered with `textContent`, so a page that calls it cannot
//! make the bar render markup.

use hollow_cdp::CdpClient;
use hollow_core::ProfileId;
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};

/// The CDP binding the page calls to start a task.
///
/// A name rather than an inline string because both sides of the wire have to
/// agree on it: the browser matches the page's call to the session that added
/// the binding, and the watcher matches the event back.
pub const BINDING: &str = "__hollowRun";

/// The page function the Rust side calls with the outcome of a start.
pub const STATUS_FN: &str = "__hollowOverlayStatus";

/// Longest task the bar will forward, in bytes.
///
/// Matches the API's own limit so the bar's refusal and the task registry's
/// refusal read the same. Kept local rather than imported because the gateway
/// sits below the API and must not depend on it.
pub const MAX_TASK_BYTES: usize = 4096;

/// Longest starting URL the bar will forward, in bytes.
const MAX_URL_BYTES: usize = 2048;

const SCRIPT: &str = include_str!("overlay.js");

/// The placeholder the script ships with, replaced by [`script`].
///
/// A whole statement rather than a bare marker so the file stays valid
/// JavaScript on its own - it can be opened, run, and read without a
/// substitution step.
const CONFIG_PLACEHOLDER: &str = "/*__HOLLOW_OVERLAY_CONFIG__*/ { label: \"Agent\" }";

/// Which profile a bar belongs to, and what to call it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overlay {
    pub profile: ProfileId,
    /// The profile's name, shown in the bar so a user with several browsers
    /// open can tell which one a task is about to be started on.
    pub label: String,
}

impl Overlay {
    pub fn new(profile: ProfileId, label: impl Into<String>) -> Self {
        Self {
            profile,
            label: label.into(),
        }
    }
}

/// A task the bar started, on its way to the task registry.
///
/// The `reply` half is what makes the bar usable rather than mysterious: a
/// start that is refused (no endpoint configured, a task already live) has to
/// say so where the user is looking, or the bar looks broken.
#[derive(Debug)]
pub struct OverlayRun {
    pub profile: ProfileId,
    pub task: String,
    /// The page the user was on, forwarded as the task's starting point.
    /// `None` when the tab named no page of its own (`about:blank`).
    pub url: Option<String>,
    /// `Ok(message)` accepted, `Err(message)` refused. Either way the text is
    /// shown in the bar.
    pub reply: oneshot::Sender<Result<String, String>>,
}

/// Why a bar's call did not become a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchError {
    /// The payload was not this bar's JSON, or the task was empty or too long.
    Malformed,
    /// The bar was rendered for a browser whose owner is not listening - the
    /// API that started this watcher has gone away.
    RunnerGone,
}

impl DispatchError {
    /// The sentence the bar shows.
    pub fn message(self) -> &'static str {
        match self {
            DispatchError::Malformed => "That task was empty or too long.",
            DispatchError::RunnerGone => "Hollow is not accepting tasks right now.",
        }
    }
}

/// The rendered bar, plus the channel its tasks are sent on.
///
/// Held by the watcher for the life of the browser: the [`Overlay`] is what
/// the script is built from, and the sender is what makes a Run button do
/// something.
#[derive(Debug, Clone)]
pub struct OverlayTap {
    overlay: Overlay,
    runs: mpsc::UnboundedSender<OverlayRun>,
}

impl OverlayTap {
    pub fn new(overlay: Overlay, runs: mpsc::UnboundedSender<OverlayRun>) -> Self {
        Self { overlay, runs }
    }

    pub fn overlay(&self) -> &Overlay {
        &self.overlay
    }

    /// Turns a binding payload into a task handed to the registry.
    ///
    /// Returns the receiver of the bar's answer rather than the answer, so the
    /// caller can report back on the page's own session without holding the
    /// watcher's loop while a task registers.
    pub fn dispatch(
        &self,
        payload: &str,
    ) -> Result<oneshot::Receiver<Result<String, String>>, DispatchError> {
        let (task, url) = parse_payload(payload).ok_or(DispatchError::Malformed)?;
        let (reply, answer) = oneshot::channel();
        self.runs
            .send(OverlayRun {
                profile: self.overlay.profile,
                task,
                url,
                reply,
            })
            .map_err(|_| DispatchError::RunnerGone)?;
        Ok(answer)
    }
}

/// The script for one bar, with the profile's label baked in.
///
/// The label is JSON-encoded rather than quoted by hand, because it is a
/// user-supplied name and the substitution lands inside a string literal: a
/// profile called `Bob's "work"` has to arrive as data, not as a syntax error.
pub fn script(overlay: &Overlay) -> String {
    if SCRIPT.matches(CONFIG_PLACEHOLDER).count() != 1 {
        // Unreachable unless the script is edited, and asserted here rather
        // than left to produce a bar labelled "Agent" with no complaint.
        tracing::error!(
            "the overlay script's config placeholder moved; injecting the default label"
        );
        return SCRIPT.to_string();
    }
    let config = json!({ "label": overlay.label }).to_string();
    SCRIPT.replacen(
        CONFIG_PLACEHOLDER,
        &format!("/*__HOLLOW_OVERLAY_CONFIG__*/ {config}"),
        1,
    )
}

/// Reads a binding payload: `{"task": "...", "url": "..."}`.
///
/// Anything that is not that shape is `None` rather than an error with a
/// reason, because the only caller that could act on the reason is the bar,
/// and the bar's own message is a fixed sentence.
fn parse_payload(payload: &str) -> Option<(String, Option<String>)> {
    let value: Value = serde_json::from_str(payload).ok()?;
    let task = value.get("task")?.as_str()?.trim().to_string();
    if task.is_empty() || task.len() > MAX_TASK_BYTES {
        return None;
    }
    let url = value
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|u| !u.is_empty() && u.len() <= MAX_URL_BYTES)
        .map(str::to_string);
    Some((task, url))
}

/// Puts the bar into one attached page target.
///
/// Three commands, in this order and for these reasons:
///
/// 1. `Runtime.enable` - `Runtime.bindingCalled` is a Runtime event, and a
///    session that never enabled the domain does not receive it. The binding
///    installs either way, which is what makes the omission easy to miss: the
///    bar would work for the page and never reach Rust.
/// 2. `Runtime.addBinding` - the page's only outbound channel. Registered on
///    the target, so it survives navigation.
/// 3. `Page.addScriptToEvaluateOnNewDocument` - the bar after *every*
///    navigation, not just this document. The target is usually paused for a
///    debugger at this point (`waitForDebuggerOnStart`), which is what makes
///    the registration land before the first page script rather than racing it.
///
/// Then one `Runtime.evaluate` for the document the tab is already showing:
/// the first page of a launch, and every tab that existed before the watcher
/// attached, was loaded long before any of this ran.
pub async fn install(
    client: &CdpClient,
    session: &str,
    overlay: &Overlay,
) -> hollow_cdp::Result<()> {
    let _ = client
        .send_in_session(session, "Page.enable", json!({}))
        .await;
    client
        .send_in_session(session, "Runtime.enable", json!({}))
        .await?;
    client
        .send_in_session(session, "Runtime.addBinding", json!({ "name": BINDING }))
        .await?;
    let source = script(overlay);
    client
        .send_in_session(
            session,
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": source }),
        )
        .await?;
    Ok(())
}

/// Evaluates the overlay script in the tab's current document after
/// `Runtime.runIfWaitingForDebugger` has released the target.
pub async fn evaluate_current(
    client: &CdpClient,
    session: &str,
    overlay: &Overlay,
) -> hollow_cdp::Result<()> {
    let source = script(overlay);
    client
        .send_in_session(
            session,
            "Runtime.evaluate",
            json!({ "expression": source, "returnByValue": false }),
        )
        .await?;
    Ok(())
}

/// Says how a start went, in the bar that asked.
///
/// Best effort by design: the task is already registered when this runs, and a
/// failure to draw a sentence on a page must not be mistaken for a failure to
/// start. The status call is guarded in the page, so a tab that navigated away
/// between the click and the answer simply drops it.
pub async fn report(client: &CdpClient, session: &str, ok: bool, message: &str) {
    let payload = json!({ "ok": ok, "message": message }).to_string();
    let expression = format!("window.{STATUS_FN} && window.{STATUS_FN}({payload})");
    if let Err(e) = client
        .send_in_session(
            session,
            "Runtime.evaluate",
            json!({ "expression": expression, "returnByValue": false }),
        )
        .await
    {
        tracing::debug!(session, error = %e, "could not report a task outcome to the bar");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overlay(label: &str) -> Overlay {
        Overlay::new(ProfileId::new(), label)
    }

    /// The label has to reach the bar, or a user with three browsers open has
    /// no way to tell which one is about to be driven.
    #[test]
    fn the_script_carries_the_profile_label() {
        let s = script(&overlay("Research"));
        assert!(s.contains("\"label\":\"Research\""), "{s}");
        // The placeholder's own default must not survive alongside it.
        assert!(!s.contains("label: \"Agent\""));
    }

    /// A profile name is user input, and it lands inside a string literal in
    /// the injected script. A quote in the name must not end that literal.
    #[test]
    fn a_label_with_quotes_is_encoded_as_data() {
        let label = "Bob's \"work\" </script>";
        let s = script(&overlay(label));
        let expected = json!({ "label": label }).to_string();
        assert!(s.contains(&expected), "{s}");
    }

    /// A task is trimmed, and its optional URL is either a usable string or
    /// absent - never an empty one that the task's start would navigate to.
    #[test]
    fn a_payload_supplies_a_task_and_a_optional_url() {
        let (task, url) = parse_payload(r#"{"task":"  open the cart  ","url":"https://a.test/x"}"#)
            .expect("payload");
        assert_eq!(task, "open the cart");
        assert_eq!(url.as_deref(), Some("https://a.test/x"));

        let (task, url) = parse_payload(r#"{"task":"open the cart"}"#).expect("payload");
        assert_eq!(task, "open the cart");
        assert_eq!(url, None);

        let (_, url) = parse_payload(r#"{"task":"t","url":"   "}"#).expect("payload");
        assert_eq!(url, None, "a blank url is not a target");
    }

    /// Junk from a page - any page can call the binding - is refused rather
    /// than turned into a task.
    #[test]
    fn a_payload_that_is_not_a_task_is_refused() {
        assert!(parse_payload("not json").is_none());
        assert!(parse_payload(r#"{"url":"https://a.test"}"#).is_none());
        assert!(parse_payload(r#"{"task":""}"#).is_none());
        assert!(parse_payload(r#"{"task":"   "}"#).is_none());
        assert!(parse_payload(r#"{"task":42}"#).is_none());
    }

    /// The cap is the API's, so a bar that accepts a task is a task the
    /// registry will accept.
    #[test]
    fn a_task_over_the_cap_is_refused() {
        let long = "x".repeat(MAX_TASK_BYTES + 1);
        assert!(parse_payload(&json!({ "task": long }).to_string()).is_none());
        let fits = "x".repeat(MAX_TASK_BYTES);
        assert!(parse_payload(&json!({ "task": fits }).to_string()).is_some());
    }

    /// The message the bar shows for a refusal comes from the failure, not
    /// from the task, so a page cannot choose what the bar says.
    #[test]
    fn a_refusal_has_its_own_sentence() {
        assert!(!DispatchError::Malformed.message().is_empty());
        assert!(!DispatchError::RunnerGone.message().is_empty());
    }

    /// A dispatch hands the registry the profile the bar was rendered for, and
    /// the answer travels back to the bar.
    #[tokio::test]
    async fn a_dispatch_reaches_the_registry_and_the_answer_comes_back() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let tap = OverlayTap::new(overlay("Research"), tx);
        let answer = tap
            .dispatch(r#"{"task":"open the cart","url":"https://a.test/"}"#)
            .expect("dispatched");

        let run = rx.recv().await.expect("a run");
        assert_eq!(run.profile, tap.overlay().profile);
        assert_eq!(run.task, "open the cart");
        assert_eq!(run.url.as_deref(), Some("https://a.test/"));
        run.reply.send(Ok("Started.".into())).expect("reply");

        assert_eq!(answer.await.expect("answer"), Ok("Started.".to_string()));
    }

    /// A watcher whose owner has gone says so instead of dropping the task
    /// silently.
    #[test]
    fn a_dispatch_without_a_listener_is_refused() {
        let (tx, rx) = mpsc::unbounded_channel();
        drop(rx);
        let tap = OverlayTap::new(overlay("Research"), tx);
        assert_eq!(
            tap.dispatch(r#"{"task":"t"}"#).unwrap_err(),
            DispatchError::RunnerGone
        );
    }
}
