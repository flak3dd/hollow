//! Scoped network response capture and URL blocking over CDP.
//!
//! Agents frequently scrape fragile DOM tables for data the browser just
//! received as clean JSON over `fetch` or `XMLHttpRequest`. [`NetworkTap`]
//! subscribes to CDP's `Network` domain with explicit URL-glob and MIME-type
//! filters, stores a bounded ring buffer of responses, and strips sensitive
//! request/response headers (`Authorization`, `Proxy-Authorization`, `Cookie`,
//! `Set-Cookie`) before any entry can be read back over HTTP or MCP.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use crate::client::{CdpClient, EventHandler};
use crate::error::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Maximum body bytes retained for a single captured network response.
pub const MAX_CAPTURED_BODY_BYTES: usize = 256 * 1024;

/// Default ring-buffer capacity per active tap.
pub const DEFAULT_MAX_ENTRIES: usize = 64;

/// Hard ceiling on retained entries per tap.
pub const MAX_ENTRIES_CAP: usize = 256;

/// Filter specification for [`NetworkTap`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkWatchSpec {
    /// Optional glob pattern matched against request URLs (supports `*`, e.g.
    /// `"*api/v1/*"`). `None` matches all HTTP(S) URLs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url_pattern: Option<String>,
    /// Case-insensitive MIME substrings to capture (defaults to `["json"]` when
    /// empty so binary assets and video segments are ignored unless requested).
    #[serde(default)]
    pub content_types: Vec<String>,
    /// Maximum entries kept in the ring buffer (1..=[`MAX_ENTRIES_CAP`]).
    #[serde(default = "default_max_entries")]
    pub max_entries: usize,
    /// Whether to fetch response bodies via `Network.getResponseBody`.
    #[serde(default = "default_capture_body")]
    pub capture_body: bool,
}

fn default_max_entries() -> usize {
    DEFAULT_MAX_ENTRIES
}

fn default_capture_body() -> bool {
    true
}

impl Default for NetworkWatchSpec {
    fn default() -> Self {
        Self {
            url_pattern: None,
            content_types: vec!["json".to_string()],
            max_entries: DEFAULT_MAX_ENTRIES,
            capture_body: true,
        }
    }
}

/// One redacted HTTP exchange captured from the browser's network stack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkCapturedEntry {
    pub seq: u64,
    pub request_id: String,
    pub method: String,
    pub url: String,
    pub status: u16,
    pub mime_type: String,
    pub request_headers: HashMap<String, String>,
    pub response_headers: HashMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default)]
    pub body_truncated: bool,
}

#[derive(Debug, Clone)]
struct PendingReq {
    method: String,
    url: String,
    request_headers: HashMap<String, String>,
}

#[derive(Debug, Clone)]
struct PendingResp {
    method: String,
    url: String,
    status: u16,
    mime_type: String,
    request_headers: HashMap<String, String>,
    response_headers: HashMap<String, String>,
}

/// Live bounded network tap attached to a [`CdpClient`].
pub struct NetworkTap {
    spec: NetworkWatchSpec,
    entries: Arc<Mutex<VecDeque<NetworkCapturedEntry>>>,
    stop_tx: Option<tokio::sync::oneshot::Sender<()>>,
}

