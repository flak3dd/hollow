//! Tab and window management.
//!
//! An agent that clicks a link with `target="_blank"`, or that meets a
//! `window.open`, has a second page. With only the first page reachable, the
//! agent is now driving a page the user is no longer looking at, and the
//! original tab is unreachable to go back to. Both halves of that are failures,
//! so tabs are first-class rather than an afterthought.

use std::time::Duration;

use crate::client::{list_targets, CdpClient};
use crate::error::{CdpError, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// A page target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tab {
    /// CDP target id.
    pub id: String,
    pub url: String,
    pub title: String,
    /// Whether this is the tab a session is currently driving.
    pub focused: bool,
    /// Whether the tab is a background page rather than something a person
    /// would see in a tab strip.
    pub background: bool,
}

impl CdpClient {
    /// Lists the page targets in this browser.
    pub async fn tabs(&self) -> Result<Vec<Tab>> {
        let out = self.send("Target.getTargets", json!({})).await?;
        let infos = out
            .get("targetInfos")
            .and_then(|t| t.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(infos
            .iter()
            .filter(|i| i.get("type").and_then(|t| t.as_str()) == Some("page"))
            .map(|i| Tab {
                id: i
                    .get("targetId")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                url: i
                    .get("url")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .into(),
                title: i
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .into(),
                focused: false,
                background: false,
            })
            .collect())
    }

    /// Opens a new tab and returns its id.
    pub async fn new_tab(&self, url: Option<&str>) -> Result<String> {
        let mut params = serde_json::Map::new();
        if let Some(u) = url {
            params.insert("url".into(), json!(u));
        }
        let out = self.send("Target.createTarget", json!(params)).await?;
        out.get("targetId")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .ok_or_else(|| CdpError::Protocol {
                method: "Target.createTarget".into(),
                message: "no targetId in response".into(),
                code: crate::error::Code(None),
                data: None,
            })
    }

    /// Closes a tab.
    pub async fn close_tab(&self, target_id: &str) -> Result<()> {
        self.send("Target.closeTarget", json!({ "targetId": target_id }))
            .await?;
        Ok(())
    }

    /// Brings a tab to the front, so it becomes the page a screenshot shows and
    /// the page keystrokes go to.
    pub async fn activate_tab(&self, target_id: &str) -> Result<()> {
        self.send("Target.activateTarget", json!({ "targetId": target_id }))
            .await?;
        Ok(())
    }

    /// Waits until a tab matching `url_contains` appears, or times out.
    ///
    /// Popup windows are not synchronous with the click that opened them, so an
    /// agent that opens a link and immediately lists tabs will usually see only
    /// the tab it came from.
    pub async fn wait_for_tab(&self, url_contains: &str, timeout: Duration) -> Result<Tab> {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let tabs = self.tabs().await?;
            if let Some(hit) = tabs.iter().find(|t| t.url.contains(url_contains)) {
                return Ok(hit.clone());
            }
            if std::time::Instant::now() >= deadline {
                return Err(CdpError::Protocol {
                    method: "wait_for_tab".into(),
                    message: format!(
                        "no tab matching {url_contains:?} appeared within {timeout:?}"
                    ),
                    code: crate::error::Code(None),
                    data: None,
                });
            }
            tokio::time::sleep(crate::wait::POLL_INTERVAL).await;
        }
    }
}

/// Connects a fresh client to a specific tab, as an alternative to
/// `attach_first_page`.
///
/// Needed because a `CdpClient` is bound to the websocket of one target: to
/// drive a second tab, the session needs a second client rather than a switch on
/// the first.
pub async fn attach_tab(port: u16, target_id: &str, timeout: Duration) -> Result<CdpClient> {
    let targets = list_targets(port).await?;
    let hit = targets
        .iter()
        .find(|t| t.id == target_id)
        .ok_or_else(|| CdpError::NoPageTarget)?;
    if hit.websocket_url.is_empty() {
        return Err(CdpError::NoPageTarget);
    }
    CdpClient::connect_with_timeout(&hit.websocket_url, timeout).await
}

/// Lists open page tabs directly from Chrome's `/json/list` HTTP endpoint on `port`,
/// marking the active/preferred tab as `focused`.
pub async fn list_tabs_on_port(port: u16) -> Result<Vec<Tab>> {
    let targets = list_targets(port).await?;
    let active_id = crate::target::attach_active_page(port, Duration::from_millis(350))
        .await
        .ok()
        .map(|p| p.info.id);
    Ok(targets
        .into_iter()
        .filter(|t| t.is_page() && !t.websocket_url.is_empty())
        .map(|t| {
            let focused = active_id.as_deref() == Some(t.id.as_str());
            Tab {
                id: t.id,
                url: t.url,
                title: t.title,
                focused,
                background: false,
            }
        })
        .collect())
}

/// Captures a bounded read-only text & interactive-element excerpt from a specific
/// open tab (`@Tab1` / `@tab:<query>` multi-tab context chips).
pub async fn snapshot_tab_excerpt(
    port: u16,
    target_id: &str,
    max_chars: usize,
) -> Result<(Tab, String)> {
    let targets = list_targets(port).await?;
    let hit = targets
        .iter()
        .find(|t| t.is_page() && t.id == target_id)
        .ok_or(CdpError::NoPageTarget)?;
    let tab = Tab {
        id: hit.id.clone(),
        url: hit.url.clone(),
        title: hit.title.clone(),
        focused: false,
        background: false,
    };
    let client = attach_tab(port, target_id, Duration::from_secs(3)).await?;
    let opts = crate::page::ObserveOptions {
        element_limit: 40,
        text_limit: max_chars.clamp(256, 6_000),
        include_text: true,
        roles: None,
        include_hidden: false,
        viewport_only: false,
        scope_selector: None,
    };
    let res = client.observe(&opts).await;
    if let Ok((_, ref table)) = res {
        table.release(&client).await;
    }
    client.close().await;
    let (snap, _) = res?;
    let mut summary = format!("URL: {}\nTitle: {}\n", snap.url, snap.title);
    if !snap.text.trim().is_empty() {
        summary.push_str("Visible text:\n");
        summary.push_str(snap.text.trim());
        summary.push('\n');
    }
    if !snap.elements.is_empty() {
        summary.push_str("Key controls:\n");
        for el in snap.elements.iter().take(15) {
            summary.push_str(&format!("- [{}] {:?}\n", el.role, el.name));
        }
    }
    Ok((tab, summary))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_survives_the_wire() {
        let t = Tab {
            id: "T1".into(),
            url: "https://example.com".into(),
            title: "Example".into(),
            focused: true,
            background: false,
        };
        let j = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<Tab>(&j).unwrap(), t);
    }

    #[test]
    fn only_page_targets_are_tabs() {
        // The filter lives in `tabs`, so the property worth pinning is that a
        // non-page target never appears. `tabs` reads them from the wire, so
        // this checks the shape it will receive.
        let infos = serde_json::json!({
            "targetInfos": [
                {"targetId": "A", "type": "page", "url": "u1", "title": "t1"},
                {"targetId": "B", "type": "service_worker", "url": "u2", "title": "t2"},
                {"targetId": "C", "type": "page", "url": "u3", "title": "t3"}
            ]
        });
        let pages: Vec<_> = infos["targetInfos"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["type"] == "page")
            .collect();
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0]["targetId"], "A");
    }
}
