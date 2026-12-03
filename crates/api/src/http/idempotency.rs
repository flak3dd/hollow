//! Persistent HTTP `Idempotency-Key` replay cache (`docs/hollow-server-spec.md`).
//!
//! Mobile and remote clients (`HollowCarry` on iOS) attach an `Idempotency-Key`
//! UUID header to every non-`GET` write so offline queue replays and dropped
//! tunnel responses never execute a side effect twice.
//!
//! Contract:
//! 1. Applies to non-`GET`/`HEAD`/`OPTIONS` requests carrying `Idempotency-Key`.
//! 2. Scoped per `(principal_id, key)`: reusing the same key with a different
//!    `(method, path)` returns `422 {"error":"idempotency_key_reused"}`.
//! 3. Concurrent duplicate while the first is in flight returns
//!    `409 {"error":"idempotency_in_flight"}`.
//! 4. Completed `2xx` and `4xx` responses (excluding `408` and `429`) with bodies
//!    `<= 1 MiB` are stored for 24 hours across restarts and replayed verbatim
//!    with `Idempotent-Replay: true`.
//! 5. `5xx`, `408`, and `429` responses are not cached so retries re-run the handler.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::body::{to_bytes, Body};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

/// Retain completed idempotency records for 24 hours (matches iOS `Outbox.maxAge`).
const TTL_SECS: i64 = 24 * 3600;
/// Maximum response body persisted in the replay store (`1 MiB`).
const MAX_STORED_BODY_BYTES: usize = 1024 * 1024;
/// Maximum response body buffered in-memory before pass-through (`16 MiB`).
const MAX_BUFFER_BODY_BYTES: usize = 16 * 1024 * 1024;
/// Cap total stored entries on disk.
const MAX_ENTRIES: usize = 2_000;
/// Cap `Idempotency-Key` header length.
const MAX_KEY_LEN: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CompositeKey {
    principal: String,
    key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedRecord {
    principal: String,
    key: String,
    method: String,
    path: String,
    status: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content_type: Option<String>,
    body_b64: String,
    created_at_epoch: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PersistedFile {
    #[serde(default)]
    records: Vec<PersistedRecord>,
}

#[derive(Debug, Clone)]
pub struct StoredResponse {
    pub status: StatusCode,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

impl StoredResponse {
    pub fn into_replay_response(self) -> Response {
        let mut resp = (self.status, self.body).into_response();
        if let Some(ct) = self.content_type {
            if let Ok(val) = HeaderValue::from_str(&ct) {
                resp.headers_mut().insert(header::CONTENT_TYPE, val);
            }
        }
        resp.headers_mut()
            .insert("idempotent-replay", HeaderValue::from_static("true"));
        resp
    }
}

#[derive(Debug, Clone)]
struct InFlightMeta {
    method: String,
    path: String,
}

#[derive(Debug, Default)]
struct InnerState {
    in_flight: HashMap<CompositeKey, InFlightMeta>,
    completed: HashMap<CompositeKey, PersistedRecord>,
}

#[derive(Clone)]
pub struct IdempotencyStore {
    file_path: PathBuf,
    inner: Arc<Mutex<InnerState>>,
}

pub enum BeginOutcome {
    Proceed(InFlightGuard),
    Replay(StoredResponse),
    InFlight,
    KeyReused,
}

pub struct InFlightGuard {
    store: IdempotencyStore,
    ckey: CompositeKey,
    method: String,
    path: String,
    settled: bool,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if !self.settled {
            let mut guard = self.store.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.in_flight.remove(&self.ckey);
        }
    }
}

impl InFlightGuard {
    pub fn abandon(mut self) {
        self.settled = true;
        let mut guard = self.store.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.in_flight.remove(&self.ckey);
    }

    pub fn complete(mut self, status: u16, content_type: Option<String>, body: &[u8]) {
        self.settled = true;
        if body.len() > MAX_STORED_BODY_BYTES {
            let mut guard = self.store.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.in_flight.remove(&self.ckey);
            return;
        }
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let rec = PersistedRecord {
            principal: self.ckey.principal.clone(),
            key: self.ckey.key.clone(),
            method: self.method.clone(),
            path: self.path.clone(),
            status,
            content_type,
            body_b64: base64url_encode(body),
            created_at_epoch: now,
        };
        let snapshot = {
            let mut guard = self.store.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.in_flight.remove(&self.ckey);
            Self::prune_locked(&mut guard, now);
            guard.completed.insert(self.ckey.clone(), rec);
            if guard.completed.len() > MAX_ENTRIES {
                let mut by_age: Vec<(CompositeKey, i64)> = guard
                    .completed
                    .iter()
                    .map(|(k, v)| (k.clone(), v.created_at_epoch))
                    .collect();
                by_age.sort_by_key(|(_, ts)| *ts);
                let drop_n = guard.completed.len() - MAX_ENTRIES;
                for (old_k, _) in by_age.into_iter().take(drop_n) {
                    guard.completed.remove(&old_k);
                }
            }
            PersistedFile {
                records: guard.completed.values().cloned().collect(),
            }
        };
        self.store.persist(&snapshot);
    }

    fn prune_locked(state: &mut InnerState, now: i64) {
        let cutoff = now - TTL_SECS;
        state.completed.retain(|_, v| v.created_at_epoch >= cutoff);
    }
}

impl IdempotencyStore {
    pub fn new(data_root: &Path) -> Self {
        let file_path = data_root.join("http_idempotency.json");
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let cutoff = now - TTL_SECS;
        let mut completed = HashMap::new();
        if let Ok(raw) = std::fs::read(&file_path) {
            if let Ok(parsed) = serde_json::from_slice::<PersistedFile>(&raw) {
                for rec in parsed.records {
                    if rec.created_at_epoch >= cutoff {
                        completed.insert(
                            CompositeKey {
                                principal: rec.principal.clone(),
                                key: rec.key.clone(),
                            },
                            rec,
                        );
                    }
                }
            }
        }
        Self {
            file_path,
            inner: Arc::new(Mutex::new(InnerState {
                in_flight: HashMap::new(),
                completed,
            })),
        }
    }

    pub fn begin(&self, principal: &str, raw_key: &str, method: &str, path: &str) -> BeginOutcome {
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let ckey = CompositeKey {
            principal: principal.to_string(),
            key: raw_key.to_string(),
        };
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        InFlightGuard::prune_locked(&mut guard, now);

        if let Some(done) = guard.completed.get(&ckey) {
            if done.method != method || done.path != path {
                return BeginOutcome::KeyReused;
            }
            let body = base64url_decode(&done.body_b64).unwrap_or_default();
            let status = StatusCode::from_u16(done.status).unwrap_or(StatusCode::OK);
            return BeginOutcome::Replay(StoredResponse {
                status,
                content_type: done.content_type.clone(),
                body,
            });
        }

        if let Some(inflight) = guard.in_flight.get(&ckey) {
            if inflight.method != method || inflight.path != path {
                return BeginOutcome::KeyReused;
            }
            return BeginOutcome::InFlight;
        }

        guard.in_flight.insert(
            ckey.clone(),
            InFlightMeta {
                method: method.to_string(),
                path: path.to_string(),
            },
        );
        BeginOutcome::Proceed(InFlightGuard {
            store: self.clone(),
            ckey,
            method: method.to_string(),
            path: path.to_string(),
            settled: false,
        })
    }

    fn persist(&self, snapshot: &PersistedFile) {
        let Some(parent) = self.file_path.parent() else {
            return;
        };
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
        let Ok(bytes) = serde_json::to_vec(snapshot) else {
            return;
        };
        let tmp = self.file_path.with_extension("json.tmp");
        #[cfg(unix)]
        {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp)
            {
                if f.write_all(&bytes).is_ok() && f.sync_all().is_ok() {
                    let _ = std::fs::rename(&tmp, &self.file_path);
                }
            }
        }
        #[cfg(not(unix))]
        {
            if std::fs::write(&tmp, &bytes).is_ok() {
                let _ = std::fs::rename(&tmp, &self.file_path);
            }
        }
    }

    /// Executes `next` wrapped in idempotency tracking when `Idempotency-Key` is present
    /// on a non-`GET`/`HEAD`/`OPTIONS` non-SSE request.
    pub async fn execute(
        &self,
        principal: &str,
        req: axum::extract::Request,
        next: axum::middleware::Next,
    ) -> Response {
        if matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS) {
            return next.run(req).await;
        }
        // Never intercept SSE event streams (e.g. POST /agent/events on Cloudflare tunnels).
        let is_sse_accept = req
            .headers()
            .get(header::ACCEPT)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.contains("text/event-stream"))
            .unwrap_or(false);
        if is_sse_accept {
            return next.run(req).await;
        }

        let Some(raw_key) = req
            .headers()
            .get("idempotency-key")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
        else {
            return next.run(req).await;
        };

        if raw_key.len() > MAX_KEY_LEN {
            return (
                StatusCode::BAD_REQUEST,
                axum::Json(serde_json::json!({
                    "error": "Idempotency-Key must be at most 256 characters"
                })),
            )
                .into_response();
        }

        let method = req.method().as_str().to_string();
        let path = req.uri().path().to_string();

        match self.begin(principal, &raw_key, &method, &path) {
            BeginOutcome::Replay(stored) => stored.into_replay_response(),
            BeginOutcome::InFlight => (
                StatusCode::CONFLICT,
                axum::Json(serde_json::json!({ "error": "idempotency_in_flight" })),
            )
                .into_response(),
            BeginOutcome::KeyReused => (
                StatusCode::UNPROCESSABLE_ENTITY,
                axum::Json(serde_json::json!({ "error": "idempotency_key_reused" })),
            )
                .into_response(),
            BeginOutcome::Proceed(guard) => {
                let resp = next.run(req).await;
                let status = resp.status();
                let is_sse_resp = resp
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .map(|s| s.contains("text/event-stream"))
                    .unwrap_or(false);
                let cacheable = !is_sse_resp
                    && (status.is_success() || status.is_client_error())
                    && status != StatusCode::REQUEST_TIMEOUT
                    && status != StatusCode::TOO_MANY_REQUESTS;
                if !cacheable {
                    guard.abandon();
                    return resp;
                }

                let content_type = resp
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .map(ToOwned::to_owned);
                let (parts, body) = resp.into_parts();
                match to_bytes(body, MAX_BUFFER_BODY_BYTES).await {
                    Ok(bytes) => {
                        if bytes.len() <= MAX_STORED_BODY_BYTES {
                            guard.complete(status.as_u16(), content_type, &bytes);
                        } else {
                            guard.abandon();
                        }
                        Response::from_parts(parts, Body::from(bytes))
                    }
                    Err(_) => {
                        guard.abandon();
                        (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            axum::Json(serde_json::json!({
                                "error": "response body exceeded buffer limit"
                            })),
                        )
                            .into_response()
                    }
                }
            }
        }
    }
}

