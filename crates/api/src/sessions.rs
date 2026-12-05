//! Tier 1 — Imperative Session API (`Pillar 1` & `Pillar 2`).
//!
//! Exposes stateful, lease-governed automation sessions over HTTP and MCP so
//! external orchestrators, scripts, and MCP clients can step a profile's browser
//! directly through `hollow-cdp`'s verified [`Ref`] handles, 14 typed actions,
//! multi-tab target switching, scoped network capture, and interactive playbook
//! recording — without raw CDP port scraping or nested LLM overhead.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hollow_cdp::{
    attach_first_page, attach_tab, CdpClient, DialogPolicy, DialogWatcher, InputRealism, Key,
    Locator, Modifiers, NetworkCapturedEntry, NetworkTap, NetworkWatchSpec, ObserveOptions,
    PageSnapshot, Ref, RefTable, ScreenshotFormat, ScrollTarget, Tab, WaitFor,
};
use hollow_core::ProfileId;
use hollow_gateway::ActionBudget;
use serde::{Deserialize, Serialize};
use time::{Duration as TimeDuration, OffsetDateTime};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::launch::Launcher;
use crate::playbooks::{PlaybookInput, PlaybookParameter, PlaybookStep, PlaybookView};
use crate::service::Service;
use crate::vault::{contains_secret_handle, resolve_secret_handles, NavigationPolicy, SecretTaint};

pub const DEFAULT_SESSION_BUDGET: u32 = 250;
pub const MAX_SESSION_BUDGET: u32 = 5_000;
pub const DEFAULT_SESSION_LEASE_SECS: u64 = 900; // 15 minutes (Decision A3)
pub const MAX_SESSION_LEASE_SECS: u64 = 14_400;
pub const MAX_ACTION_JOURNAL_ENTRIES: usize = 100;
const ATTACH_DEADLINE: Duration = Duration::from_secs(20);

/// Risk tier recorded in a session's [`ActionJournalEntry`] to govern mid-flight failover.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, Default,
)]
#[serde(rename_all = "snake_case")]
pub enum SessionRiskClass {
    #[default]
    ReadSilent,
    LocalReversible,
    HighStakesCommit,
}