impl NetworkTap {
    /// Enables `Network` on `client` and begins capturing matching responses.
    pub async fn spawn(client: &CdpClient, mut spec: NetworkWatchSpec) -> Result<Self> {
        spec.max_entries = spec.max_entries.clamp(1, MAX_ENTRIES_CAP);
        if spec.content_types.is_empty() {
            spec.content_types.push("json".to_string());
        }

        client.send("Network.enable", json!({})).await?;

        let mut req_ev: EventHandler = client.subscribe("Network.requestWillBeSent").await;
        let mut resp_ev: EventHandler = client.subscribe("Network.responseReceived").await;
        let mut fin_ev: EventHandler = client.subscribe("Network.loadingFinished").await;

        let entries = Arc::new(Mutex::new(VecDeque::with_capacity(spec.max_entries)));
        let task_entries = entries.clone();
        let task_spec = spec.clone();
        let task_client = client.clone();
        let (stop_tx, mut stop_rx) = tokio::sync::oneshot::channel::<()>();

        tokio::spawn(async move {
            let mut in_flight: HashMap<String, PendingReq> = HashMap::new();
            let mut awaiting_body: HashMap<String, PendingResp> = HashMap::new();
            let mut seq: u64 = 0;

            loop {
                tokio::select! {
                    _ = &mut stop_rx => return,
                    ev = req_ev.recv() => {
                        let Some(ev) = ev else { return };
                        let Some(req_id) = ev.params.get("requestId").and_then(Value::as_str) else { continue };
                        let Some(req) = ev.params.get("request") else { continue };
                        let url = req.get("url").and_then(Value::as_str).unwrap_or_default();
                        if !url_matches_spec(url, task_spec.url_pattern.as_deref()) {
                            continue;
                        }
                        let method = req.get("method").and_then(Value::as_str).unwrap_or("GET").to_string();
                        let request_headers = redact_headers(req.get("headers"));
                        if in_flight.len() > 512 {
                            in_flight.clear();
                        }
                        in_flight.insert(req_id.to_string(), PendingReq {
                            method,
                            url: url.to_string(),
                            request_headers,
                        });
                    }
                    ev = resp_ev.recv() => {
                        let Some(ev) = ev else { return };
                        let Some(req_id) = ev.params.get("requestId").and_then(Value::as_str) else { continue };
                        let Some(resp) = ev.params.get("response") else { continue };
                        let url = resp.get("url").and_then(Value::as_str).unwrap_or_default();
                        let pending = in_flight.remove(req_id);
                        let effective_url = pending.as_ref().map(|p| p.url.clone()).unwrap_or_else(|| url.to_string());
                        if !url_matches_spec(&effective_url, task_spec.url_pattern.as_deref()) {
                            continue;
                        }
                        let mime = resp.get("mimeType").and_then(Value::as_str).unwrap_or_default();
                        if !mime_matches_spec(mime, &task_spec.content_types) {
                            continue;
                        }
                        let status = resp.get("status").and_then(Value::as_u64).unwrap_or(0) as u16;
                        let response_headers = redact_headers(resp.get("headers"));
                        let (method, request_headers) = match pending {
                            Some(p) => (p.method, p.request_headers),
                            None => ("GET".to_string(), HashMap::new()),
                        };
                        let record = PendingResp {
                            method,
                            url: effective_url,
                            status,
                            mime_type: mime.to_string(),
                            request_headers,
                            response_headers,
                        };
                        if !task_spec.capture_body {
                            seq += 1;
                            push_entry(&task_entries, task_spec.max_entries, NetworkCapturedEntry {
                                seq,
                                request_id: req_id.to_string(),
                                method: record.method,
                                url: record.url,
                                status: record.status,
                                mime_type: record.mime_type,
                                request_headers: record.request_headers,
                                response_headers: record.response_headers,
                                body: None,
                                body_truncated: false,
                            });
                        } else {
                            if awaiting_body.len() > 256 {
                                awaiting_body.clear();
                            }
                            awaiting_body.insert(req_id.to_string(), record);
                        }
                    }
                    ev = fin_ev.recv() => {
                        let Some(ev) = ev else { return };
                        let Some(req_id) = ev.params.get("requestId").and_then(Value::as_str) else { continue };
                        let Some(record) = awaiting_body.remove(req_id) else { continue };
                        let (body, body_truncated) = fetch_body_bounded(&task_client, req_id).await;
                        seq += 1;
                        push_entry(&task_entries, task_spec.max_entries, NetworkCapturedEntry {
                            seq,
                            request_id: req_id.to_string(),
                            method: record.method,
                            url: record.url,
                            status: record.status,
                            mime_type: record.mime_type,
                            request_headers: record.request_headers,
                            response_headers: record.response_headers,
                            body,
                            body_truncated,
                        });
                    }
                }
            }
        });

        Ok(Self {
            spec,
            entries,
            stop_tx: Some(stop_tx),
        })
    }

    pub fn spec(&self) -> &NetworkWatchSpec {
        &self.spec
    }

    /// Snapshot of captured entries, oldest first.
    pub fn entries(&self) -> Vec<NetworkCapturedEntry> {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }

