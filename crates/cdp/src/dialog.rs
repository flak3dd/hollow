//! JavaScript dialog handling.
//!
//! # The problem
//!
//! `alert()`, `confirm()` and `prompt()` block the page's JavaScript thread
//! until something answers them. Until then the renderer is not processing
//! anything, so `Runtime.evaluate` returns nothing, a click never resolves, and
//! every subsequent call on that target sits until its own timeout. From the
//! outside it looks exactly like a slow site.
//!
//! For a human this is a dialog to read. For an autonomous agent it is a
//! deadlock it cannot see its way out of, and the usual outcome is a session
//! that times out on every remaining step. Handling dialogs is therefore not
//! an optimisation; without it there is a whole class of page that simply
//! cannot be automated.
//!
//! # The policy
//!
//! [`DialogPolicy::Accept`] answers automatically and records what was asked.
//! [`DialogPolicy::Dismiss`] refuses. Either way the call is recorded, because
//! "the page asked to confirm and the gateway said yes" is exactly the event an
//! operator needs in an audit log afterwards - a silent auto-accept is how an
//! agent deletes an account.

use std::sync::{Arc, Mutex};

use crate::client::{CdpClient, EventHandler};
use crate::error::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// A dialog the page opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dialog {
    /// `alert`, `confirm`, `prompt`, or `beforeunload`.
    pub kind: String,
    pub message: String,
    /// Default prompt value, for `prompt`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_prompt: Option<String>,
    /// Whether the page supplied its own handler.
    pub has_browser_handler: bool,
}

/// A dialog, and what the gateway did about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogRecord {
    pub dialog: Dialog,
    pub accepted: bool,
    /// The text supplied to a `prompt`, when one was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_text: Option<String>,
    /// Monotonic counter, so a log reader can order records across sessions.
    pub seq: u64,
}

/// What to do when a dialog appears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DialogPolicy {
    /// Answer "OK". Keeps the session alive.
    #[default]
    Accept,
    /// Answer "Cancel".
    Dismiss,
    /// Do not answer. The page stays blocked, which is only useful when
    /// something outside this session is going to answer it.
    Manual,
}

impl DialogPolicy {
    fn accepts(&self) -> Option<bool> {
        match self {
            DialogPolicy::Accept => Some(true),
            DialogPolicy::Dismiss => Some(false),
            DialogPolicy::Manual => None,
        }
    }
}

/// Watches one target for dialogs and answers them.
///
/// A background task owns the subscription, so the answer is sent from
/// wherever the event lands rather than from whichever call happens to be
/// blocked waiting for it - which, for a blocking dialog, is nowhere.
pub struct DialogWatcher {
    log: Arc<Mutex<Vec<DialogRecord>>>,
}

impl DialogWatcher {
    /// Starts handling dialogs on `client`.
    ///
    /// The returned watcher is the handle used to read the log; the task runs
    /// until the connection dies.
    ///
    /// Async, and the subscription is taken *here* rather than inside the
    /// spawned task. If the task subscribed for itself, `spawn` would return
    /// before that had happened, and a dialog opening in the gap would be
    /// dropped on the floor - leaving the page blocked forever with no record of
    /// why. Taking the handler before returning means the guarantee holds the
    /// moment this future resolves: every subsequent call is covered.
    pub async fn spawn(
        client: &CdpClient,
        policy: DialogPolicy,
        prompt_text: Option<String>,
    ) -> Self {
        let log = Arc::new(Mutex::new(Vec::new()));
        let w = Self { log: log.clone() };

        // Subscribed on this task, handed to the worker.
        let events: EventHandler = client.subscribe("Page.javascriptDialogOpening").await;

        let task_client = client.clone();
        let task_log = log.clone();
        tokio::spawn(async move {
            DialogWatcher::run(task_client, events, policy, prompt_text, task_log).await;
        });
        w
    }

