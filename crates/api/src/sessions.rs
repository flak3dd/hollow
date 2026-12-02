//! Tier 1 — Imperative Session API (`Pillar 1` & `Pillar 2`).
//!
//! Exposes stateful, lease-governed automation sessions over HTTP and MCP so
//! external orchestrators, scripts, and MCP clients can step a profile's browser
//! directly through `hollow-cdp`'s verified [`Ref`] handles, 14 typed actions,
//! multi-tab target switching, scoped network capture, and interactive playbook
//! recording — without raw CDP port scraping or nested LLM overhead.

use std::collections::HashMap;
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
    inner: Mutex<SessionState>,
}

struct SessionState {
    client: CdpClient,
    active_target_id: String,
    last_url: String,
    epoch: u64,
    snapshot_id: Option<String>,
    last_elements: Vec<Ref>,
    refs: RefTable,
    _dialogs: DialogWatcher,
    network_tap: Option<NetworkTap>,
    taint: SecretTaint,
    /// Codes a wallet fill in this session typed; scrubbed from outputs.
    fill_redactor: crate::wallet::Redactor,
    recording: bool,
    recorded_steps: Vec<PlaybookStep>,
    recorded_params: Vec<PlaybookParameter>,
    last_touched: Instant,
}

pub struct SessionHub {
    launcher: Arc<Launcher>,
    service: Arc<Service>,
    sessions: Mutex<HashMap<String, Arc<LiveSession>>>,
}

