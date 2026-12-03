//! Crash-honest Zero-Knowledge Encrypted Mailbox Worker (`docs/hollow-server-spec.md` §2.3–§2.8).
//!
//! Polls `mailbox/{node}/{device}-{seq}` for each paired companion device, verifies
//! `XChaCha20-Poly1305` AEAD envelopes bound to `hollow-mailbox-v1|{tenant}|{node}|{device}|{seq}`,
//! executes each action once through the real `axum::Router` under that device's
//! companion token + `Idempotency-Key`, writes encrypted receipts to
//! `mailbox/phone/{device}/{node}`, advances `mailbox_cursors`, and deletes
//! processed envelopes in strict §2.8 crash-safe order.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use axum::body::{to_bytes, Body};
use axum::http::{header, Method, Request, StatusCode};
use axum::Router;
use hollow_store::{now_rfc3339, CompanionDeviceRow, ScopedTokenRecord, SecretBox};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use tower::ServiceExt;

use crate::cloud_sync::CloudSyncCoordinator;
use crate::http::idempotency::base64url_decode;
use crate::service::{ApiError, Service};

/// Maximum retained receipts per `(device, node)` object (`§2.5`).
const MAX_RECEIPTS: usize = 200;
/// Maximum allowed message age (`24 hours`, `§2.4` / `§2.8`).
const MAX_MESSAGE_AGE_SECS: i64 = 24 * 3600;
/// Allowed future clock skew (`5 minutes`, `§2.8`).
const MAX_FUTURE_SKEW_SECS: i64 = 5 * 60;
/// Prune `mailbox_done` rows older than 7 days (`§2.8`).
const DONE_RETENTION_SECS: i64 = 7 * 86_400;