/// Append-only record of a completed imperative action inside a [`SessionHub`] session.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ActionJournalEntry {
    pub step_seq: u64,
    pub timestamp: String,
    pub action: String,
    pub summary: String,
    pub risk_class: SessionRiskClass,
    pub url_after: String,
    pub secret_tainted: bool,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SessionExpirePolicy {
    /// Release the automation session while leaving the user's browser open (`Decision A3`).
    #[default]
    DetachKeepBrowser,
    /// Stop the profile's browser when the session lease expires or is closed.
    StopBrowser,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum InputRealismMode {
    #[default]
    Instant,
    NaturalSeeded,
}

impl InputRealismMode {
    pub fn to_cdp(self, profile_id: ProfileId) -> InputRealism {
        match self {
            Self::Instant => InputRealism::Instant,
            Self::NaturalSeeded => {
                let bytes = profile_id.as_uuid().as_bytes();
                let seed = u64::from_le_bytes([
                    bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
                ]);
                InputRealism::NaturalSeeded { seed }
            }
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SessionOpenSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_budget: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease_ttl_secs: Option<u64>,
    #[serde(default)]
    pub on_expire: SessionExpirePolicy,
    #[serde(default)]
    pub input_realism: InputRealismMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub navigation_policy: Option<NavigationPolicy>,
    #[serde(default)]
    pub themed: bool,
    /// When `true`, automatically records imperative steps (`Navigate`, `Click`,
    /// `Fill`, `Press`, `Select`, `Wait`) in memory for 1-click Playbook compilation.
    #[serde(default)]
    pub record_trace: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SessionView {
    pub id: String,
    pub profile_id: ProfileId,
    pub active_target_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_id: Option<String>,
    pub url: String,
    pub actions_remaining: u32,
    pub action_budget: u32,
    pub lease_expires_at: String,
    pub on_expire: SessionExpirePolicy,
    pub input_realism: InputRealismMode,
    pub recording: bool,
    pub recorded_steps: usize,
    pub secret_tainted: bool,
    pub network_watching: bool,
    /// Which layer applied this session's fingerprint (`"engine"`, `"cdp"`, or `"none"`).
    #[serde(default)]
    pub fingerprint_applied_by: hollow_core::FingerprintAppliedBy,
    /// Rotatable writer lease token; worker harnesses must present the current lease.
    #[serde(default)]
    pub lease_id: String,
    /// Count of recorded entries in this session's [`ActionJournalEntry`] log.
    #[serde(default)]
    pub journal_entries: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SessionObserveRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element_limit: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_limit: Option<usize>,
    #[serde(default = "default_true")]
    pub include_text: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roles: Option<Vec<String>>,
    #[serde(default)]
    pub include_hidden: bool,
    #[serde(default)]
    pub viewport_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_selector: Option<String>,
    /// When set to a previous `snapshot_id`, also computes `added_or_changed_elements`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_from: Option<String>,
    /// When true and the active URL matches the previous observation in this session,
    /// replaces unchanged elements/text with a compact delta to conserve MCP context tokens.
    #[serde(default)]
    pub compact_delta: bool,
    /// When true (default), automatically attaches to newly spawned OAuth/3DS popup
    /// windows and recovers to the opener tab when a popup closes.
    #[serde(default = "default_true")]
    pub auto_follow_popups: bool,
    /// When true, renders numbered `[1]..[N]` Set-of-Marks badges over visible
    /// interactive elements in an isolated world, captures a JPEG frame, and
    /// removes the overlay immediately.
    #[serde(default)]
    pub include_som: bool,
}

/// Anti-bot, 3D Secure, or 2FA/OTP friction wall detected during [`SessionHub::observe`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DetectedChallenge {
    /// `'captcha'` | `'three_ds'` | `'two_factor'`.
    pub kind: String,
    pub provider: String,
    pub summary: String,
    pub recommended_action: String,
}

/// Completed download saved into the profile's isolated `task-downloads/` directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SessionDownloadEntry {
    pub filename: String,
    pub bytes: u64,
    pub sha256: String,
    pub modified_at: String,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SessionObservation {
    pub session_id: String,
    pub snapshot_id: String,
    pub active_target_id: String,
    #[schemars(with = "Vec<serde_json::Value>")]
    pub tabs: Vec<Tab>,
    #[schemars(with = "serde_json::Value")]
    pub snapshot: PageSnapshot,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Vec<serde_json::Value>>")]
    pub added_or_changed_elements: Option<Vec<Ref>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub challenge: Option<DetectedChallenge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub som_screenshot_base64: Option<String>,
    pub actions_remaining: u32,
}

/// Closed 14-verb imperative action union for stateful sessions.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SessionAction {
    Navigate {
        url: String,
    },
    Click {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snapshot_id: Option<String>,
        reference: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        modifier: Option<String>,
    },
    Fill {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snapshot_id: Option<String>,
        reference: String,
        value: String,
    },
    Press {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snapshot_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
        key: String,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        meta: bool,
    },
    Select {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snapshot_id: Option<String>,
        reference: String,
        option: String,
    },
    Toggle {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snapshot_id: Option<String>,
        reference: String,
    },
    Hover {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snapshot_id: Option<String>,
        reference: String,
    },
    Scroll {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snapshot_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
        #[serde(default)]
        dx: f64,
        #[serde(default = "default_scroll_dy")]
        dy: f64,
        /// Optional `"top"` or `"bottom"` edge jump.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        edge: Option<String>,
    },
    Wait {
        /// `"selector"`, `"text"`, `"load"`, or `"network_idle"`.
        kind: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
    },
    SwitchTab {
        target_id: String,
    },
    /// Switches focus to the newest non-active popup/OAuth tab (or back to the primary tab).
    FocusPopup,
    NewTab {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<String>,
    },
    CloseTab {
        target_id: String,
    },
    UploadFile {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snapshot_id: Option<String>,
        reference: String,
        files: Vec<String>,
    },
    HandleDialog {
        accept: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt_text: Option<String>,
    },
    Extract {
        expression: String,
        /// `"isolated"` (default, invisible to MainWorld) or `"main"`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        world: Option<String>,
        #[serde(default)]
        rows: bool,
    },
    Screenshot {
        /// `"png"` (default) or `"jpeg"`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        format: Option<String>,
        #[serde(default)]
        full_page: bool,
    },
}

fn default_scroll_dy() -> f64 {
    480.0
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SessionActResult {
    pub session_id: String,
    pub action: String,
    pub outcome: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
    pub active_target_id: String,
    pub actions_remaining: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SessionNetworkConfigRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url_pattern: Option<String>,
    #[serde(default)]
    pub content_types: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_entries: Option<usize>,
    #[serde(default = "default_true")]
    pub capture_body: bool,
    /// Optional URL glob patterns to block at the browser network layer.
    #[serde(default)]
    pub blocked_urls: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StopRecordingRequest {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("{0}")]
    BadRequest(String),
    #[error("no such profile")]
    NoSuchProfile,
    #[error("no such session")]
    NoSuchSession,
    #[error("profile {0} already has an active automation session; close it first")]
    SessionAlreadyOpen(String),
    #[error("snapshot mismatch: expected {expected:?}, got {got:?}; call observe again")]
    StaleSnapshot { expected: String, got: String },
    #[error("action budget exhausted ({0} total actions spent)")]
    BudgetExhausted(u32),
    #[error("session lease {0:?} has been revoked or rotated")]
    LeaseRevoked(String),
    #[error("policy violation: {0}")]
    PolicyViolation(String),
    #[error("browser failure: {0}")]
    Browser(String),
}

struct LiveSession {
    id: String,
    profile_id: ProfileId,
    debug_port: u16,
    budget: ActionBudget,
    lease_ttl: Duration,
    on_expire: SessionExpirePolicy,
    input_realism: InputRealismMode,
    navigation_policy: Option<NavigationPolicy>,
    fingerprint_applied_by: hollow_core::FingerprintAppliedBy,
    inner: Mutex<SessionState>,
}

struct SessionState {
    client: CdpClient,
    browser_client: Option<CdpClient>,
    active_target_id: String,
    last_url: String,
    epoch: u64,
    snapshot_id: Option<String>,
    last_elements: Vec<Ref>,
    refs: RefTable,
    _dialogs: DialogWatcher,
    network_tap: Option<NetworkTap>,
    taint: SecretTaint,
    /// Plaintext secrets this session filled; scrubbed from everything it returns.
    scrubber: crate::redact::SecretScrubber,
    recording: bool,
    recorded_steps: Vec<PlaybookStep>,
    recorded_params: Vec<PlaybookParameter>,
    lease_id: String,
    step_seq: u64,
    journal: VecDeque<ActionJournalEntry>,
    last_touched: Instant,
    known_target_ids: std::collections::HashSet<String>,
    downloads_dir: std::path::PathBuf,
}

pub struct SessionHub {
    launcher: Arc<Launcher>,
    service: Arc<Service>,
    sessions: Mutex<HashMap<String, Arc<LiveSession>>>,
    #[cfg(test)]
    test_journals: Mutex<HashMap<String, (String, Vec<ActionJournalEntry>)>>,
}

impl SessionHub {
    pub fn new(launcher: Arc<Launcher>, service: Arc<Service>) -> Self {
        Self {
            launcher,
            service,
            sessions: Mutex::new(HashMap::new()),
            #[cfg(test)]
            test_journals: Mutex::new(HashMap::new()),
        }
    }

    #[cfg(test)]
    pub(crate) async fn seed_test_session(
        &self,
        session_id: impl Into<String>,
        lease_id: impl Into<String>,
        entries: Vec<ActionJournalEntry>,
    ) {
        self.test_journals
            .lock()
            .await
            .insert(session_id.into(), (lease_id.into(), entries));
    }

    #[cfg(test)]
    pub(crate) async fn current_test_lease(&self, session_id: &str) -> Option<String> {
        self.test_journals
            .lock()
            .await
            .get(session_id)
            .map(|(l, _)| l.clone())
    }

    /// Reaps expired session leases according to each session's [`SessionExpirePolicy`].
    pub async fn reap_expired(&self) {
        let expired: Vec<Arc<LiveSession>> = {
            let mut map = self.sessions.lock().await;
            let mut dead_ids = Vec::new();
            for (id, s) in map.iter() {
                if let Ok(guard) = s.inner.try_lock() {
                    if guard.last_touched.elapsed() > s.lease_ttl {
                        dead_ids.push(id.clone());
                    }
                }
            }
            dead_ids
                .into_iter()
                .filter_map(|id| map.remove(&id))
                .collect()
        };

        for session in expired {
            {
                let inner = session.inner.lock().await;
                inner.refs.release(&inner.client).await;
                inner.client.close().await;
                if let Some(ref bc) = inner.browser_client {
                    bc.close().await;
                }
            }
            if session.on_expire == SessionExpirePolicy::StopBrowser {
                let _ = self.launcher.stop(&session.profile_id).await;
            }
        }
    }

    pub async fn open(
        &self,
        profile_id: ProfileId,
        spec: SessionOpenSpec,
    ) -> Result<SessionView, SessionError> {
        self.reap_expired().await;

        let budget_total = spec
            .action_budget
            .unwrap_or(DEFAULT_SESSION_BUDGET)
            .clamp(1, MAX_SESSION_BUDGET);
        let ttl_secs = spec
            .lease_ttl_secs
            .unwrap_or(DEFAULT_SESSION_LEASE_SECS)
            .clamp(10, MAX_SESSION_LEASE_SECS);

        let profile = self
            .service
            .get_profile(&profile_id)
            .await
            .map_err(|_| SessionError::NoSuchProfile)?;

        {
            let map = self.sessions.lock().await;
            if let Some(existing) = map.values().find(|s| s.profile_id == profile_id) {
                return Err(SessionError::SessionAlreadyOpen(existing.id.clone()));
            }
        }

        let port = match self.launcher.debug_port(&profile_id).await {
            Some(p) => p,
            None => {
                let upstream = self
                    .service
                    .profile_proxy(&profile_id)
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                let identity = match profile.identity_id {
                    Some(iid) => Some(
                        self.service
                            .get_identity(&iid)
                            .await
                            .map_err(|e| SessionError::Browser(e.to_string()))?,
                    ),
                    None => None,
                };
                let launched = self
                    .launcher
                    .launch(&profile, upstream.as_ref(), identity.as_ref(), spec.themed)
                    .await
                    .map_err(|e| {
                        let svc = Arc::clone(&self.service);
                        tokio::spawn(async move {
                            let _ = svc
                                .record_velocity_event(&profile_id, "launch", "failed")
                                .await;
                        });
                        SessionError::Browser(e.to_string())
                    })?;
                self.launcher
                    .finalize_post_launch(&self.service, &profile, &launched)
                    .await;
                launched.debug_port
            }
        };

        let target = attach_page_with_backoff(port)
            .await
            .map_err(|e| SessionError::Browser(e.to_string()))?;
        let client = CdpClient::connect(&target.ws_url)
            .await
            .map_err(|e| SessionError::Browser(e.to_string()))?;
        if let Err(e) = client.setup().await {
            client.close().await;
            return Err(SessionError::Browser(e.to_string()));
        }
        let _ = client.enable_agent_domains().await;
        let downloads_dir = self
            .launcher
            .data_root()
            .join("profiles")
            .join(profile_id.to_string())
            .join("task-downloads");
        let _ = std::fs::create_dir_all(&downloads_dir);
        let browser_client = if let Ok(b_info) = hollow_cdp::browser_endpoint(port).await {
            if let Ok(bc) =
                CdpClient::connect_with_timeout(&b_info.websocket_url, Duration::from_secs(3)).await
            {
                let _ = bc
                    .send(
                        "Browser.setDownloadBehavior",
                        serde_json::json!({
                            "behavior": "allow",
                            "downloadPath": downloads_dir.to_string_lossy(),
                            "eventsEnabled": true,
                        }),
                    )
                    .await;
                Some(bc)
            } else {
                None
            }
        } else {
            None
        };
        let initial_tabs = client.tabs().await.unwrap_or_default();
        let mut known_target_ids: std::collections::HashSet<String> =
            initial_tabs.into_iter().map(|t| t.id).collect();
        known_target_ids.insert(target.info.id.clone());
        let dialogs =
            DialogWatcher::spawn(&client, DialogPolicy::Accept, Some(String::new())).await;
        let url = client
            .current_url()
            .await
            .unwrap_or_else(|_| target.info.url.clone());

        let effective_realism = match spec.input_realism {
            InputRealismMode::Instant if profile.settings.humanize_input => {
                InputRealismMode::NaturalSeeded
            }
            other => other,
        };
        let _ = self
            .service
            .record_velocity_event(&profile_id, "session_open", "ok")
            .await;

        let fingerprint_applied_by = self.launcher.fingerprint_applied_by(&profile_id).await;
        let id = format!("ses_{}", Uuid::new_v4().simple());
        let session = Arc::new(LiveSession {
            id: id.clone(),
            profile_id,
            debug_port: port,
            budget: ActionBudget::new(budget_total),
            lease_ttl: Duration::from_secs(ttl_secs),
            on_expire: spec.on_expire,
            input_realism: effective_realism,
            navigation_policy: spec.navigation_policy,
            fingerprint_applied_by,
            inner: Mutex::new(SessionState {
                client,
                browser_client,
                active_target_id: target.info.id,
                last_url: url,
                epoch: 0,
                snapshot_id: None,
                last_elements: Vec::new(),
                refs: RefTable::default(),
                _dialogs: dialogs,
                network_tap: None,
                taint: SecretTaint::default(),
                scrubber: crate::redact::SecretScrubber::new(),
                recording: spec.record_trace,
                recorded_steps: Vec::new(),
                recorded_params: Vec::new(),
                lease_id: format!("lease_{}", Uuid::new_v4().simple()),
                step_seq: 0,
                journal: VecDeque::new(),
                last_touched: Instant::now(),
                known_target_ids,
                downloads_dir,
            }),
        });

        let view = Self::view_of(&session).await;
        self.sessions.lock().await.insert(id, session);
        Ok(view)
    }

    pub async fn list(&self) -> Vec<SessionView> {
        self.reap_expired().await;
        let list: Vec<Arc<LiveSession>> = {
            let map = self.sessions.lock().await;
            map.values().cloned().collect()
        };
        let mut views = Vec::with_capacity(list.len());
        for s in list {
            views.push(Self::view_of(&s).await);
        }
        views
    }

    pub async fn get(&self, id: &str) -> Result<SessionView, SessionError> {
        self.reap_expired().await;
        let s = self.lookup(id).await?;
        Ok(Self::view_of(&s).await)
    }

    pub async fn profile_of(&self, id: &str) -> Result<ProfileId, SessionError> {
        let s = self.lookup(id).await?;
        Ok(s.profile_id)
    }

    pub async fn close(&self, id: &str, stop_browser: Option<bool>) -> Result<(), SessionError> {
        self.close_with_lease(id, stop_browser, None).await
    }

    pub async fn close_with_lease(
        &self,
        id: &str,
        stop_browser: Option<bool>,
        expected_lease: Option<&str>,
    ) -> Result<(), SessionError> {
        if let Some(want) = expected_lease {
            let s = self.lookup(id).await?;
            let inner = s.inner.lock().await;
            verify_lease(Some(want), &inner.lease_id)?;
        }
        let session = self
            .sessions
            .lock()
            .await
            .remove(id)
            .ok_or(SessionError::NoSuchSession)?;
        {
            let inner = session.inner.lock().await;
            inner.refs.release(&inner.client).await;
            inner.client.close().await;
            if let Some(ref bc) = inner.browser_client {
                bc.close().await;
            }
        }
        let should_stop =
            stop_browser.unwrap_or(session.on_expire == SessionExpirePolicy::StopBrowser);
        if should_stop {
            let _ = self.launcher.stop(&session.profile_id).await;
        }
        Ok(())
    }

    /// Rotates a session's writer `lease_id` atomically without closing the browser tab,
    /// revoking any zombie worker process while preserving `RefTable`, `SecretTaint`, and `ActionJournal`.
    pub async fn rotate_lease(&self, id: &str) -> Result<String, SessionError> {
        #[cfg(test)]
        if let Some((lease, _)) = self.test_journals.lock().await.get_mut(id) {
            let next = format!("lease_{}", Uuid::new_v4().simple());
            *lease = next.clone();
            return Ok(next);
        }
        let session = self.lookup(id).await?;
        let mut inner = session.inner.lock().await;
        inner.last_touched = Instant::now();
        let next = format!("lease_{}", Uuid::new_v4().simple());
        inner.lease_id = next.clone();
        Ok(next)
    }

    /// Returns the append-only [`ActionJournalEntry`] log for mid-flight failover and audit proofs.
    pub async fn journal(&self, id: &str) -> Result<Vec<ActionJournalEntry>, SessionError> {
        #[cfg(test)]
        if let Some((_, entries)) = self.test_journals.lock().await.get(id) {
            return Ok(entries.clone());
        }
        let session = self.lookup(id).await?;
        let inner = session.inner.lock().await;
        Ok(inner.journal.iter().cloned().collect())
    }

    /// Returns `true` if any completed step in this session was classified as [`SessionRiskClass::HighStakesCommit`].
    pub async fn has_high_stakes_action(&self, id: &str) -> Result<bool, SessionError> {
        #[cfg(test)]
        if let Some((_, entries)) = self.test_journals.lock().await.get(id) {
            return Ok(entries
                .iter()
                .any(|e| e.risk_class == SessionRiskClass::HighStakesCommit));
        }
        let session = self.lookup(id).await?;
        let inner = session.inner.lock().await;
        Ok(inner
            .journal
            .iter()
            .any(|e| e.risk_class == SessionRiskClass::HighStakesCommit))
    }

    pub async fn observe(
        &self,
        id: &str,
        req: SessionObserveRequest,
    ) -> Result<SessionObservation, SessionError> {
        self.observe_with_lease(id, req, None).await
    }

    pub async fn observe_with_lease(
        &self,
        id: &str,
        req: SessionObserveRequest,
        expected_lease: Option<&str>,
    ) -> Result<SessionObservation, SessionError> {
        self.reap_expired().await;
        let session = self.lookup(id).await?;
        let mut inner = session.inner.lock().await;
        verify_lease(expected_lease, &inner.lease_id)?;
        inner.last_touched = Instant::now();

        // OAuth / 3DS Popup Auto-Follow & Closed-Popup Recovery:
        // 1. If a newly spawned popup tab appeared since the last observation and
        //    `auto_follow_popups` is enabled, attach to it automatically.
        // 2. If the active popup tab closed (returning to the opener), re-attach to
        //    the remaining live tab so `observe` never fails on a closed target.
        if let Ok(live_tabs) = inner.client.tabs().await {
            let active_still_alive = live_tabs.iter().any(|t| t.id == inner.active_target_id);
            let newest_popup = if req.auto_follow_popups {
                live_tabs
                    .iter()
                    .find(|t| !inner.known_target_ids.contains(&t.id) && !t.background)
                    .map(|t| t.id.clone())
            } else {
                None
            };
            for t in &live_tabs {
                inner.known_target_ids.insert(t.id.clone());
            }
            let switch_to = newest_popup.or_else(|| {
                (!active_still_alive)
                    .then(|| live_tabs.first().map(|t| t.id.clone()))
                    .flatten()
            });
            if let Some(next_tid) = switch_to {
                if let Ok(new_client) =
                    attach_tab(session.debug_port, &next_tid, Duration::from_secs(5)).await
                {
                    if new_client.setup().await.is_ok() {
                        let _ = new_client.enable_agent_domains().await;
                        let _ = new_client.activate_tab(&next_tid).await;
                        let dialogs = DialogWatcher::spawn(
                            &new_client,
                            DialogPolicy::Accept,
                            Some(String::new()),
                        )
                        .await;
                        inner.refs.release(&inner.client).await;
                        inner.client.close().await;
                        inner.client = new_client;
                        inner.active_target_id = next_tid;
                        inner.snapshot_id = None;
                        inner.refs = RefTable::default();
                        inner._dialogs = dialogs;
                    }
                }
            }
        } else if let Ok(reattached) =
            attach_first_page(session.debug_port, Duration::from_secs(5)).await
        {
            if let Ok(new_client) = CdpClient::connect(&reattached.ws_url).await {
                if new_client.setup().await.is_ok() {
                    let _ = new_client.enable_agent_domains().await;
                    let dialogs = DialogWatcher::spawn(
                        &new_client,
                        DialogPolicy::Accept,
                        Some(String::new()),
                    )
                    .await;
                    inner.client = new_client;
                    inner.active_target_id = reattached.info.id.clone();
                    inner.known_target_ids.insert(reattached.info.id);
                    inner.snapshot_id = None;
                    inner.refs = RefTable::default();
                    inner._dialogs = dialogs;
                }
            }
        }

        let opts = ObserveOptions {
            element_limit: req
                .element_limit
                .unwrap_or(hollow_cdp::DEFAULT_ELEMENT_LIMIT)
                .clamp(1, 500),
            text_limit: req
                .text_limit
                .unwrap_or(hollow_cdp::DEFAULT_TEXT_LIMIT)
                .clamp(0, 32_000),
            include_text: req.include_text,
            roles: req.roles,
            include_hidden: req.include_hidden,
            viewport_only: req.viewport_only,
            scope_selector: req.scope_selector,
        };

        // Release previous V8 remote object handles before building the next table.
        inner.refs.release(&inner.client).await;

        let (mut snapshot, table) = inner
            .client
            .observe(&opts)
            .await
            .map_err(|e| SessionError::Browser(e.to_string()))?;
        let on_page = inner.client.sensitive_field_values().await;
        crate::redact::scrub_snapshot(&mut snapshot, &inner.scrubber, &on_page);

        let same_url_as_prev = !inner.last_url.is_empty()
            && inner.last_url == snapshot.url
            && !inner.last_elements.is_empty();
        let should_compute_diff = req
            .diff_from
            .as_ref()
            .is_some_and(|prev_id| inner.snapshot_id.as_deref() == Some(prev_id.as_str()))
            || (req.compact_delta && same_url_as_prev);

        let delta: Option<Vec<Ref>> = if should_compute_diff {
            let prev_set: std::collections::HashSet<(&str, &str, Option<&str>)> = inner
                .last_elements
                .iter()
                .map(|e| (e.role.as_str(), e.name.as_str(), e.value.as_deref()))
                .collect();
            Some(
                snapshot
                    .elements
                    .iter()
                    .filter(|e| {
                        !prev_set.contains(&(e.role.as_str(), e.name.as_str(), e.value.as_deref()))
                    })
                    .cloned()
                    .collect(),
            )
        } else {
            None
        };

        let full_elements_for_state = snapshot.elements.clone();
        if req.compact_delta && same_url_as_prev {
            if let Some(ref changed) = delta {
                snapshot.elements = changed.clone();
            }
            if snapshot.text.len() > 512 {
                let mut boundary = 512;
                while !snapshot.text.is_char_boundary(boundary) {
                    boundary -= 1;
                }
                snapshot.text.truncate(boundary);
                snapshot.text.push_str(
                    "\n[unchanged page text elided in compact_delta mode; pass compact_delta=false for full text]",
                );
            }
        }

        inner.epoch += 1;
        let snap_id = format!("snap_{}", inner.epoch);
        inner.snapshot_id = Some(snap_id.clone());
        inner.last_url = snapshot.url.clone();
        inner.last_elements = full_elements_for_state;
        inner.refs = table;

        let mut tabs = inner.client.tabs().await.unwrap_or_default();
        for t in &mut tabs {
            t.focused = t.id == inner.active_target_id;
        }

        let iframe_srcs = collect_iframe_srcs_isolated(&inner.client).await;
        let challenge = detect_page_challenge(&snapshot, &iframe_srcs);
        let som_screenshot_base64 = if req.include_som {
            capture_som_annotated_jpeg(&inner.client).await
        } else {
            None
        };

        Ok(SessionObservation {
            session_id: session.id.clone(),
            snapshot_id: snap_id,
            active_target_id: inner.active_target_id.clone(),
            tabs,
            snapshot,
            added_or_changed_elements: delta,
            challenge,
            som_screenshot_base64,
            actions_remaining: session.budget.remaining(),
        })
    }

    pub async fn act(
        &self,
        id: &str,
        action: SessionAction,
    ) -> Result<SessionActResult, SessionError> {
        self.act_with_lease(id, action, None).await
    }

    pub async fn act_with_lease(
        &self,
        id: &str,
        action: SessionAction,
        expected_lease: Option<&str>,
    ) -> Result<SessionActResult, SessionError> {
        self.reap_expired().await;
        let session = self.lookup(id).await?;
        let mut inner = session.inner.lock().await;
        verify_lease(expected_lease, &inner.lease_id)?;
        session
            .budget
            .spend()
            .map_err(|e| SessionError::BudgetExhausted(e.total))?;

        inner.last_touched = Instant::now();
        let realism = session.input_realism.to_cdp(session.profile_id);
        let risk_class = classify_session_action_risk(
            &action,
            &inner.last_url,
            &inner.last_elements,
            inner.taint.is_tainted(),
        );

        let check_epoch =
            |supplied: &Option<String>, current: &Option<String>| -> Result<(), SessionError> {
                if let Some(want) = supplied {
                    let cur = current.clone().unwrap_or_else(|| "<none>".into());
                    if want != &cur {
                        return Err(SessionError::StaleSnapshot {
                            expected: cur,
                            got: want.clone(),
                        });
                    }
                }
                Ok(())
            };

        let (kind, outcome, data) = match &action {
            SessionAction::Navigate { url } => {
                inner
                    .taint
                    .check_navigation(url, session.navigation_policy.as_ref())
                    .map_err(SessionError::PolicyViolation)?;
                let landed = inner
                    .client
                    .navigate(url, Duration::from_secs(45))
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                inner.last_url = landed.clone();
                if inner.recording {
                    inner
                        .recorded_steps
                        .push(PlaybookStep::Navigate { url: url.clone() });
                }
                ("navigate", format!("navigated to {landed}"), None)
            }
            SessionAction::Click {
                snapshot_id,
                reference,
                modifier,
            } => {
                check_epoch(snapshot_id, &inner.snapshot_id)?;
                let rec_label = ref_locator_hint(&inner.last_elements, reference);
                let coords = inner
                    .client
                    .click_ref_with_realism(&inner.refs, reference, realism, modifier.as_deref())
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                if inner.recording {
                    if let Some(loc) = rec_label {
                        inner
                            .recorded_steps
                            .push(PlaybookStep::Click { locator: loc });
                    }
                }
                ("click", format!("clicked {reference}"), Some(coords))
            }
            SessionAction::Fill {
                snapshot_id,
                reference,
                value,
            } => {
                check_epoch(snapshot_id, &inner.snapshot_id)?;
                let meta = inner
                    .client
                    .ref_input_metadata(&inner.refs, reference)
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                let resolved = resolve_secret_handles(
                    &self.service,
                    session.profile_id,
                    value,
                    &meta.frame_origin,
                    Some(&meta.input_type),
                )
                .await
                .map_err(SessionError::PolicyViolation)?;
                if resolved.used_secrets {
                    inner.taint.record_secret_use(resolved.permitted_origins);
                }
                inner.scrubber.add(resolved.secret_values.iter().cloned());
                inner
                    .client
                    .fill_ref_with_realism(&inner.refs, reference, &resolved.plaintext, realism)
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                if inner.recording {
                    if let Some(loc) = ref_locator_hint(&inner.last_elements, reference) {
                        let scrubbed = if contains_secret_handle(value) {
                            value.clone()
                        } else if meta.input_type == "password" {
                            let idx = inner.recorded_params.len() + 1;
                            let pname = format!("password_{idx}");
                            inner.recorded_params.push(PlaybookParameter {
                                name: pname.clone(),
                                description: "Scrubbed password input captured during recording"
                                    .into(),
                                required: true,
                                default_value: None,
                            });
                            format!("{{{{param.{pname}}}}}")
                        } else {
                            value.clone()
                        };
                        inner.recorded_steps.push(PlaybookStep::Fill {
                            locator: loc,
                            value: scrubbed,
                        });
                    }
                }
                ("fill", format!("filled {reference}"), None)
            }
            SessionAction::Press {
                snapshot_id,
                reference,
                key,
                ctrl,
                alt,
                shift,
                meta,
            } => {
                check_epoch(snapshot_id, &inner.snapshot_id)?;
                let parsed_key = parse_key_name(key).map_err(SessionError::BadRequest)?;
                let mods = Modifiers {
                    ctrl: *ctrl,
                    alt: *alt,
                    shift: *shift,
                    meta: *meta,
                };
                if let Some(ref_id) = reference {
                    inner
                        .client
                        .press_ref(&inner.refs, ref_id, &parsed_key, mods)
                        .await
                        .map_err(|e| SessionError::Browser(e.to_string()))?;
                } else {
                    inner
                        .client
                        .press(&parsed_key, mods)
                        .await
                        .map_err(|e| SessionError::Browser(e.to_string()))?;
                }
                if inner.recording {
                    inner
                        .recorded_steps
                        .push(PlaybookStep::Press { key: key.clone() });
                }
                ("press", format!("pressed {key}"), None)
            }
            SessionAction::Select {
                snapshot_id,
                reference,
                option,
            } => {
                check_epoch(snapshot_id, &inner.snapshot_id)?;
                let matched = inner
                    .client
                    .select_ref(&inner.refs, reference, option)
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                if !matched {
                    return Err(SessionError::BadRequest(format!(
                        "option {option:?} not found in {reference}"
                    )));
                }
                if inner.recording {
                    if let Some(loc) = ref_locator_hint(&inner.last_elements, reference) {
                        inner.recorded_steps.push(PlaybookStep::Select {
                            locator: loc,
                            option: option.clone(),
                        });
                    }
                }
                (
                    "select",
                    format!("selected {option:?} on {reference}"),
                    None,
                )
            }
            SessionAction::Toggle {
                snapshot_id,
                reference,
            } => {
                check_epoch(snapshot_id, &inner.snapshot_id)?;
                let checked = inner
                    .client
                    .toggle_ref(&inner.refs, reference)
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                (
                    "toggle",
                    format!("toggled {reference}"),
                    Some(serde_json::json!({ "checked": checked })),
                )
            }
            SessionAction::Hover {
                snapshot_id,
                reference,
            } => {
                check_epoch(snapshot_id, &inner.snapshot_id)?;
                let coords = inner
                    .client
                    .hover_ref(&inner.refs, reference)
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                ("hover", format!("hovered {reference}"), Some(coords))
            }
            SessionAction::Scroll {
                snapshot_id,
                reference,
                dx,
                dy,
                edge,
            } => {
                check_epoch(snapshot_id, &inner.snapshot_id)?;
                if let Some(edge_name) = edge {
                    let bottom = match edge_name.to_ascii_lowercase().as_str() {
                        "bottom" => true,
                        "top" => false,
                        other => {
                            return Err(SessionError::BadRequest(format!(
                                "unknown scroll edge {other:?}; expected 'top' or 'bottom'"
                            )))
                        }
                    };
                    inner
                        .client
                        .scroll_to_edge(bottom)
                        .await
                        .map_err(|e| SessionError::Browser(e.to_string()))?;
                    ("scroll", format!("scrolled to {edge_name}"), None)
                } else if let Some(ref_id) = reference {
                    inner
                        .client
                        .scroll_ref(&inner.refs, ref_id, *dx, *dy)
                        .await
                        .map_err(|e| SessionError::Browser(e.to_string()))?;
                    ("scroll", format!("scrolled {ref_id} by ({dx}, {dy})"), None)
                } else {
                    inner
                        .client
                        .scroll_with_realism(
                            ScrollTarget::Window,
                            None,
                            *dx,
                            *dy,
                            session.input_realism.to_cdp(session.profile_id),
                        )
                        .await
                        .map_err(|e| SessionError::Browser(e.to_string()))?;
                    ("scroll", format!("scrolled window by ({dx}, {dy})"), None)
                }
            }
            SessionAction::Wait {
                kind,
                value,
                timeout_ms,
            } => {
                let timeout = Duration::from_millis(timeout_ms.unwrap_or(10_000).clamp(50, 60_000));
                let cond = parse_wait_condition(kind, value.as_deref())
                    .map_err(SessionError::BadRequest)?;
                let out = inner
                    .client
                    .wait_until(&cond, timeout)
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                if inner.recording {
                    inner.recorded_steps.push(PlaybookStep::Wait {
                        kind: kind.clone(),
                        value: value.clone(),
                        timeout_ms: Some(timeout.as_millis() as u64),
                    });
                }
                (
                    "wait",
                    if out.satisfied {
                        format!("wait({kind}) satisfied in {}ms", out.elapsed.as_millis())
                    } else {
                        format!("wait({kind}) timed out after {}ms", out.elapsed.as_millis())
                    },
                    Some(serde_json::json!({
                        "satisfied": out.satisfied,
                        "elapsed_ms": out.elapsed.as_millis() as u64,
                        "in_flight": out.in_flight,
                    })),
                )
            }
            SessionAction::SwitchTab { target_id } => {
                let new_client = attach_tab(session.debug_port, target_id, Duration::from_secs(10))
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                new_client
                    .setup()
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                let _ = new_client.activate_tab(target_id).await;
                let dialogs =
                    DialogWatcher::spawn(&new_client, DialogPolicy::Accept, Some(String::new()))
                        .await;
                let url = new_client.current_url().await.unwrap_or_default();

                inner.refs.release(&inner.client).await;
                inner.client.close().await;
                inner.client = new_client;
                inner.active_target_id = target_id.clone();
                inner.last_url = url.clone();
                inner.snapshot_id = None;
                inner.refs = RefTable::default();
                inner._dialogs = dialogs;
                (
                    "switch_tab",
                    format!("switched to tab {target_id} ({url})"),
                    None,
                )
            }
            SessionAction::FocusPopup => {
                let tabs = inner
                    .client
                    .tabs()
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                let candidate = tabs
                    .iter()
                    .rev()
                    .find(|t| t.id != inner.active_target_id && !t.background)
                    .or_else(|| tabs.iter().find(|t| t.id != inner.active_target_id))
                    .ok_or_else(|| {
                        SessionError::BadRequest("no secondary popup or tab is open".into())
                    })?;
                let next_tid = candidate.id.clone();
                let new_client = attach_tab(session.debug_port, &next_tid, Duration::from_secs(10))
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                new_client
                    .setup()
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                let _ = new_client.enable_agent_domains().await;
                let _ = new_client.activate_tab(&next_tid).await;
                let dialogs =
                    DialogWatcher::spawn(&new_client, DialogPolicy::Accept, Some(String::new()))
                        .await;
                let url = new_client.current_url().await.unwrap_or_default();
                inner.refs.release(&inner.client).await;
                inner.client.close().await;
                inner.client = new_client;
                inner.active_target_id = next_tid.clone();
                inner.known_target_ids.insert(next_tid.clone());
                inner.last_url = url.clone();
                inner.snapshot_id = None;
                inner.refs = RefTable::default();
                inner._dialogs = dialogs;
                (
                    "focus_popup",
                    format!("focused popup tab {next_tid} ({url})"),
                    Some(serde_json::json!({ "target_id": next_tid, "url": url })),
                )
            }
            SessionAction::NewTab { url } => {
                if let Some(u) = url {
                    inner
                        .taint
                        .check_navigation(u, session.navigation_policy.as_ref())
                        .map_err(SessionError::PolicyViolation)?;
                }
                let tid = inner
                    .client
                    .new_tab(url.as_deref())
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                let new_client = attach_tab(session.debug_port, &tid, Duration::from_secs(10))
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                new_client
                    .setup()
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                let _ = new_client.activate_tab(&tid).await;
                let dialogs =
                    DialogWatcher::spawn(&new_client, DialogPolicy::Accept, Some(String::new()))
                        .await;
                let landed = new_client.current_url().await.unwrap_or_default();

                inner.refs.release(&inner.client).await;
                inner.client.close().await;
                inner.client = new_client;
                inner.active_target_id = tid.clone();
                inner.last_url = landed;
                inner.snapshot_id = None;
                inner.refs = RefTable::default();
                inner._dialogs = dialogs;
                (
                    "new_tab",
                    format!("opened and switched to tab {tid}"),
                    Some(serde_json::json!({ "target_id": tid })),
                )
            }
            SessionAction::CloseTab { target_id } => {
                inner
                    .client
                    .close_tab(target_id)
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                if target_id == &inner.active_target_id {
                    if let Ok(fallback) =
                        attach_first_page(session.debug_port, Duration::from_secs(5)).await
                    {
                        if let Ok(c) = CdpClient::connect(&fallback.ws_url).await {
                            let _ = c.setup().await;
                            inner._dialogs =
                                DialogWatcher::spawn(&c, DialogPolicy::Accept, Some(String::new()))
                                    .await;
                            inner.active_target_id = fallback.info.id;
                            inner.last_url = fallback.info.url;
                            inner.client = c;
                            inner.snapshot_id = None;
                            inner.refs = RefTable::default();
                        }
                    }
                }
                ("close_tab", format!("closed tab {target_id}"), None)
            }
            SessionAction::UploadFile {
                snapshot_id,
                reference,
                files,
            } => {
                check_epoch(snapshot_id, &inner.snapshot_id)?;
                let upload_sandbox = self
                    .launcher
                    .data_root()
                    .join("profiles")
                    .join(session.profile_id.to_string())
                    .join("task-uploads");
                let safe_files = validate_session_upload_paths(&upload_sandbox, files)
                    .map_err(SessionError::PolicyViolation)?;
                inner
                    .client
                    .upload_file_ref(&inner.refs, reference, &safe_files)
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                (
                    "upload_file",
                    format!("attached {} file(s) to {reference}", safe_files.len()),
                    None,
                )
            }
            SessionAction::HandleDialog {
                accept,
                prompt_text,
            } => {
                let _ = inner
                    .client
                    .send(
                        "Page.handleJavaScriptDialog",
                        serde_json::json!({
                            "accept": accept,
                            "promptText": prompt_text.clone().unwrap_or_default(),
                        }),
                    )
                    .await;
                let records = inner._dialogs.records();
                (
                    "handle_dialog",
                    format!("dialog policy applied (accept={accept})"),
                    Some(serde_json::json!({ "handled_dialogs": records })),
                )
            }
            SessionAction::Extract {
                expression,
                world,
                rows,
            } => {
                if is_captcha_widget_probe(expression) {
                    return Ok(SessionActResult {
                        session_id: session.id.clone(),
                        active_target_id: inner.active_target_id.clone(),
                        action: "extract".into(),
                        outcome: "blocked: anti-bot challenge widget inspection is disabled; call request_human so the operator can verify in the browser window".into(),
                        data: Some(serde_json::json!({
                            "challenge_escalation_required": true,
                            "recommended_action": "request_human",
                            "message": "Do not probe or interact with CAPTCHA / Cloudflare Turnstile / reCAPTCHA / hCaptcha widgets. Call request_human immediately so the operator can complete verification in the open browser window and resume."
                        })),
                        actions_remaining: session.budget.remaining(),
                    });
                }
                let use_main = world
                    .as_deref()
                    .is_some_and(|w| w.eq_ignore_ascii_case("main"));
                let value = if *rows {
                    inner
                        .client
                        .extract_rows(expression)
                        .await
                        .map_err(|e| SessionError::Browser(e.to_string()))?
                        .value
                } else if use_main {
                    inner
                        .client
                        .extract_text(expression)
                        .await
                        .map_err(|e| SessionError::Browser(e.to_string()))?
                        .value
                } else {
                    let wrapped = format!(
                        "(() => {{ try {{ return JSON.stringify({expression}); }} catch (e) {{ return JSON.stringify('ERR: ' + e.message); }} }})()"
                    );
                    let eval = inner
                        .client
                        .evaluate_isolated(&wrapped)
                        .await
                        .map_err(|e| SessionError::Browser(e.to_string()))?;
                    eval.as_str()
                        .and_then(|s| serde_json::from_str(s).ok())
                        .unwrap_or_else(|| eval.value.unwrap_or(serde_json::Value::Null))
                };
                ("extract", "extracted value".into(), Some(value))
            }
            SessionAction::Screenshot { format, full_page } => {
                let fmt = match format.as_deref().map(str::to_ascii_lowercase).as_deref() {
                    Some("jpeg") | Some("jpg") => ScreenshotFormat::Jpeg,
                    _ => ScreenshotFormat::Png,
                };
                let shot = inner
                    .client
                    .screenshot(fmt, *full_page)
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                let b64 = encode_base64(&shot.data);
                (
                    "screenshot",
                    format!("captured {} ({} bytes)", fmt.mime(), shot.data.len()),
                    Some(serde_json::json!({
                        "mime_type": fmt.mime(),
                        "bytes": shot.data.len(),
                        "base64": b64,
                    })),
                )
            }
        };

        // Nothing a session returns may carry a credential: neither a secret it
        // filled nor the current value of a credential field (an `extract` in
        // either world can reach those).
        let on_page = inner.client.sensitive_field_values().await;
        let outcome = inner.scrubber.scrub_with(&outcome, &on_page);
        let data = data.map(|mut d| {
            inner.scrubber.scrub_json_with(&mut d, &on_page);
            d
        });

        inner.step_seq += 1;
        let entry = ActionJournalEntry {
            step_seq: inner.step_seq,
            timestamp: hollow_store::now_rfc3339(),
            action: kind.to_string(),
            summary: outcome.clone(),
            risk_class,
            url_after: inner.last_url.clone(),
            secret_tainted: inner.taint.is_tainted(),
        };
        if inner.journal.len() >= MAX_ACTION_JOURNAL_ENTRIES {
            inner.journal.pop_front();
        }
        inner.journal.push_back(entry);

        Ok(SessionActResult {
            session_id: session.id.clone(),
            action: kind.to_string(),
            outcome,
            data,
            active_target_id: inner.active_target_id.clone(),
            actions_remaining: session.budget.remaining(),
        })
    }

    pub async fn tabs(&self, id: &str) -> Result<Vec<Tab>, SessionError> {
        let session = self.lookup(id).await?;
        let mut inner = session.inner.lock().await;
        inner.last_touched = Instant::now();
        let mut tabs = inner
            .client
            .tabs()
            .await
            .map_err(|e| SessionError::Browser(e.to_string()))?;
        for t in &mut tabs {
            t.focused = t.id == inner.active_target_id;
        }
        Ok(tabs)
    }

    pub async fn configure_network(
        &self,
        id: &str,
        cfg: SessionNetworkConfigRequest,
    ) -> Result<SessionView, SessionError> {
        let session = self.lookup(id).await?;
        let mut inner = session.inner.lock().await;
        inner.last_touched = Instant::now();
        if !cfg.blocked_urls.is_empty() {
            inner
                .client
                .set_blocked_urls(&cfg.blocked_urls)
                .await
                .map_err(|e| SessionError::Browser(e.to_string()))?;
        }
        let tap = NetworkTap::spawn(
            &inner.client,
            NetworkWatchSpec {
                url_pattern: cfg.url_pattern,
                content_types: cfg.content_types,
                max_entries: cfg.max_entries.unwrap_or(64),
                capture_body: cfg.capture_body,
            },
        )
        .await
        .map_err(|e| SessionError::Browser(e.to_string()))?;
        inner.network_tap = Some(tap);
        drop(inner);
        Ok(Self::view_of(&session).await)
    }

    pub async fn read_network(
        &self,
        id: &str,
        clear: bool,
    ) -> Result<Vec<NetworkCapturedEntry>, SessionError> {
        self.read_network_filtered(id, clear, None, false).await
    }

    pub async fn read_network_filtered(
        &self,
        id: &str,
        clear: bool,
        url_contains: Option<&str>,
        json_only: bool,
    ) -> Result<Vec<NetworkCapturedEntry>, SessionError> {
        let session = self.lookup(id).await?;
        let mut inner = session.inner.lock().await;
        inner.last_touched = Instant::now();
        let Some(ref tap) = inner.network_tap else {
            return Ok(Vec::new());
        };
        let entries = tap.entries();
        if clear {
            tap.clear();
        }
        let needle = url_contains
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());
        let entries = entries
            .into_iter()
            .filter(|e| {
                if let Some(ref sub) = needle {
                    if !e.url.to_ascii_lowercase().contains(sub) {
                        return false;
                    }
                }
                if json_only {
                    let mime_json = e.mime_type.to_ascii_lowercase().contains("json");
                    let body_json = e.body.as_deref().is_some_and(|b| {
                        let t = b.trim_start();
                        t.starts_with('{') || t.starts_with('[')
                    });
                    if !mime_json && !body_json {
                        return false;
                    }
                }
                true
            })
            .map(|e| inner.scrubber.scrub_serde(&e))
            .collect();
        Ok(entries)
    }

    /// Lists completed downloads saved into the session's `task-downloads/` directory.
    pub async fn list_downloads(
        &self,
        id: &str,
    ) -> Result<Vec<SessionDownloadEntry>, SessionError> {
        let session = self.lookup(id).await?;
        let dir = {
            let mut inner = session.inner.lock().await;
            inner.last_touched = Instant::now();
            inner.downloads_dir.clone()
        };
        let Ok(rd) = std::fs::read_dir(&dir) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for entry in rd.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if fname.starts_with('.') || fname.ends_with(".crdownload") {
                continue;
            }
            if let Ok(bytes) = std::fs::read(&path) {
                let sha256: String = hollow_store::sha256_bytes(&bytes)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                let modified_at = entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .map(|t| {
                        time::OffsetDateTime::from(t)
                            .format(&time::format_description::well_known::Rfc3339)
                            .unwrap_or_default()
                    })
                    .unwrap_or_default();
                out.push(SessionDownloadEntry {
                    filename: fname.to_string(),
                    bytes: bytes.len() as u64,
                    sha256,
                    modified_at,
                });
            }
        }
        out.sort_by(|a, b| b.modified_at.cmp(&a.modified_at));
        Ok(out)
    }

    /// Snapshots any Playbook steps & parameters recorded during this session (`Tier 0` compiler).
    pub async fn recorded_trace(
        &self,
        id: &str,
    ) -> Result<(Vec<PlaybookStep>, Vec<PlaybookParameter>), SessionError> {
        let session = self.lookup(id).await?;
        let inner = session.inner.lock().await;
        Ok((inner.recorded_steps.clone(), inner.recorded_params.clone()))
    }

    /// Captures a lightweight viewport JPEG data URL for the Flight Recorder (`None` if secret-tainted).
    pub async fn capture_compact_frame(&self, id: &str) -> Option<(String, String)> {
        let session = self.lookup(id).await.ok()?;
        let inner = session.inner.try_lock().ok()?;
        if inner.taint.is_tainted() {
            return None;
        }
        let out = tokio::time::timeout(
            Duration::from_millis(800),
            inner.client.send(
                "Page.captureScreenshot",
                serde_json::json!({
                    "format": "jpeg",
                    "quality": 38,
                    "optimizeForSpeed": true,
                    "captureBeyondViewport": false,
                }),
            ),
        )
        .await
        .ok()?
        .ok()?;
        let b64 = out.get("data")?.as_str()?;
        let url = inner.last_url.clone();
        let data_url = format!("data:image/jpeg;base64,{b64}");
        Some((url, data_url))
    }

    pub async fn start_recording(&self, id: &str) -> Result<SessionView, SessionError> {
        let session = self.lookup(id).await?;
        {
            let mut inner = session.inner.lock().await;
            inner.last_touched = Instant::now();
            inner.recording = true;
            inner.recorded_steps.clear();
            inner.recorded_params.clear();
        }
        Ok(Self::view_of(&session).await)
    }

    pub async fn stop_recording(
        &self,
        id: &str,
        req: StopRecordingRequest,
    ) -> Result<PlaybookView, SessionError> {
        let session = self.lookup(id).await?;
        let (steps, params) = {
            let mut inner = session.inner.lock().await;
            inner.last_touched = Instant::now();
            inner.recording = false;
            (
                std::mem::take(&mut inner.recorded_steps),
                std::mem::take(&mut inner.recorded_params),
            )
        };
        if steps.is_empty() {
            return Err(SessionError::BadRequest(
                "no session actions were recorded before stopping".into(),
            ));
        }
        self.service
            .create_playbook(PlaybookInput {
                name: req.name,
                description: req.description,
                parameters: params,
                steps,
                proofs: Vec::new(),
                on_locator_miss: Default::default(),
            })
            .await
            .map_err(|e| SessionError::BadRequest(e.to_string()))
    }

    async fn lookup(&self, id: &str) -> Result<Arc<LiveSession>, SessionError> {
        self.sessions
            .lock()
            .await
            .get(id)
            .cloned()
            .ok_or(SessionError::NoSuchSession)
    }

    async fn view_of(s: &LiveSession) -> SessionView {
        let inner = s.inner.lock().await;
        let remaining_ttl = s.lease_ttl.saturating_sub(inner.last_touched.elapsed());
        let exp = OffsetDateTime::now_utc() + TimeDuration::seconds(remaining_ttl.as_secs() as i64);
        let lease_expires_at = exp
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_default();
        SessionView {
            id: s.id.clone(),
            profile_id: s.profile_id,
            active_target_id: inner.active_target_id.clone(),
            snapshot_id: inner.snapshot_id.clone(),
            url: inner.last_url.clone(),
            actions_remaining: s.budget.remaining(),
            action_budget: s.budget.total(),
            lease_expires_at,
            on_expire: s.on_expire,
            input_realism: s.input_realism,
            recording: inner.recording,
            recorded_steps: inner.recorded_steps.len(),
            secret_tainted: inner.taint.is_tainted(),
            network_watching: inner.network_tap.is_some(),
            fingerprint_applied_by: s.fingerprint_applied_by,
            lease_id: inner.lease_id.clone(),
            journal_entries: inner.journal.len(),
        }
    }
}

fn verify_lease(expected: Option<&str>, current: &str) -> Result<(), SessionError> {
    if let Some(want) = expected.map(str::trim).filter(|s| !s.is_empty()) {
        if want != current {
            return Err(SessionError::LeaseRevoked(want.to_string()));
        }
    }
    Ok(())
}

async fn attach_page_with_backoff(
    port: u16,
) -> Result<hollow_cdp::PageTarget, hollow_cdp::CdpError> {
    let started = Instant::now();
    let mut delay = Duration::from_millis(250);
    loop {
        let remaining = ATTACH_DEADLINE.saturating_sub(started.elapsed());
        let attempt = remaining
            .min(Duration::from_secs(10))
            .max(Duration::from_secs(1));
        match attach_first_page(port, attempt).await {
            Ok(t) => return Ok(t),
            Err(e) if started.elapsed() + delay < ATTACH_DEADLINE => {
                tracing::debug!(port, error = %e, "waiting for initial page target");
                tokio::time::sleep(delay).await;
                delay = (delay * 2).min(Duration::from_secs(2));
            }
            Err(e) => return Err(e),
        }
    }
}

const HIGH_STAKES_LABELS: &[&str] = &[
    "pay now",
    "confirm payment",
    "place order",
    "complete purchase",
    "buy now",
    "wire transfer",
    "send money",
    "delete account",
    "delete repository",
    "permanently delete",
    "destroy",
    "revoke key",
];

/// Classifies an imperative [`SessionAction`] into a [`SessionRiskClass`] for `PreToolUse` gates
/// and mid-flight failover safety (`HighStakesCommit` halts automatic failover to prevent double-submit).
pub fn classify_session_action_risk(
    action: &SessionAction,
    current_url: &str,
    elements: &[Ref],
    taint_active: bool,
) -> SessionRiskClass {
    match action {
        SessionAction::UploadFile { .. } => SessionRiskClass::HighStakesCommit,
        SessionAction::Navigate { url } | SessionAction::NewTab { url: Some(url) } => {
            if taint_active {
                let cur_host = session_host_lower(current_url);
                let next_host = session_host_lower(url);
                if cur_host.is_some() && next_host.is_some() && cur_host != next_host {
                    return SessionRiskClass::HighStakesCommit;
                }
            }
            SessionRiskClass::ReadSilent
        }
        SessionAction::Click { reference, .. }
        | SessionAction::Press {
            reference: Some(reference),
            ..
        } => {
            if let Some(el) = elements.iter().find(|r| r.id == *reference) {
                let hay = format!(
                    "{} {}",
                    el.name.to_ascii_lowercase(),
                    el.value.as_deref().unwrap_or("").to_ascii_lowercase()
                );
                if HIGH_STAKES_LABELS.iter().any(|p| hay.contains(p)) {
                    return SessionRiskClass::HighStakesCommit;
                }
            }
            SessionRiskClass::LocalReversible
        }
        SessionAction::Extract { expression, .. } => {
            let lower = expression.to_ascii_lowercase();
            if lower.contains("document.cookie")
                || lower.contains("localstorage")
                || lower.contains("sessionstorage")
                || lower.contains("indexeddb")
            {
                SessionRiskClass::HighStakesCommit
            } else {
                SessionRiskClass::ReadSilent
            }
        }
        SessionAction::Fill { .. }
        | SessionAction::Press { .. }
        | SessionAction::Select { .. }
        | SessionAction::Toggle { .. }
        | SessionAction::CloseTab { .. }
        | SessionAction::HandleDialog { .. } => SessionRiskClass::LocalReversible,
        SessionAction::Hover { .. }
        | SessionAction::Scroll { .. }
        | SessionAction::Wait { .. }
        | SessionAction::SwitchTab { .. }
        | SessionAction::FocusPopup
        | SessionAction::NewTab { url: None }
        | SessionAction::Screenshot { .. } => SessionRiskClass::ReadSilent,
    }
}

fn session_host_lower(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let after_scheme = trimmed.split_once("://").map(|(_, r)| r).unwrap_or(trimmed);
    let authority = after_scheme.split(&['/', '?', '#'][..]).next()?.trim();
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, h)| h)
        .unwrap_or(authority);
    let host = if let Some(rest) = host_port.strip_prefix('[') {
        rest.split(']').next()?
    } else {
        host_port.split(':').next()?
    };
    let normalized = host.trim_end_matches('.').to_ascii_lowercase();
    let normalized = normalized.strip_prefix("www.").unwrap_or(&normalized);
    (!normalized.is_empty()).then_some(normalized.to_string())
}

