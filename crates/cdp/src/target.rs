//! Target discovery and page attachment.

use crate::error::{CdpError, Result};
use crate::types::TargetInfo;
use std::time::Duration;

/// A page target Hollow is attached to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageTarget {
    pub info: TargetInfo,
    pub ws_url: String,
}

impl PageTarget {
    /// Picks the first web page target from a `/json/list` response.
    ///
    /// Chrome keeps background pages, MV3 sidepanel extension pages, and WebUI
    /// targets in the same list with `type == "page"`; preferring non-internal
    /// pages keeps automation and fingerprint probes pointed at an actual web
    /// tab rather than `chrome-extension://` or `chrome://` surfaces.
    pub fn first_page(targets: &[TargetInfo]) -> Result<Self> {
        let chosen = targets
            .iter()
            .find(|t| t.is_page() && !t.websocket_url.is_empty() && !t.is_internal_browser_url())
            .or_else(|| {
                targets
                    .iter()
                    .find(|t| t.is_page() && !t.websocket_url.is_empty())
            });
        chosen
            .map(|t| Self {
                ws_url: t.websocket_url.clone(),
                info: t.clone(),
            })
            .ok_or(CdpError::NoPageTarget)
    }

    pub fn by_id(targets: &[TargetInfo], id: &str) -> Result<Self> {
        targets
            .iter()
            .find(|t| t.id == id)
            .map(|t| Self {
                ws_url: t.websocket_url.clone(),
                info: t.clone(),
            })
            .ok_or(CdpError::NoPageTarget)
    }
}

