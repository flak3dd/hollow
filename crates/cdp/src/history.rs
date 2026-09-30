//! History and tab navigation.
//!
//! The original verbs had exactly one navigation method, so an agent that
//! navigated somewhere and wanted to come back had no way to do it. That is not
//! a rare edge case: every search, every "back to the results" step, and every
//! "undo that" turn in an agent's plan needs it.

use std::time::Duration;

use crate::client::CdpClient;
use crate::error::{CdpError, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// One entry in the navigation history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: i64,
    pub url: String,
    pub title: String,
}

/// Which way to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Back,
    Forward,
}

impl CdpClient {
    /// The current session history, newest last.
    pub async fn history(&self) -> Result<Vec<HistoryEntry>> {
        let out = self.send("Page.getNavigationHistory", json!({})).await?;
        let entries = out
            .get("entries")
            .and_then(|e| e.as_array())
            .ok_or_else(|| CdpError::Protocol {
                method: "Page.getNavigationHistory".into(),
                message: "no entries in response".into(),
                code: crate::error::Code(None),
                data: None,
            })?;
        Ok(entries
            .iter()
            .map(|e| HistoryEntry {
                id: e.get("id").and_then(|v| v.as_i64()).unwrap_or_default(),
                url: e
                    .get("url")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .into(),
                title: e
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .into(),
            })
            .collect())
    }

    /// Steps back or forward one entry, waiting for the load event.
    ///
    /// History moves can be same-document (an in-page anchor, a `pushState`),
    /// in which case no load event fires. A short settle wait covers that case
    /// rather than reporting a timeout for a navigation that already worked.
    pub async fn go(&self, dir: Direction, timeout: Duration) -> Result<String> {
        let history = self.history().await?;
        let current = self
            .send("Page.getNavigationHistory", json!({}))
            .await?
            .get("currentIndex")
            .and_then(|v| v.as_i64())
            .unwrap_or_default();

        let target_index = match dir {
            Direction::Back => current - 1,
            Direction::Forward => current + 1,
        };
        if target_index < 0 || target_index as usize >= history.len() {
            return Err(CdpError::Protocol {
                method: "history".into(),
                message: format!("no entry to go {dir:?} from index {current}"),
                code: crate::error::Code(None),
                data: None,
            });
        }
        let entry = &history[target_index as usize];

        // Subscribed before the command, not after. A wait created as a future
        // and awaited afterwards only registers its subscription when it is
        // first polled - which is after the navigation has already fired the
        // event. That race is not theoretical: a cached page can finish loading
        // before the command's own response is read.
        let mut load = self.subscribe("Page.loadEventFired").await;
        self.send(
            "Page.navigateToHistoryEntry",
            json!({ "entryId": entry.id }),
        )
        .await?;
        // Best effort: a same-document move simply never fires this.
        let _ = tokio::time::timeout(timeout, load.recv()).await;
        Ok(entry.url.clone())
    }

    /// Reloads the current page.
    pub async fn reload(&self, ignore_cache: bool, timeout: Duration) -> Result<String> {
        let mut load = self.subscribe("Page.loadEventFired").await;
        self.send("Page.reload", json!({ "ignoreCache": ignore_cache }))
            .await?;
        let _ = tokio::time::timeout(timeout, load.recv()).await;
        self.current_url().await
    }

    /// Stops loading, as the browser's stop button would.
    pub async fn stop_loading(&self) -> Result<()> {
        self.send("Page.stopLoading", json!({})).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direction_serialises_for_the_wire() {
        assert_eq!(serde_json::to_string(&Direction::Back).unwrap(), "\"back\"");
        assert_eq!(
            serde_json::to_string(&Direction::Forward).unwrap(),
            "\"forward\""
        );
    }

    #[test]
    fn a_history_entry_survives_the_wire() {
        let e = HistoryEntry {
            id: 7,
            url: "https://example.com/a".into(),
            title: "A".into(),
        };
        let j = serde_json::to_string(&e).unwrap();
        let back: HistoryEntry = serde_json::from_str(&j).unwrap();
        assert_eq!(e, back);
    }
}