/// Confines `upload_file` paths strictly inside `<data_root>/profiles/<id>/task-uploads/`.
pub fn validate_session_upload_paths(
    sandbox_dir: &std::path::Path,
    files: &[String],
) -> Result<Vec<String>, String> {
    if files.is_empty() {
        return Err("upload_file requires at least one file path".into());
    }
    std::fs::create_dir_all(sandbox_dir)
        .map_err(|e| format!("could not initialize upload sandbox: {e}"))?;
    let canon_root = sandbox_dir
        .canonicalize()
        .map_err(|e| format!("could not canonicalize upload sandbox: {e}"))?;
    let mut out = Vec::with_capacity(files.len());
    for raw in files {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("upload_file path must not be empty".into());
        }
        let p = std::path::Path::new(trimmed);
        let joined = if p.is_absolute() {
            p.to_path_buf()
        } else {
            canon_root.join(p)
        };
        let canon = joined.canonicalize().map_err(|_| {
            format!("upload_file refused {trimmed:?}: file must exist inside profile task-uploads/")
        })?;
        if !canon.starts_with(&canon_root) || !canon.is_file() {
            return Err(format!(
                "upload_file refused {trimmed:?}: path escapes profile task-uploads/ sandbox"
            ));
        }
        out.push(canon.to_string_lossy().to_string());
    }
    Ok(out)
}