impl SessionHub {
    pub fn new(launcher: Arc<Launcher>, service: Arc<Service>) -> Self {
        Self {
            launcher,
            service,
            sessions: Mutex::new(HashMap::new()),
        }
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
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                crate::cookies::apply_staged(&self.service, &self.launcher, &profile_id).await;
                launched.debug_port
            }
        };

        let target = attach_first_page(port, Duration::from_secs(20))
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
        let dialogs =
            DialogWatcher::spawn(&client, DialogPolicy::Accept, Some(String::new())).await;
        let url = client
            .current_url()
            .await
            .unwrap_or_else(|_| target.info.url.clone());

        let id = format!("ses_{}", Uuid::new_v4().simple());
        let session = Arc::new(LiveSession {
            id: id.clone(),
            profile_id,
            debug_port: port,
            budget: ActionBudget::new(budget_total),
            lease_ttl: Duration::from_secs(ttl_secs),
            on_expire: spec.on_expire,
            input_realism: spec.input_realism,
            navigation_policy: spec.navigation_policy,
            inner: Mutex::new(SessionState {
                client,
                active_target_id: target.info.id,
                last_url: url,
                epoch: 0,
                snapshot_id: None,
                last_elements: Vec::new(),
                refs: RefTable::default(),
                _dialogs: dialogs,
                network_tap: None,
                taint: SecretTaint::default(),
                fill_redactor: crate::wallet::Redactor::default(),
                recording: false,
                recorded_steps: Vec::new(),
                recorded_params: Vec::new(),
                last_touched: Instant::now(),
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
        }
        let should_stop =
            stop_browser.unwrap_or(session.on_expire == SessionExpirePolicy::StopBrowser);
        if should_stop {
            let _ = self.launcher.stop(&session.profile_id).await;
        }
        Ok(())
    }

    pub async fn observe(
        &self,
        id: &str,
        req: SessionObserveRequest,
    ) -> Result<SessionObservation, SessionError> {
        self.reap_expired().await;
        let session = self.lookup(id).await?;
        let mut inner = session.inner.lock().await;
        inner.last_touched = Instant::now();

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
        // Card numbers (and codes a fill used) never leave through a session.
        self.redactor(&inner).await.scrub_snapshot(&mut snapshot);

        let delta = if let Some(ref prev_id) = req.diff_from {
            if inner.snapshot_id.as_deref() == Some(prev_id.as_str()) {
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
                            !prev_set.contains(&(
                                e.role.as_str(),
                                e.name.as_str(),
                                e.value.as_deref(),
                            ))
                        })
                        .cloned()
                        .collect(),
                )
            } else {
                None
            }
        } else {
            None
        };

        inner.epoch += 1;
        let snap_id = format!("snap_{}", inner.epoch);
        inner.snapshot_id = Some(snap_id.clone());
        inner.last_url = snapshot.url.clone();
        inner.last_elements = snapshot.elements.clone();
        inner.refs = table;

        let mut tabs = inner.client.tabs().await.unwrap_or_default();
        for t in &mut tabs {
            t.focused = t.id == inner.active_target_id;
        }

        Ok(SessionObservation {
            session_id: session.id.clone(),
            snapshot_id: snap_id,
            active_target_id: inner.active_target_id.clone(),
            tabs,
            snapshot,
            added_or_changed_elements: delta,
            actions_remaining: session.budget.remaining(),
        })
    }

    pub async fn act(
        &self,
        id: &str,
        action: SessionAction,
    ) -> Result<SessionActResult, SessionError> {
        self.reap_expired().await;
        let session = self.lookup(id).await?;
        session
            .budget
            .spend()
            .map_err(|e| SessionError::BudgetExhausted(e.total))?;

        let mut inner = session.inner.lock().await;
        inner.last_touched = Instant::now();
        let realism = session.input_realism.to_cdp(session.profile_id);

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
                        .scroll(ScrollTarget::Window, None, *dx, *dy)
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
                if files.is_empty() {
                    return Err(SessionError::BadRequest(
                        "upload_file requires at least one file path".into(),
                    ));
                }
                inner
                    .client
                    .upload_file_ref(&inner.refs, reference, files)
                    .await
                    .map_err(|e| SessionError::Browser(e.to_string()))?;
                (
                    "upload_file",
                    format!("attached {} file(s) to {reference}", files.len()),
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
                if crate::wallet::card_fields_hold_values(&inner.client).await {
                    return Err(SessionError::PolicyViolation(
                        "screenshots are blocked while card fields on this page hold values".into(),
                    ));
                }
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

        let redactor = self.redactor(&inner).await;
        let outcome = redactor.scrub(&outcome);
        let mut data = data;
        if kind != "screenshot" {
            if let Some(d) = data.as_mut() {
                redactor.scrub_json(d);
            }
        }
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
        Ok(entries)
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

    async fn redactor(&self, state: &SessionState) -> crate::wallet::Redactor {
        let mut r = self.service.wallet_redactor().await;
        r.merge(&state.fill_redactor);
        r
    }

    /// Fills a saved card or personal-details preset into the session's
    /// page, app-side, after a person approves in Hollow (when the item needs
    /// approval). Waits up to `wait_secs` for the answer; the session is not
    /// locked while it waits. Never submits.
    pub async fn wallet_fill(
        &self,
        id: &str,
        req: crate::wallet::WalletFillRequest,
        requested_by: &str,
    ) -> Result<crate::wallet::WalletFillOutcome, SessionError> {
        self.reap_expired().await;
        let session = self.lookup(id).await?;
        session
            .budget
            .spend()
            .map_err(|e| SessionError::BudgetExhausted(e.total))?;
        let prepared = {
            let mut inner = session.inner.lock().await;
            inner.last_touched = Instant::now();
            crate::wallet::prepare_fill(
                &inner.client,
                &self.service,
                req.kind,
                &req.item_id,
                Some(session.profile_id),
            )
            .await
            .map_err(SessionError::PolicyViolation)?
        };
        let wait = Duration::from_secs(req.wait_secs.unwrap_or(120).clamp(5, 600));
        let mut approval_id = None;
        if prepared.needs_approval {
            let approval = self
                .service
                .request_fill_approval(
                    &prepared,
                    Some(session.profile_id),
                    requested_by,
                    None,
                    wait.as_secs(),
                )
                .await
                .map_err(|e| SessionError::Browser(e.to_string()))?;
            let status =
                crate::wallet::wait_for_approval(&self.service, &approval.id, wait, &|| false)
                    .await;
            match status {
                hollow_store::ApprovalStatus::Approved => approval_id = Some(approval.id),
                hollow_store::ApprovalStatus::Denied => {
                    return Ok(crate::wallet::WalletFillOutcome {
                        status: "declined".into(),
                        message: format!(
                            "the person declined filling {} on {}; nothing was filled",
                            prepared.summary, prepared.domain
                        ),
                        filled: vec![],
                        not_filled: vec![],
                    })
                }
                _ => {
                    return Ok(crate::wallet::WalletFillOutcome {
                        status: "timed_out".into(),
                        message: format!(
                            "nobody approved filling {} within {}s; nothing was filled",
                            prepared.summary,
                            wait.as_secs()
                        ),
                        filled: vec![],
                        not_filled: vec![],
                    })
                }
            }
        }
        let mut inner = session.inner.lock().await;
        inner.last_touched = Instant::now();
        let (mut outcome, used) = crate::wallet::execute_fill(
            &inner.client,
            &self.service,
            &prepared,
            approval_id.as_deref(),
        )
        .await
        .map_err(SessionError::PolicyViolation)?;
        inner.fill_redactor.merge(&used);
        let r = self.redactor(&inner).await;
        outcome.message = r.scrub(&outcome.message);
        Ok(outcome)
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
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