const B64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub fn base64url_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64URL[((n >> 18) & 0x3F) as usize] as char);
        out.push(B64URL[((n >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64URL[((n >> 6) & 0x3F) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(B64URL[(n & 0x3F) as usize] as char);
        }
    }
    out
}

pub fn base64url_decode(raw: &str) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u32> {
        match b {
            b'A'..=b'Z' => Some((b - b'A') as u32),
            b'a'..=b'z' => Some((b - b'a' + 26) as u32),
            b'0'..=b'9' => Some((b - b'0' + 52) as u32),
            b'-' | b'+' => Some(62),
            b'_' | b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = raw
        .bytes()
        .filter(|b| *b != b'=' && !b.is_ascii_whitespace())
        .collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        match chunk.len() {
            4 => {
                let n = (val(chunk[0])? << 18)
                    | (val(chunk[1])? << 12)
                    | (val(chunk[2])? << 6)
                    | val(chunk[3])?;
                out.push(((n >> 16) & 0xFF) as u8);
                out.push(((n >> 8) & 0xFF) as u8);
                out.push((n & 0xFF) as u8);
            }
            3 => {
                let n = (val(chunk[0])? << 18) | (val(chunk[1])? << 12) | (val(chunk[2])? << 6);
                out.push(((n >> 16) & 0xFF) as u8);
                out.push(((n >> 8) & 0xFF) as u8);
            }
            2 => {
                let n = (val(chunk[0])? << 18) | (val(chunk[1])? << 12);
                out.push(((n >> 16) & 0xFF) as u8);
            }
            1 => return None,
            _ => {}
        }
    }
    Some(out)
}