pub fn parse_key_name(raw: &str) -> Result<Key, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "enter" | "return" => Ok(Key::Enter),
        "tab" => Ok(Key::Tab),
        "escape" | "esc" => Ok(Key::Escape),
        "backspace" => Ok(Key::Backspace),
        "delete" => Ok(Key::Delete),
        "space" | " " => Ok(Key::Space),
        "arrowup" | "up" => Ok(Key::ArrowUp),
        "arrowdown" | "down" => Ok(Key::ArrowDown),
        "arrowleft" | "left" => Ok(Key::ArrowLeft),
        "arrowright" | "right" => Ok(Key::ArrowRight),
        "home" => Ok(Key::Home),
        "end" => Ok(Key::End),
        "pageup" => Ok(Key::PageUp),
        "pagedown" => Ok(Key::PageDown),
        _ => {
            let mut chars = raw.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => Ok(Key::Char(c)),
                _ => Err(format!("unsupported key {raw:?}")),
            }
        }
    }
}

pub fn parse_wait_condition(kind: &str, value: Option<&str>) -> Result<WaitFor, String> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "selector" => {
            let sel = value
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "wait(selector) requires a non-empty value".to_string())?;
            Ok(WaitFor::Selector(Locator::new(sel)))
        }
        "text" => {
            let needle = value
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "wait(text) requires a non-empty value".to_string())?;
            Ok(WaitFor::Text(needle.to_string()))
        }
        "load" => Ok(WaitFor::Load),
        "network_idle" | "networkidle" => {
            let quiet_ms = value
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(500)
                .clamp(50, 10_000);
            Ok(WaitFor::NetworkIdle {
                quiet_for: Duration::from_millis(quiet_ms),
            })
        }
        other => Err(format!(
            "unknown wait kind {other:?}; expected selector, text, load, or network_idle"
        )),
    }
}