    async fn run(
        client: CdpClient,
        mut events: EventHandler,
        policy: DialogPolicy,
        prompt_text: Option<String>,
        log: Arc<Mutex<Vec<DialogRecord>>>,
    ) {
        let mut seq: u64 = 0;
        loop {
            let ev = match events.recv().await {
                Some(e) => e,
                // The connection closed, so the task ends with it. Nothing left
                // to guard.
                None => return,
            };

            let dialog = Dialog {
                kind: ev
                    .params
                    .get("type")
                    .and_then(|t| t.as_str())
                    .unwrap_or("alert")
                    .to_string(),
                message: ev
                    .params
                    .get("message")
                    .and_then(|m| m.as_str())
                    .unwrap_or_default()
                    .to_string(),
                default_prompt: ev
                    .params
                    .get("defaultPrompt")
                    .and_then(|p| p.as_str())
                    .map(str::to_string),
                has_browser_handler: ev
                    .params
                    .get("hasBrowserHandler")
                    .and_then(|h| h.as_bool())
                    .unwrap_or(false),
            };

            let accepted = match policy.accepts() {
                Some(accept) => {
                    if let Err(e) = client
                        .send(
                            "Page.handleJavaScriptDialog",
                            json!({
                                "accept": accept,
                                "promptText": prompt_text.clone().unwrap_or_default(),
                            }),
                        )
                        .await
                    {
                        // A failed answer usually means the dialog was already
                        // gone, or the target navigated. Neither is worth
                        // tearing the watcher down for.
                        tracing::debug!(error = %e, "could not answer dialog");
                    }
                    accept
                }
                None => false,
            };

            seq += 1;
            tracing::debug!(seq, accepted, kind = %dialog.kind, "dialog handled");
            log.lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(DialogRecord {
                    dialog,
                    accepted,
                    prompt_text: prompt_text.clone(),
                    seq,
                });
        }
    }

    /// Every dialog seen so far, oldest first.
    pub fn records(&self) -> Vec<DialogRecord> {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// How many dialogs have been seen.
    pub fn count(&self) -> usize {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// The most recent dialog, if any.
    pub fn last(&self) -> Option<DialogRecord> {
        self.log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last()
            .cloned()
    }
}

impl CdpClient {
    /// Enables dialog events. Required before a [`DialogWatcher`] sees anything.
    pub async fn enable_dialogs(&self) -> Result<()> {
        self.send("Page.enable", json!({})).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policies_decide_whether_to_answer() {
        assert_eq!(DialogPolicy::Accept.accepts(), Some(true));
        assert_eq!(DialogPolicy::Dismiss.accepts(), Some(false));
        // Manual deliberately answers nothing; the page stays blocked.
        assert_eq!(DialogPolicy::Manual.accepts(), None);
    }

    #[test]
    fn the_default_policy_keeps_a_session_alive() {
        // Accepting is the default because the alternative is a wedged session,
        // and every dialog is recorded regardless.
        assert_eq!(DialogPolicy::default(), DialogPolicy::Accept);
    }

    #[test]
    fn a_fresh_watcher_has_seen_nothing() {
        let w = DialogWatcher {
            log: Arc::new(Mutex::new(Vec::new())),
        };
        assert_eq!(w.count(), 0);
        assert!(w.last().is_none());
        assert!(w.records().is_empty());
    }

    #[test]
    fn records_keep_their_order() {
        let w = DialogWatcher {
            log: Arc::new(Mutex::new(Vec::new())),
        };
        for (i, msg) in ["first", "second", "third"].iter().enumerate() {
            w.log.lock().unwrap().push(DialogRecord {
                dialog: Dialog {
                    kind: "confirm".into(),
                    message: (*msg).into(),
                    default_prompt: None,
                    has_browser_handler: false,
                },
                accepted: true,
                prompt_text: None,
                seq: i as u64 + 1,
            });
        }
        let msgs: Vec<_> = w.records().into_iter().map(|r| r.dialog.message).collect();
        assert_eq!(msgs, vec!["first", "second", "third"]);
        assert_eq!(w.last().unwrap().dialog.message, "third");
    }
}
