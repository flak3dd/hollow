//! Waiting primitives.
//!
//! # Why this module exists
//!
//! `Page.loadEventFired` is the only synchronisation the original verbs had, and
//! it is the wrong one to build an agent on. A single-page app fires it once,
//! early, and then renders for the next few hundred milliseconds; a login flow
//! that navigates and then waits for a spinner to disappear never sees it again.
//! An agent that clicks on a fixed cadence against a page it is guessing about
//! produces a stream of confident wrong answers, and a wrong answer is more
//! expensive than an honest timeout.
//!
//! So every wait here is *condition-based*: poll an observable, return when it
//! holds. Polling costs a round trip, which is why [`POLL_INTERVAL`] is not
//! zero, but it is correct against pages that never fire a load event and does
//! not require having subscribed before the interesting thing started.

use std::time::{Duration, Instant};

use crate::client::{CdpClient, EventHandler};
use crate::error::{CdpError, Result};
use crate::locate::Locator;
use crate::locate::Resolution;
use serde_json::{json, Value};

/// How often a polled condition is re-checked.
///
/// 50ms is below the threshold where a person notices a lag and above the point
/// where a poll loop starves the renderer. Waiting for something is nearly
/// always dominated by the page's own latency, so the interval contributes
/// little to total time and a great deal to wasted round trips.
pub const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// What to wait for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitFor {
    /// A locator resolving to exactly one element.
    Selector(Locator),
    /// Literal text present in the rendered page.
    Text(String),
    /// A `load` event.
    Load,
    /// No in-flight network requests for a quiet period.
    NetworkIdle {
        /// How long the network must be quiet before this counts as idle.
        quiet_for: Duration,
    },
}

/// What ended a wait, and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitOutcome {
    /// The selector that matched, when waiting on one.
    pub resolution: Option<Resolution>,
    /// Whether the wait succeeded. A failed wait is a value, not an error, so a
    /// caller can branch on it without exception handling; `wait_for` only
    /// errors when the connection itself is unusable.
    pub satisfied: bool,
    /// How long the wait actually took.
    pub elapsed: Duration,
    /// In-flight requests at the moment of return, for the network case.
    pub in_flight: Option<usize>,
}

impl CdpClient {
    /// Enables the protocol domains the agent-facing verbs need.
    ///
    /// Separate from [`crate::verbs::CdpClient::setup`] because the original
    /// pair is all the existing verbs need, and turning on `Network` and
    /// `Target` for every caller would add event traffic they never read.
    pub async fn enable_agent_domains(&self) -> Result<()> {
        self.send("Network.enable", json!({})).await?;
        self.send("Target.setDiscoverTargets", json!({ "discover": true }))
            .await?;
        Ok(())
    }

    /// Waits for a condition, or times out.
    ///
    /// A timeout is `satisfied: false`, not an error. The distinction matters:
    /// "the element never appeared" is a normal, expected answer that an agent
    /// needs to reason about and report, whereas "the connection died" means
    /// every subsequent call will fail too.
    pub async fn wait_until(&self, condition: &WaitFor, timeout: Duration) -> Result<WaitOutcome> {
        let started = Instant::now();

        match condition {
            WaitFor::Selector(loc) => {
                let deadline = started + timeout;
                loop {
                    // A miss or an ambiguity is not a failure; only a dead
                    // connection is. Both simply mean "not yet".
                    if let Ok(resolution) = self.resolve(loc).await {
                        return Ok(WaitOutcome {
                            resolution: Some(resolution),
                            satisfied: true,
                            elapsed: started.elapsed(),
                            in_flight: None,
                        });
                    }
                    if self.is_poisoned() {
                        return Err(CdpError::ConnectionClosed {
                            method: "wait_for(selector)".into(),
                        });
                    }
                    if Instant::now() >= deadline {
                        return Ok(WaitOutcome {
                            resolution: None,
                            satisfied: false,
                            elapsed: started.elapsed(),
                            in_flight: None,
                        });
                    }
                    tokio::time::sleep(POLL_INTERVAL).await;
                }
            }

            WaitFor::Text(needle) => {
                let deadline = started + timeout;
                loop {
                    if self.page_contains_text(needle).await.unwrap_or(false) {
                        return Ok(WaitOutcome {
                            resolution: None,
                            satisfied: true,
                            elapsed: started.elapsed(),
                            in_flight: None,
                        });
                    }
                    if self.is_poisoned() {
                        return Err(CdpError::ConnectionClosed {
                            method: "wait_for(text)".into(),
                        });
                    }
                    if Instant::now() >= deadline {
                        return Ok(WaitOutcome {
                            resolution: None,
                            satisfied: false,
                            elapsed: started.elapsed(),
                            in_flight: None,
                        });
                    }
                    tokio::time::sleep(POLL_INTERVAL).await;
                }
            }

            WaitFor::Load => {
                let outcome = self.wait_for("Page.loadEventFired", timeout).await;
                let satisfied = outcome.is_ok();
                if !satisfied {
                    // Report which URL we are actually on. A wait that timed out
                    // on the wrong page is a different problem from one that
                    // timed out on a redirect loop, and only the URL says which.
                    let landed = self.current_url().await.unwrap_or_default();
                    tracing::debug!(%landed, "load wait timed out");
                }
                Ok(WaitOutcome {
                    resolution: None,
                    satisfied,
                    elapsed: started.elapsed(),
                    in_flight: None,
                })
            }

            WaitFor::NetworkIdle { quiet_for } => {
                self.wait_for_network_idle(*quiet_for, timeout, started)
                    .await
            }
        }
    }