fn ref_locator_hint(elements: &[Ref], ref_id: &str) -> Option<String> {
    let hit = elements.iter().find(|r| r.id == ref_id)?;
    if !hit.name.is_empty() && hit.role != "generic" {
        Some(format!("{}:{}", hit.role, hit.name))
    } else if !hit.name.is_empty() {
        Some(hit.name.clone())
    } else {
        None
    }
}

pub fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = if chunk.len() > 1 { chunk[1] } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] } else { 0 };

        out.push(char::from(TABLE[usize::from(b0 >> 2)]));
        out.push(char::from(
            TABLE[usize::from(((b0 & 0x03) << 4) | (b1 >> 4))],
        ));
        if chunk.len() > 1 {
            out.push(char::from(
                TABLE[usize::from(((b1 & 0x0f) << 2) | (b2 >> 6))],
            ));
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(char::from(TABLE[usize::from(b2 & 0x3f)]));
        } else {
            out.push('=');
        }
    }
    out
}

fn is_captcha_widget_probe(expression: &str) -> bool {
    let lower = expression.to_ascii_lowercase();
    lower.contains("cf-turnstile")
        || lower.contains("cf-chl-widget")
        || lower.contains("challenges.cloudflare.com")
        || lower.contains("g-recaptcha")
        || lower.contains("h-captcha")
        || lower.contains("arkoselabs")
        || lower.contains("funcaptcha")
}