    /// Clears buffered entries while keeping the tap active.
    pub fn clear(&self) {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

impl Drop for NetworkTap {
    fn drop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
    }
}

impl CdpClient {
    /// Configures URL glob patterns that Chrome's network stack refuses to load
    /// (e.g. `["*.mp4", "*.woff2", "*doubleclick.net*"]` for low-bandwidth proxy runs).
    pub async fn set_blocked_urls(&self, urls: &[String]) -> Result<()> {
        self.send("Network.enable", json!({})).await?;
        self.send("Network.setBlockedURLs", json!({ "urls": urls }))
            .await?;
        Ok(())
    }
}

fn push_entry(
    buf: &Arc<Mutex<VecDeque<NetworkCapturedEntry>>>,
    cap: usize,
    entry: NetworkCapturedEntry,
) {
    let mut guard = buf.lock().unwrap_or_else(|e| e.into_inner());
    while guard.len() >= cap {
        guard.pop_front();
    }
    guard.push_back(entry);
}

async fn fetch_body_bounded(client: &CdpClient, request_id: &str) -> (Option<String>, bool) {
    let Ok(out) = client
        .send(
            "Network.getResponseBody",
            json!({ "requestId": request_id }),
        )
        .await
    else {
        return (None, false);
    };
    let Some(raw) = out.get("body").and_then(Value::as_str) else {
        return (None, false);
    };
    if raw.len() <= MAX_CAPTURED_BODY_BYTES {
        (Some(raw.to_string()), false)
    } else {
        let mut end = MAX_CAPTURED_BODY_BYTES;
        while end > 0 && !raw.is_char_boundary(end) {
            end -= 1;
        }
        (Some(raw[..end].to_string()), true)
    }
}

/// Redacts credential-bearing HTTP headers before storing in memory.
pub fn redact_headers(raw: Option<&Value>) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Some(obj) = raw.and_then(Value::as_object) else {
        return out;
    };
    for (k, v) in obj {
        let lower = k.to_ascii_lowercase();
        let val = if matches!(
            lower.as_str(),
            "authorization"
                | "proxy-authorization"
                | "cookie"
                | "set-cookie"
                | "x-api-key"
                | "x-csrf-token"
        ) {
            "<redacted>".to_string()
        } else {
            v.as_str()
                .map(str::to_string)
                .unwrap_or_else(|| v.to_string())
        };
        out.insert(k.clone(), val);
    }
    out
}

/// Simple `*` wildcard matcher for HTTP(S) URLs.
pub fn url_matches_spec(url: &str, pattern: Option<&str>) -> bool {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return false;
    }
    let Some(pat) = pattern.map(str::trim).filter(|p| !p.is_empty()) else {
        return true;
    };
    glob_match(pat, url)
}

pub fn mime_matches_spec(mime: &str, allowed: &[String]) -> bool {
    if allowed.is_empty() {
        return true;
    }
    let lower = mime.to_ascii_lowercase();
    allowed.iter().any(|want| {
        let w = want.trim().to_ascii_lowercase();
        w == "*" || lower.contains(&w)
    })
}

pub fn glob_match(pattern: &str, text: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return text == pattern;
    }
    let mut pos = 0usize;
    for (idx, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if idx == 0 && !pattern.starts_with('*') {
            if !text.starts_with(part) {
                return false;
            }
            pos = part.len();
            continue;
        }
        if idx == parts.len() - 1 && !pattern.ends_with('*') {
            return text[pos..].ends_with(part);
        }
        match text[pos..].find(part) {
            Some(rel) => pos += rel + part.len(),
            None => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_matcher_handles_wildcards_and_anchors() {
        assert!(glob_match(
            "*/api/v1/*",
            "https://app.example.com/api/v1/orders?page=1"
        ));
        assert!(!glob_match(
            "*/api/v1/*",
            "https://app.example.com/api/v2/orders"
        ));
        assert!(glob_match(
            "https://example.com/*.json",
            "https://example.com/a/b.json"
        ));
        assert!(!glob_match(
            "https://example.com/*.json",
            "https://evil.com/a/b.json"
        ));
    }

    #[test]
    fn sensitive_headers_are_redacted() {
        let raw = json!({
            "Authorization": "Bearer secret-jwt",
            "Cookie": "sid=abc123",
            "Set-Cookie": "sid=xyz; HttpOnly",
            "Content-Type": "application/json"
        });
        let cleaned = redact_headers(Some(&raw));
        assert_eq!(cleaned.get("Authorization").unwrap(), "<redacted>");
        assert_eq!(cleaned.get("Cookie").unwrap(), "<redacted>");
        assert_eq!(cleaned.get("Set-Cookie").unwrap(), "<redacted>");
        assert_eq!(cleaned.get("Content-Type").unwrap(), "application/json");
    }

    #[test]
    fn non_http_schemes_are_ignored_by_url_matcher() {
        assert!(!url_matches_spec("data:application/json,{}", None));
        assert!(!url_matches_spec("chrome-extension://abc/bg.js", Some("*")));
        assert!(url_matches_spec(
            "https://api.example.com/items",
            Some("*items*")
        ));
    }
}