    /// Whether the rendered page contains `needle`.
    ///
    /// Reads `innerText` rather than `textContent` so that a string present only
    /// in a hidden element, a `display:none` template, or a `<script>` body does
    /// not count as visible. An agent asking "is there a Sign in button" means
    /// something a person could see.
    pub async fn page_contains_text(&self, needle: &str) -> Result<bool> {
        let escaped = json!(needle).to_string();
        let out = self
            .evaluate(&format!(
                r#"(() => {{
                     const n = {escaped};
                     const t = (document.body && document.body.innerText) || '';
                     return t.indexOf(n) !== -1;
                   }})()"#
            ))
            .await?;
        Ok(out.value.as_ref().and_then(Value::as_bool).unwrap_or(false))
    }

    /// Waits until no request has been in flight for `quiet_for`.
    ///
    /// Counts requests rather than sampling a timer, so a page that streams
    /// slowly never registers as idle. Subscribing after requests are already
    /// running would miss them entirely, which is why this enables the domain
    /// first and tolerates the gap: a request that started before the
    /// subscription is invisible, and the honest way to handle that is to
    /// require a quiet period rather than report instantaneous idleness.
    async fn wait_for_network_idle(
        &self,
        quiet_for: Duration,
        timeout: Duration,
        started: Instant,
    ) -> Result<WaitOutcome> {
        // Idempotent; a second call on an enabled domain is a no-op.
        if let Err(e) = self.send("Network.enable", json!({})).await {
            tracing::debug!(error = %e, "Network.enable failed; network idle will be approximate");
        }

        let mut sent: EventHandler = self.subscribe("Network.requestWillBeSent").await;
        let mut done: EventHandler = self.subscribe("Network.loadingFinished").await;
        let mut failed: EventHandler = self.subscribe("Network.loadingFailed").await;

        let mut in_flight: i64 = 0;
        let deadline = started + timeout;
        // When the count last fell to zero. Not "when the last request started",
        // which is the subtle version of this bug: a request that takes ten
        // seconds and then completes would satisfy a 500ms quiet period instantly
        // on the tick after it finishes, and the caller would get "idle" with the
        // page still rendering.
        let mut quiet_since = Instant::now();

        loop {
            // A short tick rather than a long select: events arrive
            // continuously on a busy page, and a `select` biased toward the
            // timeout would starve them.
            let tick = tokio::time::sleep(POLL_INTERVAL);
            tokio::select! {
                ev = sent.recv() => match ev {
                    Some(_) => { in_flight += 1; }
                    None => return Err(CdpError::ConnectionClosed { method: "wait_for(network_idle)".into() }),
                },
                ev = done.recv() => if ev.is_some() { in_flight -= 1; },
                ev = failed.recv() => if ev.is_some() { in_flight -= 1; },
                _ = tick => {}
            }

            let now = Instant::now();
            let in_flight = in_flight.max(0) as usize;
            if in_flight == 0 {
                if quiet_since.elapsed() >= quiet_for {
                    return Ok(WaitOutcome {
                        resolution: None,
                        satisfied: true,
                        elapsed: started.elapsed(),
                        in_flight: Some(in_flight),
                    });
                }
            } else {
                quiet_since = now;
            }

            if self.is_poisoned() {
                return Err(CdpError::ConnectionClosed {
                    method: "wait_for(network_idle)".into(),
                });
            }
            if Instant::now() >= deadline {
                return Ok(WaitOutcome {
                    resolution: None,
                    satisfied: false,
                    elapsed: started.elapsed(),
                    in_flight: Some(in_flight),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_poll_interval_is_not_busy_spinning() {
        // A zero or sub-millisecond interval turns a wait into a spin loop that
        // competes with the renderer for the same core it is waiting on.
        assert!(POLL_INTERVAL >= Duration::from_millis(10));
    }

    #[test]
    fn wait_conditions_are_comparable() {
        // Used by the gateway to deduplicate identical pending waits.
        assert_eq!(WaitFor::Text("hi".into()), WaitFor::Text("hi".into()));
        assert_ne!(WaitFor::Text("hi".into()), WaitFor::Text("bye".into()));
        assert_eq!(WaitFor::Load, WaitFor::Load);
    }

    #[test]
    fn network_idle_carries_its_own_quiet_period() {
        let w = WaitFor::NetworkIdle {
            quiet_for: Duration::from_millis(500),
        };
        assert_ne!(
            w,
            WaitFor::NetworkIdle {
                quiet_for: Duration::from_millis(100)
            }
        );
    }

    #[test]
    fn a_needle_is_passed_as_a_json_literal() {
        // If this ever stopped being a JSON string, a needle containing a
        // quote or a backslash would break out of the expression and execute.
        // This is the property the interpolation is there to guarantee.
        let nasty = r#""); alert(1); ("#;
        let escaped = json!(nasty).to_string();
        assert!(escaped.contains("\\\")"), "not escaped: {escaped}");
        assert!(
            !escaped.contains("; alert(1); \""),
            "raw code survived: {escaped}"
        );
    }
}