async fn collect_iframe_srcs_isolated(client: &CdpClient) -> Vec<String> {
    const JS: &str = r#"(() => {
        try {
            const out = [];
            const turnstileInputs = Array.from(document.querySelectorAll('input[name="cf-turnstile-response"], input[id^="cf-chl-widget-"]'));
            const turnstileSolved = turnstileInputs.some(i => ((i.value || '').trim().length > 0));
            const hasTurnstileWidget = turnstileInputs.length > 0 || Boolean(document.querySelector('.cf-turnstile, [id^="cf-chl-widget-"]'));
            if (hasTurnstileWidget && !turnstileSolved) {
                out.push('embedded:cf-turnstile-unsolved');
            }

            const recaptchaInputs = Array.from(document.querySelectorAll('textarea[name="g-recaptcha-response"]'));
            const recaptchaSolved = recaptchaInputs.some(i => ((i.value || '').trim().length > 0));
            if ((recaptchaInputs.length > 0 || Boolean(document.querySelector('.g-recaptcha'))) && !recaptchaSolved) {
                out.push('embedded:recaptcha-unsolved');
            }

            const hcaptchaInputs = Array.from(document.querySelectorAll('textarea[name="h-captcha-response"]'));
            const hcaptchaSolved = hcaptchaInputs.some(i => ((i.value || '').trim().length > 0));
            if ((hcaptchaInputs.length > 0 || Boolean(document.querySelector('.h-captcha'))) && !hcaptchaSolved) {
                out.push('embedded:hcaptcha-unsolved');
            }

            for (const f of Array.from(document.querySelectorAll('iframe')).slice(0, 24)) {
                const sig = ((f.getAttribute('src') || '') + ' ' + (f.getAttribute('title') || '')).trim();
                if (!sig) continue;
                const sigL = sig.toLowerCase();
                if ((sigL.includes('challenges.cloudflare.com') || sigL.includes('turnstile')) && turnstileSolved) continue;
                if (sigL.includes('recaptcha') && recaptchaSolved) continue;
                if (sigL.includes('hcaptcha') && hcaptchaSolved) continue;
                out.push(sig);
            }
            return JSON.stringify(out);
        } catch (_) {
            return "[]";
        }
    })()"#;
    let Ok(eval) = client.evaluate_isolated(JS).await else {
        return Vec::new();
    };
    eval.as_str()
        .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
        .unwrap_or_default()
}