/// In-process authentication extension attached ONLY by [`MailboxWorker`] when
/// replaying a decrypted mailbox action through [`axum::Router`]. External TCP
/// requests cannot forge Rust type extensions.
#[derive(Clone, Debug)]
pub struct MailboxInternalPrincipal(pub ScopedTokenRecord);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpecMailboxEnvelope {
    pub format: String,
    pub tenant_id: String,
    pub node_id: String,
    pub device_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<i64>,
    pub sent_at: String,
    pub ciphertext: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpecMailboxMessage {
    pub v: u32,
    pub action_id: String,
    pub idempotency_key: String,
    pub kind: String,
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub body: Option<String>,
    pub created_at: String,
    pub device: String,
    pub seq: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecReceiptItem {
    pub action_id: String,
    pub seq: i64,
    /// `"done"` | `"duplicate"` | `"failed"` | `"refused"` | `"expired"`.
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_status: Option<u16>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpecMailboxReceipts {
    pub v: u32,
    pub node_id: String,
    pub acked_seq: i64,
    pub updated_at: String,
    pub receipts: Vec<SpecReceiptItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MailboxWorkerStatus {
    #[serde(default)]
    pub enabled: bool,
    pub last_poll_at: Option<String>,
    pub last_error: Option<String>,
    #[serde(default, alias = "cursors")]
    pub device_cursors: HashMap<String, i64>,
}

impl MailboxWorkerStatus {
    pub fn load(data_root: &Path) -> Option<Self> {
        let bytes = std::fs::read(MailboxWorker::status_path(data_root)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }
}

/// Fault-injection stop point for §6 test #5 crash verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashStopPoint {
    AfterStep3HandlerRun,
    AfterStep4ReceiptsPut,
    AfterStep5LocalCursorSave,
}

pub fn message_aad(tenant: &str, node: &str, device: &str, seq: i64) -> String {
    format!("hollow-mailbox-v1|{tenant}|{node}|{device}|{seq}")
}

pub fn receipts_aad(tenant: &str, device: &str, node: &str) -> String {
    format!("hollow-mailbox-v1|{tenant}|phone|{device}|{node}|receipts")
}

pub fn message_object_key(node: &str, device: &str, seq: i64) -> String {
    format!("mailbox/{node}/{device}-{seq}")
}

pub fn receipts_object_key(device: &str, node: &str) -> String {
    format!("mailbox/phone/{device}/{node}")
}

/// Computes `(start_cursor, needs_receipts_rewrite)` per §2.8 & §6 `worker_start_cursor`.
pub fn compute_worker_start_cursor(
    local_cursor: Option<i64>,
    receipts_acked: Option<i64>,
) -> (i64, bool) {
    let lc = local_cursor.unwrap_or(0);
    let ra = receipts_acked.unwrap_or(0);
    let start = lc.max(ra);
    let needs_rewrite = lc > ra && lc > 0;
    (start, needs_rewrite)
}

/// Exclusive `<data_root>/mailbox.lock` guard (`§2.8`: one worker per data dir).
pub struct MailboxLockGuard {
    _file: File,
}

impl MailboxLockGuard {
    pub fn try_acquire(data_root: &Path) -> Option<Self> {
        let _ = std::fs::create_dir_all(data_root);
        let lock_path = data_root.join("mailbox.lock");
        let file = std::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)
            .ok()?;
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if rc != 0 {
                return None;
            }
        }
        Some(Self { _file: file })
    }
}

pub struct MailboxWorker {
    data_root: PathBuf,
    node_id: String,
    service: Arc<Service>,
    cloud_sync: Arc<CloudSyncCoordinator>,
    router: Router,
    boot_reconciled: Mutex<HashSet<String>>,
    revoked_drained: Mutex<HashSet<String>>,
}

impl MailboxWorker {
    pub fn new(
        data_root: PathBuf,
        node_id: String,
        service: Arc<Service>,
        cloud_sync: Arc<CloudSyncCoordinator>,
        router: Router,
    ) -> Arc<Self> {
        Arc::new(Self {
            data_root,
            node_id,
            service,
            cloud_sync,
            router,
            boot_reconciled: Mutex::new(HashSet::new()),
            revoked_drained: Mutex::new(HashSet::new()),
        })
    }

    pub fn status_path(data_root: &Path) -> PathBuf {
        data_root.join("mailbox-status.json")
    }

    /// Spawns the background §2.8 polling loop (every 30s, once at startup,
    /// immediately on wall-clock wake jump, with 5m backoff after 10 failures).
    pub fn spawn(
        self: Arc<Self>,
        mut shutdown: tokio::sync::watch::Receiver<bool>,
    ) -> Option<tokio::task::JoinHandle<()>> {
        let lock = MailboxLockGuard::try_acquire(&self.data_root)?;
        Some(tokio::spawn(async move {
            let _keep_lock = lock;
            let base_interval = Duration::from_secs(30);
            let backoff_interval = Duration::from_secs(300);
            let mut consecutive_failures: u32 = 0;

            // Initial startup pass (§2.8).
            if self.poll_once().await.is_err() {
                consecutive_failures = 1;
            }

            let mut last_wall = SystemTime::now();
            loop {
                let wait = if consecutive_failures >= 10 {
                    backoff_interval
                } else {
                    base_interval
                };
                tokio::select! {
                    _ = tokio::time::sleep(wait) => {
                        let now_wall = SystemTime::now();
                        let jumped = now_wall
                            .duration_since(last_wall)
                            .map(|d| d > base_interval * 2)
                            .unwrap_or(false);
                        last_wall = now_wall;
                        if jumped {
                            tracing::info!("wall-clock wake jump detected; draining encrypted mailbox");
                        }
                        match self.poll_once().await {
                            Ok(_) => consecutive_failures = 0,
                            Err(e) => {
                                consecutive_failures = consecutive_failures.saturating_add(1);
                                tracing::debug!(
                                    failures = consecutive_failures,
                                    error = %e.sentence(),
                                    "mailbox poll failed"
                                );
                            }
                        }
                    }
                    _ = shutdown.changed() => {
                        if *shutdown.borrow() {
                            break;
                        }
                    }
                }
            }
        }))
    }

    /// Runs one complete pass across all paired `companion_devices`.
    pub async fn poll_once(&self) -> Result<usize, ApiError> {
        self.poll_once_with_fault(None).await
    }

    /// Runs one pass with an optional fault-injection stop point (`§6` test #5).
    pub async fn poll_once_with_fault(
        &self,
        fault: Option<CrashStopPoint>,
    ) -> Result<usize, ApiError> {
        let Some((tenant_id, mbx_box)) = self.cloud_sync.unlock_worker_mailbox()? else {
            return Ok(0);
        };

        // Prune `mailbox_done` entries older than 7 days.
        if let Ok(cutoff) = (OffsetDateTime::now_utc() - time::Duration::seconds(DONE_RETENTION_SECS))
            .format(&time::format_description::well_known::Rfc3339)
        {
            let _ = self.service.prune_mailbox_done_older_than(&cutoff).await;
        }

        let devices = self.service.list_companion_devices().await?;
        let mut processed_total = 0usize;
        let mut cursor_map = HashMap::new();
        let mut last_err: Option<String> = None;

        for dev in devices {
            if dev.revoked {
                let already_empty = self
                    .revoked_drained
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .contains(&dev.device_id);
                if already_empty {
                    continue;
                }
            }

            match self
                .poll_device(&tenant_id, &mbx_box, &dev, fault)
                .await
            {
                Ok((count, cursor, reached_empty)) => {
                    processed_total += count;
                    cursor_map.insert(dev.device_id.clone(), cursor);
                    if dev.revoked && reached_empty {
                        self.revoked_drained
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .insert(dev.device_id);
                    }
                    if fault.is_some() && count > 0 {
                        break;
                    }
                }
                Err(e) => {
                    last_err = Some(e.sentence());
                }
            }
        }

        let status = MailboxWorkerStatus {
            enabled: true,
            last_poll_at: Some(now_rfc3339()),
            last_error: last_err.clone(),
            device_cursors: cursor_map,
        };
        self.persist_status(&status);

        if let Some(err) = last_err {
            return Err(ApiError::BadRequest(err));
        }
        Ok(processed_total)
    }

    async fn poll_device(
        &self,
        tenant: &str,
        mbx_box: &SecretBox,
        dev: &CompanionDeviceRow,
        fault: Option<CrashStopPoint>,
    ) -> Result<(usize, i64, bool), ApiError> {
        let local_cur = self.service.get_mailbox_cursor(&dev.device_id).await?;
        let mut receipts_doc = self
            .read_receipts(tenant, mbx_box, &dev.device_id)
            .await?;
        let receipts_acked = receipts_doc.as_ref().map(|r| r.acked_seq);

        let (mut cursor, needs_rewrite) = compute_worker_start_cursor(local_cur, receipts_acked);

        let first_since_boot = {
            let mut guard = self
                .boot_reconciled
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            guard.insert(dev.device_id.clone())
        };

        if first_since_boot {
            if needs_rewrite {
                let mut doc = receipts_doc.take().unwrap_or_else(|| SpecMailboxReceipts {
                    v: 1,
                    node_id: self.node_id.clone(),
                    acked_seq: cursor,
                    updated_at: now_rfc3339(),
                    receipts: Vec::new(),
                });
                doc.acked_seq = cursor;
                doc.updated_at = now_rfc3339();
                self.write_receipts(tenant, mbx_box, &dev.device_id, &doc)
                    .await?;
                receipts_doc = Some(doc);
            }
            if local_cur.unwrap_or(0) < cursor {
                self.service
                    .set_mailbox_cursor(&dev.device_id, cursor)
                    .await?;
            }
            if cursor > 0 {
                let stale_key = message_object_key(&self.node_id, &dev.device_id, cursor);
                let _ = self.cloud_sync.delete_mailbox_raw(&stale_key).await;
            }
        }

        let mut doc = receipts_doc.unwrap_or_else(|| SpecMailboxReceipts {
            v: 1,
            node_id: self.node_id.clone(),
            acked_seq: cursor,
            updated_at: now_rfc3339(),
            receipts: Vec::new(),
        });

        let mut handled = 0usize;
        let reached_empty;
        loop {
            let next_seq = cursor + 1;
            let msg_key = message_object_key(&self.node_id, &dev.device_id, next_seq);
            let Some(raw_bytes) = self.cloud_sync.read_mailbox_raw(&msg_key).await? else {
                reached_empty = true;
                break;
            };

            // Step 1: Parse & decrypt envelope (§2.4 steps 1–3).
            let receipt = match self.open_and_validate_envelope(
                tenant,
                mbx_box,
                &dev.device_id,
                next_seq,
                &raw_bytes,
            ) {
                Err((bad_action_id, bad_msg)) => SpecReceiptItem {
                    action_id: bad_action_id,
                    seq: next_seq,
                    status: "failed".into(),
                    http_status: None,
                    message: Some(bad_msg),
                    at: Some(now_rfc3339()),
                },
                Ok(msg) => {
                    if is_message_expired(&msg.created_at) {
                        SpecReceiptItem {
                            action_id: msg.action_id,
                            seq: next_seq,
                            status: "expired".into(),
                            http_status: None,
                            message: Some("Message waited more than 24 hours.".into()),
                            at: Some(now_rfc3339()),
                        }
                    } else if dev.revoked {
                        SpecReceiptItem {
                            action_id: msg.action_id,
                            seq: next_seq,
                            status: "refused".into(),
                            http_status: Some(401),
                            message: Some("Companion token has been revoked.".into()),
                            at: Some(now_rfc3339()),
                        }
                    } else {
                        let Some(token_rec) = self
                            .service
                            .get_active_scoped_token_by_id(&dev.token_id)
                            .await?
                        else {
                            // Token expired or deleted -> refused receipt (§2.8).
                            let r = SpecReceiptItem {
                                action_id: msg.action_id,
                                seq: next_seq,
                                status: "refused".into(),
                                http_status: Some(401),
                                message: Some("Companion token expired or was revoked.".into()),
                                at: Some(now_rfc3339()),
                            };
                            self.commit_step_4_5_6(
                                tenant,
                                mbx_box,
                                &dev.device_id,
                                &msg_key,
                                next_seq,
                                &mut doc,
                                r,
                                fault,
                            )
                            .await?;
                            cursor = next_seq;
                            handled += 1;
                            if fault.is_some() {
                                return Ok((handled, cursor, false));
                            }
                            continue;
                        };

                        // Step 2: Check `mailbox_done` (§2.8 step 2).
                        if let Some(prev_http) =
                            self.service.lookup_mailbox_done(&msg.action_id).await?
                        {
                            SpecReceiptItem {
                                action_id: msg.action_id,
                                seq: next_seq,
                                status: "duplicate".into(),
                                http_status: Some(prev_http),
                                message: None,
                                at: Some(now_rfc3339()),
                            }
                        } else {
                            // Step 3: Dispatch through router with `Idempotency-Key` (§2.4 step 4–5).
                            match self.execute_through_router(&msg, token_rec).await {
                                RouterDispatchOutcome::RetryLater => {
                                    // 5xx / 408 / 429 / 409 in-flight: leave message and retry next pass.
                                    return Ok((handled, cursor, false));
                                }
                                RouterDispatchOutcome::Settled {
                                    status,
                                    http_status,
                                    message,
                                } => {
                                    if status == "done" || status == "duplicate" {
                                        self.service
                                            .record_mailbox_done(
                                                &msg.action_id,
                                                &dev.device_id,
                                                http_status,
                                            )
                                            .await?;
                                    }
                                    if fault == Some(CrashStopPoint::AfterStep3HandlerRun) {
                                        return Ok((handled + 1, cursor, false));
                                    }
                                    SpecReceiptItem {
                                        action_id: msg.action_id,
                                        seq: next_seq,
                                        status,
                                        http_status: Some(http_status),
                                        message,
                                        at: Some(now_rfc3339()),
                                    }
                                }
                            }
                        }
                    }
                }
            };

            self.commit_step_4_5_6(
                tenant,
                mbx_box,
                &dev.device_id,
                &msg_key,
                next_seq,
                &mut doc,
                receipt,
                fault,
            )
            .await?;
            cursor = next_seq;
            handled += 1;
            if fault.is_some() {
                return Ok((handled, cursor, false));
            }
        }

        Ok((handled, cursor, reached_empty))
    }

    #[allow(clippy::too_many_arguments)]
    async fn commit_step_4_5_6(
        &self,
        tenant: &str,
        mbx_box: &SecretBox,
        device_id: &str,
        msg_key: &str,
        seq: i64,
        doc: &mut SpecMailboxReceipts,
        receipt: SpecReceiptItem,
        fault: Option<CrashStopPoint>,
    ) -> Result<(), ApiError> {
        // Step 4: PUT receipts object with `acked_seq = seq` (newest 200).
        doc.receipts
            .retain(|r| !(r.action_id == receipt.action_id && r.seq == receipt.seq));
        doc.receipts.push(receipt);
        if doc.receipts.len() > MAX_RECEIPTS {
            let excess = doc.receipts.len() - MAX_RECEIPTS;
            doc.receipts.drain(0..excess);
        }
        doc.acked_seq = seq;
        doc.updated_at = now_rfc3339();
        self.write_receipts(tenant, mbx_box, device_id, doc).await?;

        if fault == Some(CrashStopPoint::AfterStep4ReceiptsPut) {
            return Ok(());
        }

        // Step 5: Save `cursor = seq` locally.
        self.service.set_mailbox_cursor(device_id, seq).await?;

        if fault == Some(CrashStopPoint::AfterStep5LocalCursorSave) {
            return Ok(());
        }

        // Step 6: DELETE `mailbox/{node}/{device}-{seq}` (harmless if it fails).
        let _ = self.cloud_sync.delete_mailbox_raw(msg_key).await;
        Ok(())
    }

    fn open_and_validate_envelope(
        &self,
        tenant: &str,
        mbx_box: &SecretBox,
        device_id: &str,
        expected_seq: i64,
        raw_bytes: &[u8],
    ) -> Result<SpecMailboxMessage, (String, String)> {
        let env: SpecMailboxEnvelope = serde_json::from_slice(raw_bytes)
            .map_err(|_| (format!("seq-{expected_seq}"), "unreadable".to_string()))?;
        if env.format != "hollow-mailbox-v1"
            || env.tenant_id != tenant
            || env.node_id != self.node_id
            || env.device_id != device_id
            || env.seq != Some(expected_seq)
        {
            return Err((format!("seq-{expected_seq}"), "unreadable".into()));
        }
        let aad = message_aad(tenant, &self.node_id, device_id, expected_seq);
        let pt = mbx_box
            .open(&aad, &env.ciphertext)
            .map_err(|_| (format!("seq-{expected_seq}"), "unreadable".to_string()))?;
        let msg: SpecMailboxMessage = serde_json::from_str(&pt)
            .map_err(|_| (format!("seq-{expected_seq}"), "unreadable".to_string()))?;
        if msg.v != 1 || msg.device != device_id || msg.seq != expected_seq {
            return Err((msg.action_id, "unreadable".into()));
        }
        Ok(msg)
    }

    async fn execute_through_router(
        &self,
        msg: &SpecMailboxMessage,
        token_rec: ScopedTokenRecord,
    ) -> RouterDispatchOutcome {
        let (method_str, path_str, body_bytes) = if msg.kind == "wake" && msg.path.is_empty() {
            (
                "POST",
                "/node/wake",
                msg.body
                    .as_deref()
                    .and_then(base64url_decode)
                    .unwrap_or_default(),
            )
        } else {
            let decoded = match msg.body.as_deref() {
                Some(b64) if !b64.is_empty() => match base64url_decode(b64) {
                    Some(bytes) => bytes,
                    None => {
                        return RouterDispatchOutcome::Settled {
                            status: "failed".into(),
                            http_status: 400,
                            message: Some("invalid base64 body in mailbox message".into()),
                        };
                    }
                },
                _ => Vec::new(),
            };
            (msg.method.as_str(), msg.path.as_str(), decoded)
        };

        let Ok(method) = Method::from_bytes(method_str.as_bytes()) else {
            return RouterDispatchOutcome::Settled {
                status: "failed".into(),
                http_status: 400,
                message: Some(format!("invalid HTTP method `{method_str}`")),
            };
        };

        let mut builder = Request::builder()
            .method(method)
            .uri(path_str)
            .header(header::HOST, "127.0.0.1:8787")
            .header("Idempotency-Key", &msg.idempotency_key);
        if !body_bytes.is_empty() {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
        }

        let Ok(mut req) = builder.body(Body::from(body_bytes)) else {
            return RouterDispatchOutcome::Settled {
                status: "failed".into(),
                http_status: 400,
                message: Some("invalid request URI in mailbox message".into()),
            };
        };
        req.extensions_mut()
            .insert(MailboxInternalPrincipal(token_rec));

        let resp = match self.router.clone().oneshot(req).await {
            Ok(r) => r,
            Err(never) => match never {},
        };
        let code = resp.status();
        let is_replay = resp.headers().contains_key("idempotent-replay");
        let resp_bytes = to_bytes(resp.into_body(), 256 * 1024)
            .await
            .unwrap_or_default();
        let err_text = extract_error_message(&resp_bytes);

        // 5xx, 408, 429, or 409 idempotency_in_flight -> retry next pass (§2.4 step 5).
        if code.is_server_error()
            || code == StatusCode::REQUEST_TIMEOUT
            || code == StatusCode::TOO_MANY_REQUESTS
            || (code == StatusCode::CONFLICT
                && err_text
                    .as_deref()
                    .map(|m| m.contains("idempotency_in_flight"))
                    .unwrap_or(false))
        {
            return RouterDispatchOutcome::RetryLater;
        }

        if code.is_success() {
            return RouterDispatchOutcome::Settled {
                status: if is_replay {
                    "duplicate".into()
                } else {
                    "done".into()
                },
                http_status: code.as_u16(),
                message: None,
            };
        }

        if code == StatusCode::UNAUTHORIZED || code == StatusCode::FORBIDDEN {
            return RouterDispatchOutcome::Settled {
                status: "refused".into(),
                http_status: code.as_u16(),
                message: err_text,
            };
        }

        // Other 4xx (including stored 4xx replays!) -> `failed`, NEVER `duplicate` (§2.4 step 5).
        RouterDispatchOutcome::Settled {
            status: "failed".into(),
            http_status: code.as_u16(),
            message: err_text,
        }
    }

    async fn read_receipts(
        &self,
        tenant: &str,
        mbx_box: &SecretBox,
        device_id: &str,
    ) -> Result<Option<SpecMailboxReceipts>, ApiError> {
        let key = receipts_object_key(device_id, &self.node_id);
        let Some(raw) = self.cloud_sync.read_mailbox_raw(&key).await? else {
            return Ok(None);
        };
        let Ok(env) = serde_json::from_slice::<SpecMailboxEnvelope>(&raw) else {
            return Ok(None);
        };
        if env.format != "hollow-mailbox-v1"
            || env.tenant_id != tenant
            || env.node_id != self.node_id
            || env.device_id != device_id
        {
            return Ok(None);
        }
        let aad = receipts_aad(tenant, device_id, &self.node_id);
        let Ok(pt) = mbx_box.open(&aad, &env.ciphertext) else {
            return Ok(None);
        };
        let Ok(doc) = serde_json::from_str::<SpecMailboxReceipts>(&pt) else {
            return Ok(None);
        };
        Ok(Some(doc))
    }

    async fn write_receipts(
        &self,
        tenant: &str,
        mbx_box: &SecretBox,
        device_id: &str,
        doc: &SpecMailboxReceipts,
    ) -> Result<(), ApiError> {
        let pt = serde_json::to_string(doc)
            .map_err(|e| ApiError::Internal(format!("serialize mailbox receipts: {e}")))?;
        let aad = receipts_aad(tenant, device_id, &self.node_id);
        let ciphertext = mbx_box
            .seal(&aad, &pt)
            .map_err(|e| ApiError::Internal(format!("seal mailbox receipts: {e}")))?;
        let env = SpecMailboxEnvelope {
            format: "hollow-mailbox-v1".into(),
            tenant_id: tenant.to_string(),
            node_id: self.node_id.clone(),
            device_id: device_id.to_string(),
            seq: None,
            sent_at: now_rfc3339(),
            ciphertext,
        };
        let wire = serde_json::to_vec(&env)
            .map_err(|e| ApiError::Internal(format!("encode mailbox receipts envelope: {e}")))?;
        let key = receipts_object_key(device_id, &self.node_id);
        self.cloud_sync.write_mailbox_raw(&key, &wire).await
    }

    fn persist_status(&self, status: &MailboxWorkerStatus) {
        let path = Self::status_path(&self.data_root);
        let tmp = self.data_root.join("mailbox-status.json.tmp");
        if let Ok(bytes) = serde_json::to_vec_pretty(status) {
            if std::fs::write(&tmp, bytes).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }
}

enum RouterDispatchOutcome {
    RetryLater,
    Settled {
        status: String,
        http_status: u16,
        message: Option<String>,
    },
}

fn is_message_expired(created_at: &str) -> bool {
    let Ok(ts) = OffsetDateTime::parse(created_at, &time::format_description::well_known::Rfc3339)
    else {
        return false;
    };
    let now = OffsetDateTime::now_utc();
    // Treat `created_at` up to 5 minutes in the future as `now` (§2.8 clock skew).
    let effective_created = if ts > now && (ts - now).whole_seconds() <= MAX_FUTURE_SKEW_SECS {
        now
    } else {
        ts
    };
    (now - effective_created).whole_seconds() > MAX_MESSAGE_AGE_SECS
}

fn extract_error_message(body: &[u8]) -> Option<String> {
    if body.is_empty() {
        return None;
    }
    if let Ok(val) = serde_json::from_slice::<serde_json::Value>(body) {
        if let Some(msg) = val
            .get("message")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            return Some(msg.to_string());
        }
        if let Some(err) = val
            .get("error")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            return Some(err.to_string());
        }
    }
    let raw = String::from_utf8_lossy(body).trim().to_string();
    (!raw.is_empty()).then_some(raw)
}