/// Discovers and attaches to a page target on a debug port.
///
/// Retries while the browser is still starting. A freshly spawned profile
/// typically needs a second or two before the HTTP endpoint answers, and
/// failing immediately would make every launch a race.
pub async fn attach_first_page(port: u16, startup_grace: Duration) -> Result<PageTarget> {
    let deadline = std::time::Instant::now() + startup_grace;
    // Most recent failure, so the caller sees why the last attempt gave up
    // rather than a generic timeout. Assigned before first read on every path.
    #[allow(unused_assignments)]
    let mut last;
    let mut tried_creating_window = false;

    loop {
        match crate::client::list_targets(port).await {
            Ok(targets) => {
                let has_web_page = targets.iter().any(|t| {
                    t.is_page() && !t.websocket_url.is_empty() && !t.is_internal_browser_url()
                });
                if !has_web_page && !tried_creating_window {
                    tried_creating_window = true;
                    let _ = open_blank_page_on_port(port).await;
                    tokio::time::sleep(Duration::from_millis(80)).await;
                    if let Ok(refreshed) = crate::client::list_targets(port).await {
                        if let Ok(t) = PageTarget::first_page(&refreshed) {
                            if !t.info.is_internal_browser_url()
                                || std::time::Instant::now() >= deadline
                            {
                                return Ok(t);
                            }
                        }
                    }
                }
                match PageTarget::first_page(&targets) {
                    Ok(t) => return Ok(t),
                    Err(e) => last = e,
                }
            }
            Err(e) => last = e,
        }

        if std::time::Instant::now() >= deadline {
            return Err(last);
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

/// Ranks candidate page targets when no live focus probe is available: prefers
/// real HTTP(S) tabs over `about:blank` and never picks internal extension or
/// `chrome://` pages when a web tab exists, while preserving `/json/list` MRU order.
pub fn preferred_page(targets: &[TargetInfo]) -> Result<PageTarget> {
    let pages: Vec<&TargetInfo> = targets
        .iter()
        .filter(|t| t.is_page() && !t.websocket_url.is_empty())
        .collect();
    if pages.is_empty() {
        return Err(CdpError::NoPageTarget);
    }
    let web_pages: Vec<&TargetInfo> = pages
        .iter()
        .copied()
        .filter(|t| !t.is_internal_browser_url())
        .collect();
    let pool = if web_pages.is_empty() {
        &pages
    } else {
        &web_pages
    };
    let best = pool
        .iter()
        .copied()
        .find(|t| t.url.starts_with("https://") || t.url.starts_with("http://"))
        .or_else(|| {
            pool.iter().copied().find(|t| {
                !t.url.is_empty() && t.url != "about:blank" && !t.is_internal_browser_url()
            })
        })
        .unwrap_or(pool[0]);
    Ok(PageTarget {
        ws_url: best.websocket_url.clone(),
        info: (*best).clone(),
    })
}

/// Discovers and attaches to the user's currently active/visible page target on
/// `port`, falling back cleanly when only one tab exists or focus probes time out.
pub async fn attach_active_page(port: u16, startup_grace: Duration) -> Result<PageTarget> {
    let deadline = std::time::Instant::now() + startup_grace;
    #[allow(unused_assignments)]
    let mut last;
    let mut tried_creating_window = false;

    let targets = loop {
        match crate::client::list_targets(port).await {
            Ok(ts)
                if ts.iter().any(|t| {
                    t.is_page() && !t.websocket_url.is_empty() && !t.is_internal_browser_url()
                }) =>
            {
                break ts;
            }
            Ok(ts) => {
                if !tried_creating_window {
                    tried_creating_window = true;
                    let _ = open_blank_page_on_port(port).await;
                } else if ts
                    .iter()
                    .any(|t| t.is_page() && !t.websocket_url.is_empty())
                {
                    break ts;
                }
                last = CdpError::NoPageTarget;
            }
            Err(e) => last = e,
        }
        if std::time::Instant::now() >= deadline {
            return Err(last);
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    };

    let web_pages: Vec<&TargetInfo> = targets
        .iter()
        .filter(|t| t.is_page() && !t.websocket_url.is_empty() && !t.is_internal_browser_url())
        .collect();
    if web_pages.len() <= 1 {
        return preferred_page(&targets);
    }

    let mut visible_fallback: Option<PageTarget> = None;
    for candidate in web_pages.iter().take(6) {
        let probe_timeout = Duration::from_millis(300);
        let Ok(client) =
            crate::client::CdpClient::connect_with_timeout(&candidate.websocket_url, probe_timeout)
                .await
        else {
            continue;
        };
        let eval = tokio::time::timeout(
            probe_timeout,
            client.send(
                "Runtime.evaluate",
                serde_json::json!({
                    "expression": "JSON.stringify({f: document.hasFocus(), v: document.visibilityState === 'visible'})",
                    "returnByValue": true,
                }),
            ),
        )
        .await;
        client.close().await;

        if let Ok(Ok(val)) = eval {
            if let Some(raw) = val.pointer("/result/value").and_then(|v| v.as_str()) {
                if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(raw) {
                    let focused = parsed["f"].as_bool().unwrap_or(false);
                    let visible = parsed["v"].as_bool().unwrap_or(false);
                    if focused && visible {
                        return Ok(PageTarget {
                            ws_url: candidate.websocket_url.clone(),
                            info: (*candidate).clone(),
                        });
                    }
                    if visible && visible_fallback.is_none() && candidate.url != "about:blank" {
                        visible_fallback = Some(PageTarget {
                            ws_url: candidate.websocket_url.clone(),
                            info: (*candidate).clone(),
                        });
                    }
                }
            }
        }
    }

    if let Some(hit) = visible_fallback {
        return Ok(hit);
    }
    preferred_page(&targets)
}

/// The subset of `GET /json/version` Hollow needs.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BrowserInfo {
    /// The browser-level endpoint, distinct from any page's.
    #[serde(rename = "webSocketDebuggerUrl")]
    pub websocket_url: String,
    /// Chrome's product string, e.g. `Chrome/153.0.8010.54`.
    ///
    /// Renamed because the wire format capitalises it, and this is the field
    /// that would tell a caller which Chrome it is talking to when a behaviour
    /// turns out to be version-specific.
    #[serde(rename = "Browser", default)]
    pub browser: String,
}

/// Finds the browser-level debugging endpoint on a port.
///
/// Separate from [`attach_first_page`] because the two are not
/// interchangeable, and picking the wrong one fails in a way that looks like a
/// Chrome bug rather than a protocol error. `Browser.*` commands such as
/// `setPermission` are only accepted on this endpoint; sending one down a page
/// target's socket returns `Invalid parameters (code -32602)` with no hint
/// that the destination was the problem. Callers that need a browser-wide
/// setting have to ask for this.
/// Opens a fresh `about:blank` window/tab when a running macOS Chrome instance
/// had its last window closed (`GET /json/list` answered `200 OK` with 0 page targets).
async fn open_blank_page_on_port(port: u16) -> Result<()> {
    if let Ok(info) = browser_endpoint(port).await {
        if let Ok(browser_client) = crate::client::CdpClient::connect_with_timeout(
            &info.websocket_url,
            Duration::from_secs(3),
        )
        .await
        {
            let res = browser_client
                .send(
                    "Target.createTarget",
                    serde_json::json!({ "url": "about:blank" }),
                )
                .await;
            browser_client.close().await;
            if res.is_ok() {
                return Ok(());
            }
        }
    }
    let url = format!("http://127.0.0.1:{port}/json/new?about:blank");
    if let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()
    {
        let _ = client.put(&url).send().await;
    }
    Ok(())
}

pub async fn browser_endpoint(port: u16) -> Result<BrowserInfo> {
    let url = format!("http://127.0.0.1:{port}/json/version");
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|source| CdpError::Unreachable {
            endpoint: url.clone(),
            source: Box::new(source),
        })?;

    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|source| CdpError::Unreachable {
            endpoint: url.clone(),
            source: Box::new(source),
        })?;
    let info: BrowserInfo = resp.json().await.map_err(|source| CdpError::Unreachable {
        endpoint: url.clone(),
        source: Box::new(source),
    })?;

    if info.websocket_url.is_empty() {
        return Err(CdpError::NoBrowserEndpoint { port });
    }
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The browser endpoint and a page endpoint are different URLs, and mixing
    /// them up is the mistake that makes `Browser.*` commands fail with
    /// `Invalid parameters` and no explanation. This pins the shape the caller
    /// has to read.
    #[test]
    fn a_browser_endpoint_is_read_from_the_browser_url() {
        let info: BrowserInfo = serde_json::from_str(
            r#"{"Browser":"Chrome/153.0","Protocol-Version":"1.3",
                "webSocketDebuggerUrl":"ws://127.0.0.1:9222/devtools/browser/abc"}"#,
        )
        .expect("parse");
        assert!(info.websocket_url.contains("/devtools/browser/"));
        assert_eq!(info.browser, "Chrome/153.0");
    }

    /// A response missing the endpoint must be an error rather than an empty
    /// string, because a caller connecting to `""` gets a confusing websocket
    /// failure far from the cause. Hence no `#[serde(default)]` on the field
    /// even though `browser` and `Protocol-Version` have one.
    #[test]
    fn a_missing_browser_endpoint_does_not_deserialize() {
        let parsed = serde_json::from_str::<BrowserInfo>(r#"{"Browser":"Chrome/153.0"}"#);
        assert!(parsed.is_err(), "a missing endpoint must not parse");
    }

    fn t(kind: &str, id: &str, url: &str) -> TargetInfo {
        TargetInfo {
            id: id.into(),
            kind: kind.into(),
            title: id.into(),
            url: url.into(),
            websocket_url: format!("ws://127.0.0.1:9222/devtools/{kind}/{id}"),
        }
    }

    #[test]
    fn picks_the_page_and_skips_background_targets() {
        let targets = vec![
            t("service_worker", "SW1", "chrome-extension://x/sw.js"),
            t("page", "P1", "https://example.com/"),
        ];
        let page = PageTarget::first_page(&targets).unwrap();
        assert_eq!(page.info.id, "P1");
    }

    #[test]
    fn no_pages_is_an_error() {
        let targets = vec![t("service_worker", "SW1", "chrome-extension://x/sw.js")];
        assert!(matches!(
            PageTarget::first_page(&targets),
            Err(CdpError::NoPageTarget)
        ));
    }

    #[test]
    fn empty_list_is_an_error() {
        assert!(PageTarget::first_page(&[]).is_err());
    }

    #[test]
    fn page_without_a_websocket_url_is_skipped() {
        let mut broken = t("page", "P1", "https://example.com/");
        broken.websocket_url = String::new();
        let targets = vec![broken, t("page", "P2", "https://example.org/")];
        assert_eq!(PageTarget::first_page(&targets).unwrap().info.id, "P2");
    }

    #[test]
    fn by_id_selects_exactly() {
        let targets = vec![t("page", "P1", "a"), t("page", "P2", "b")];
        assert_eq!(PageTarget::by_id(&targets, "P2").unwrap().info.id, "P2");
        assert!(PageTarget::by_id(&targets, "nope").is_err());
    }

    #[tokio::test]
    async fn attach_gives_up_after_the_grace_period() {
        // Nothing is listening on this port.
        let out = attach_first_page(1, Duration::from_millis(120)).await;
        assert!(out.is_err());
    }

    #[tokio::test]
    async fn attach_succeeds_once_a_page_appears() {
        // Bind a port, then serve a one-page /json/list over plain HTTP.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            // `/json/list` returns an array of targets.
            let body = br#"[{"id":"SW","type":"service_worker","title":"w","url":"chrome-extension://x"},
                           {"id":"P1","type":"page","title":"t","url":"https://x.test/","webSocketDebuggerUrl":"ws://127.0.0.1:1/devtools/page/P1"}]"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let mut s = stream;
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf).await;
            let _ = s.write_all(resp.as_bytes()).await;
            let _ = s.write_all(body).await;
            let _ = s.flush().await;
            let _ = s.shutdown().await;
        });

        let page = attach_first_page(port, Duration::from_secs(5))
            .await
            .unwrap();
        // The service worker must be skipped in favour of the real page.
        assert_eq!(page.info.id, "P1");
        assert!(page.ws_url.contains("/devtools/page/P1"));
    }

    #[tokio::test]
    async fn attach_retries_until_the_browser_answers() {
        // Nothing listens at first; the port opens a moment later.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let body = br#"[{"id":"P1","type":"page","title":"t","url":"https://x.test/","webSocketDebuggerUrl":"ws://127.0.0.1:1/devtools/page/P1"}]"#;
        tokio::spawn(async move {
            // Recreate the listener after a delay, standing in for a browser
            // that is still starting up.
            tokio::time::sleep(Duration::from_millis(250)).await;
            let l = match std::net::TcpListener::bind(("127.0.0.1", port)) {
                Ok(l) => l,
                Err(_) => return,
            };
            let _ = tokio::task::spawn_blocking(move || {
                if let Ok((mut s, _)) = l.accept() {
                    use std::io::{Read, Write};
                    let mut buf = [0u8; 1024];
                    let _ = s.read(&mut buf);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = s.write_all(resp.as_bytes());
                    let _ = s.write_all(body);
                    let _ = s.flush();
                }
            }).await;
        });

        let page = attach_first_page(port, Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(page.info.id, "P1");
    }

    #[test]
    fn preferred_page_chooses_https_tab_over_about_blank_and_chrome_internal() {
        let targets = vec![
            t(
                "page",
                "SIDEPANEL",
                "chrome-extension://abcdef/sidepanel.html",
            ),
            t("page", "BLANK", "about:blank"),
            t("page", "EXT", "chrome://extensions"),
            t("page", "LIVE", "https://app.example.com/dashboard"),
        ];
        let picked = preferred_page(&targets).expect("preferred page");
        assert_eq!(picked.info.id, "LIVE");

        let first = PageTarget::first_page(&targets).expect("first web page");
        assert_eq!(first.info.id, "BLANK");
    }
}