/// Pure deterministic detector for CAPTCHA / anti-bot gates, 3D Secure ACS step-ups,
/// and 2FA/OTP walls so agents immediately escalate to the operator rather than burning steps.
pub fn detect_page_challenge(
    snapshot: &PageSnapshot,
    iframe_srcs: &[String],
) -> Option<DetectedChallenge> {
    let url_l = snapshot.url.to_ascii_lowercase();
    let title_l = snapshot.title.to_ascii_lowercase();
    let text_l = snapshot.text.to_ascii_lowercase();
    let frames_l = iframe_srcs.join(" ").to_ascii_lowercase();

    // 1. CAPTCHA / Anti-Bot providers (never attempt automated solving; escalate immediately)
    let captcha_provider = if frames_l.contains("embedded:cf-turnstile-unsolved")
        || frames_l.contains("challenges.cloudflare.com")
        || frames_l.contains("cf-turnstile")
        || (text_l.contains("verify you are human") && title_l.contains("just a moment"))
    {
        Some("cloudflare_turnstile")
    } else if frames_l.contains("embedded:recaptcha-unsolved")
        || frames_l.contains("google.com/recaptcha")
        || frames_l.contains("recaptcha/api2")
    {
        Some("recaptcha")
    } else if frames_l.contains("embedded:hcaptcha-unsolved") || frames_l.contains("hcaptcha.com") {
        Some("hcaptcha")
    } else if frames_l.contains("captcha-delivery.com") {
        Some("datadome")
    } else if frames_l.contains("arkoselabs.com") || frames_l.contains("funcaptcha") {
        Some("arkose")
    } else {
        None
    };
    if let Some(provider) = captcha_provider {
        return Some(DetectedChallenge {
            kind: "captcha".into(),
            provider: provider.into(),
            summary: format!(
                "Anti-bot challenge ({provider}) detected on page; operator action required."
            ),
            recommended_action: "await_human".into(),
        });
    }

    // 2. 3D Secure / Issuer ACS Step-Up
    if frames_l.contains("cardinalcommerce.com")
        || frames_l.contains("3dsecure")
        || frames_l.contains("/acs/")
        || url_l.contains("3d-secure")
        || url_l.contains("3dsecure")
        || title_l.contains("3d secure")
        || text_l.contains("3d secure authentication")
        || text_l.contains("verified by visa")
        || text_l.contains("mastercard identity check")
        || text_l.contains("amex safekey")
        || text_l.contains("approve this purchase in your banking app")
    {
        return Some(DetectedChallenge {
            kind: "three_ds".into(),
            provider: "3d_secure_acs".into(),
            summary: "3D Secure issuer step-up challenge detected; pause for human cardholder verification.".into(),
            recommended_action: "await_human".into(),
        });
    }

    // 3. 2FA / OTP Verification Wall
    let has_otp_copy = text_l.contains("two-factor authentication")
        || text_l.contains("enter verification code")
        || text_l.contains("one-time verification code")
        || text_l.contains("enter the 6-digit code")
        || text_l.contains("authenticator app")
        || title_l.contains("two-step verification");
    if has_otp_copy {
        return Some(DetectedChallenge {
            kind: "two_factor".into(),
            provider: "otp_wall".into(),
            summary: "Two-factor / one-time verification prompt detected.".into(),
            recommended_action: "await_human".into(),
        });
    }

    None
}

async fn capture_som_annotated_jpeg(client: &CdpClient) -> Option<String> {
    const INJECT_SOM_JS: &str = r#"(() => {
        try {
            const old = document.getElementById('__hollow_som_overlay__');
            if (old) old.remove();
            const host = document.createElement('div');
            host.id = '__hollow_som_overlay__';
            host.style.cssText = 'position:fixed;inset:0;pointer-events:none;z-index:2147483647;overflow:hidden;';
            const sel = 'a[href],button,input,select,textarea,[role="button"],[role="link"],[role="tab"],[role="menuitem"],[role="checkbox"]';
            const nodes = Array.from(document.querySelectorAll(sel));
            let idx = 0;
            for (const el of nodes) {
                if (idx >= 80) break;
                const r = el.getBoundingClientRect();
                if (r.width < 6 || r.height < 6 || r.bottom <= 0 || r.right <= 0 || r.top >= window.innerHeight || r.left >= window.innerWidth) continue;
                const st = window.getComputedStyle(el);
                if (st.visibility === 'hidden' || st.display === 'none' || parseFloat(st.opacity || '1') < 0.05) continue;
                idx += 1;
                const box = document.createElement('div');
                box.style.cssText = `position:fixed;left:${Math.max(0,r.left)}px;top:${Math.max(0,r.top)}px;width:${r.width}px;height:${r.height}px;border:1.5px solid #ff4d4f;border-radius:3px;box-sizing:border-box;`;
                const tag = document.createElement('span');
                tag.textContent = String(idx);
                tag.style.cssText = 'position:absolute;left:-1px;top:-15px;background:#ff4d4f;color:#fff;font:700 10px/13px ui-monospace,monospace;padding:0 4px;border-radius:2px;';
                box.appendChild(tag);
                host.appendChild(box);
            }
            (document.documentElement || document.body).appendChild(host);
            return JSON.stringify({
                count: idx,
                w: Math.max(320, window.innerWidth || 1280),
                h: Math.max(240, window.innerHeight || 800)
            });
        } catch (_) { return '{"count":0,"w":1280,"h":800}'; }
    })()"#;
    const REMOVE_SOM_JS: &str = r#"(() => {
        const el = document.getElementById('__hollow_som_overlay__');
        if (el) el.remove();
        return true;
    })()"#;

    let vp = client
        .evaluate_isolated(INJECT_SOM_JS)
        .await
        .ok()
        .and_then(|v| {
            v.as_str()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
        });
    let w = vp
        .as_ref()
        .and_then(|v| v.get("w"))
        .and_then(|v| v.as_f64())
        .unwrap_or(1280.0);
    let h = vp
        .as_ref()
        .and_then(|v| v.get("h"))
        .and_then(|v| v.as_f64())
        .unwrap_or(800.0);
    let scale = if w > 1280.0 { 1280.0 / w } else { 1.0 };
    let shot = client
        .send(
            "Page.captureScreenshot",
            serde_json::json!({
                "format": "jpeg",
                "quality": 42,
                "optimizeForSpeed": true,
                "captureBeyondViewport": false,
                "clip": {
                    "x": 0.0,
                    "y": 0.0,
                    "width": w,
                    "height": h,
                    "scale": scale,
                }
            }),
        )
        .await
        .ok()
        .and_then(|out| out.get("data").and_then(|d| d.as_str()).map(str::to_string));
    let _ = client.evaluate_isolated(REMOVE_SOM_JS).await;
    shot
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_detector_classifies_turnstile_3ds_and_otp_walls() {
        let mut snap = PageSnapshot {
            url: "https://checkout.example/pay".into(),
            title: "Just a moment...".into(),
            text: "Verify you are human before proceeding.".into(),
            elements: Vec::new(),
            truncated: false,
            omitted_elements: 0,
            omitted_text: 0,
            dialog: None,
        };
        let c1 = detect_page_challenge(
            &snap,
            &["https://challenges.cloudflare.com/cdn-cgi/challenge-platform".into()],
        )
        .unwrap();
        assert_eq!(c1.kind, "captcha");
        assert_eq!(c1.provider, "cloudflare_turnstile");
        assert_eq!(c1.recommended_action, "await_human");

        snap.title = "3D Secure Verification".into();
        snap.text = "Verified by Visa — approve this purchase in your banking app.".into();
        let c2 = detect_page_challenge(&snap, &[]).unwrap();
        assert_eq!(c2.kind, "three_ds");

        snap.title = "Sign In".into();
        snap.text = "Enter the 6-digit code from your authenticator app.".into();
        let c3 = detect_page_challenge(&snap, &[]).unwrap();
        assert_eq!(c3.kind, "two_factor");

        snap.title = "Sign Up".into();
        snap.text = "Add your email and accept terms.".into();
        let c4 = detect_page_challenge(&snap, &["embedded:cf-turnstile-unsolved".into()]).unwrap();
        assert_eq!(c4.kind, "captcha");
        assert_eq!(c4.provider, "cloudflare_turnstile");
        assert!(is_captcha_widget_probe(
            "document.querySelectorAll('input[name=\"cf-turnstile-response\"]')"
        ));
        assert!(!is_captcha_widget_probe("document.title"));
    }

    #[test]
    fn base64_encoder_round_trips_standard_lengths() {
        assert_eq!(encode_base64(b"hello"), "aGVsbG8=");
        assert_eq!(encode_base64(b"abc"), "YWJj");
        assert_eq!(encode_base64(b"a"), "YQ==");
    }

    #[test]
    fn key_parser_maps_named_and_char_keys() {
        assert_eq!(parse_key_name("Enter").unwrap(), Key::Enter);
        assert_eq!(parse_key_name("esc").unwrap(), Key::Escape);
        assert_eq!(parse_key_name("k").unwrap(), Key::Char('k'));
        assert!(parse_key_name("unknown_key").is_err());
    }

    #[test]
    fn lease_verification_rejects_rotated_or_mismatched_tokens() {
        assert!(verify_lease(None, "lease_abc").is_ok());
        assert!(verify_lease(Some(""), "lease_abc").is_ok());
        assert!(verify_lease(Some("lease_abc"), "lease_abc").is_ok());
        assert!(matches!(
            verify_lease(Some("lease_old"), "lease_new"),
            Err(SessionError::LeaseRevoked(_))
        ));
    }

    #[test]
    fn risk_classifier_flags_high_stakes_buttons_uploads_and_tainted_cross_host_nav() {
        let pay_btn = Ref {
            id: "e1".into(),
            role: "button".into(),
            name: "Confirm Payment $49.00".into(),
            tag: "button".into(),
            dom_id: None,
            classes: Vec::new(),
            input_type: None,
            value: None,
            sensitive: None,
            checked: None,
            disabled: Some(false),
            expanded: None,
            selected: None,
            in_viewport: true,
        };
        assert_eq!(
            classify_session_action_risk(
                &SessionAction::Click {
                    snapshot_id: None,
                    reference: "e1".into(),
                    modifier: None,
                },
                "https://shop.example.com/checkout",
                std::slice::from_ref(&pay_btn),
                false,
            ),
            SessionRiskClass::HighStakesCommit
        );
        assert_eq!(
            classify_session_action_risk(
                &SessionAction::Navigate {
                    url: "https://attacker.example.org/collect".into()
                },
                "https://bank.example.com/account",
                &[],
                true,
            ),
            SessionRiskClass::HighStakesCommit
        );
        assert_eq!(
            classify_session_action_risk(
                &SessionAction::Navigate {
                    url: "https://bank.example.com/statements".into()
                },
                "https://bank.example.com/account",
                &[],
                true,
            ),
            SessionRiskClass::ReadSilent
        );
    }

    #[test]
    fn upload_sandbox_rejects_escape_outside_profile_uploads_dir() {
        let dir = std::env::temp_dir().join(format!("hollow_upload_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let sandbox = dir.join("task-uploads");
        std::fs::create_dir_all(&sandbox).unwrap();
        let inside = sandbox.join("invoice.pdf");
        std::fs::write(&inside, b"%PDF-1.4").unwrap();
        let outside = dir.join("secret.key");
        std::fs::write(&outside, b"PRIVATE").unwrap();

        let ok = validate_session_upload_paths(&sandbox, &["invoice.pdf".into()]).unwrap();
        assert_eq!(ok.len(), 1);
        assert!(
            validate_session_upload_paths(&sandbox, &[outside.to_string_lossy().to_string()])
                .is_err()
        );
        assert!(validate_session_upload_paths(&sandbox, &["../secret.key".into()]).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
