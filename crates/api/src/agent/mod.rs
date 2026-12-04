//! Agentic browser automation: a task in words, a browser driven to finish it.
//!
//! Organized into focused submodules (`decision`, `risk`, `prompt`, `config`,
//! `decider`, `driver`, `registry`, and `copilot`) behind a single-loop
//! `observe -> decide -> act` runner (`AgentRunner`).

pub mod config;
pub mod copilot;
pub mod decider;
pub mod decision;
pub mod driver;
pub mod prompt;
pub mod registry;
pub mod risk;

pub use config::{
    AgentConfig, AgentConfigHealth, AgentConfigInput, AgentConfigView, LocalEndpoint,
    LocalEndpointInput, LocalEndpointView, DEFAULT_BASE_URL, DEFAULT_CONTEXT_WINDOW_TOKENS,
    DEFAULT_ENDPOINT_ID, DEFAULT_ENDPOINT_NAME, DEFAULT_LLM_TIMEOUT_SECS, DEFAULT_MODEL,
    MAX_LOCAL_ENDPOINTS,
};
pub use copilot::{extract_tab_mentions, extract_vault_mentions};
pub use decider::{Decider, LlmDecider, StepTokenUsage};
pub use decision::{
    parse_decision, repair_json_candidate, Decision, SiteCredential, StagedFieldInput,
    TaskWorkspaceView, WorkspaceEntityInput, WorkspaceEntityView, WorkspaceMilestoneInput,
};
pub use driver::{CdpTaskDriver, PageDriver, ATTACH_DEADLINE};
pub use prompt::{
    adaptive_history_step_limit, build_dynamic_system_prompt, build_user_message,
    build_user_message_adaptive, describe_adaptive_history,
};
pub use registry::{
    overlay_refusal_message, AgentError, NudgeTaskRequest, ResumeTaskRequest, RunnerUsageTotals,
    StepRecord, TaskEvent, TaskId, TaskSpec, TaskState, TaskUsageView, TaskView, VisionClipSpec,
    YieldTaskRequest,
};
pub use risk::{classify_sink_risk, validate_sandboxed_upload_paths, SinkRiskTier};

#[allow(unused_imports)]
pub(crate) use config::{CONFIG_FILE, SEALED_KEY_PREFIX};
#[allow(unused_imports)]
pub(crate) use copilot::{build_copilot_context_extras, encode_base64};
#[allow(unused_imports)]
pub(crate) use decider::{
    build_llm_http_client, format_reqwest_error, is_local_or_tailscale_endpoint, reply_text,
};
#[allow(unused_imports)]
pub(crate) use decision::{preview_body_snippet, MAX_THOUGHT_BYTES};
#[allow(unused_imports)]
pub(crate) use driver::{
    attach_active_with_backoff, attach_with_backoff, resolve_credential_handles,
    CREDENTIAL_HANDLE_PREFIX,
};
#[allow(unused_imports)]
pub(crate) use prompt::{
    credential_matches_page, describe_history, describe_page, element_line,
    ELEMENT_LINES_FOR_PROMPT, EXTRACT_CHARS_FOR_PROMPT, HISTORY_FOR_PROMPT, SYSTEM_PROMPT,
    TEXT_FOR_PROMPT,
};
#[allow(unused_imports)]
pub(crate) use registry::{overlay_refusal, TaskInner, TaskShared};
#[allow(unused_imports)]
pub(crate) use risk::extract_host_lower;

use crate::launch::Launcher;
use crate::service::Service;
#[allow(unused_imports)]
use hollow_cdp::{CdpClient, ObserveOptions, PageSnapshot, RefTable};
use hollow_core::ProfileId;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use time::OffsetDateTime;
use tokio::sync::Mutex;
use uuid::Uuid;

/// Maximum length of a task description, in bytes.
pub const MAX_TASK_BYTES: usize = 4096;

/// Default and hard cap on steps.
pub const DEFAULT_MAX_STEPS: u32 = 24;
pub const MAX_STEPS_CAP: u32 = 200;

/// Maximum live tasks the runner will admit at once.
pub const MAX_CONCURRENT_TASKS: usize = 8;
const DEFAULT_MAX_CONCURRENT_TASKS: usize = 4;

/// Finished tasks kept for reading back. Pruned oldest-first.
const MAX_FINISHED_TASKS: usize = 100;

struct ActiveTaskSlot(Arc<AtomicUsize>);

impl Drop for ActiveTaskSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Clone, Default)]
struct RunnerUsageAtomics {
    prompt_tokens: Arc<AtomicU64>,
    completion_tokens: Arc<AtomicU64>,
    cost_micros_usd: Arc<AtomicU64>,
    completed_tasks: Arc<AtomicU64>,
    failed_tasks: Arc<AtomicU64>,
}

impl RunnerUsageAtomics {
    fn record_step(&self, usage: StepTokenUsage, cost_usd: f64) {
        self.prompt_tokens
            .fetch_add(u64::from(usage.prompt_tokens), Ordering::Relaxed);
        self.completion_tokens
            .fetch_add(u64::from(usage.completion_tokens), Ordering::Relaxed);
        let micros = (cost_usd.max(0.0) * 1_000_000.0).round() as u64;
        if micros > 0 {
            self.cost_micros_usd.fetch_add(micros, Ordering::Relaxed);
        }
    }

    fn snapshot(&self) -> RunnerUsageTotals {
        let p = self.prompt_tokens.load(Ordering::Relaxed);
        let c = self.completion_tokens.load(Ordering::Relaxed);
        let micros = self.cost_micros_usd.load(Ordering::Relaxed);
        RunnerUsageTotals {
            total_prompt_tokens: p,
            total_completion_tokens: c,
            total_tokens: p.saturating_add(c),
            estimated_cost_usd: micros as f64 / 1_000_000.0,
            completed_tasks: self.completed_tasks.load(Ordering::Relaxed),
            failed_tasks: self.failed_tasks.load(Ordering::Relaxed),
        }
    }
}

/// Live frame & autonomous manoeuvre telemetry returned by `GET /profiles/{id}/agent-mirror`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct AgentMirrorFrameView {
    pub profile_id: ProfileId,
    pub browser_running: bool,
    pub url: String,
    pub title: String,
    pub viewport_width: f64,
    pub viewport_height: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_data_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_task_id: Option<TaskId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_state: Option<TaskState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_index: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_steps: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_action_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_thought: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_reticle: Option<crate::launch::AgentFocusReticle>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalled_memories: Vec<String>,
    pub memory_account_id: String,
    pub captured_at_ms: u64,
}

/// Owns live and durable tasks, plus the shared [`crate::sessions::SessionHub`]
/// and [`crate::batches::BatchCoordinator`] so HTTP and MCP share one authority.
pub struct AgentRunner {
    pub(crate) launcher: Arc<Launcher>,
    pub(crate) service: Arc<Service>,
    pub(crate) data_root: PathBuf,
    pub(crate) tasks: Arc<Mutex<HashMap<TaskId, Arc<TaskShared>>>>,
    sessions: Arc<crate::sessions::SessionHub>,
    batches: Arc<crate::batches::BatchCoordinator>,
    memory_coord: Arc<crate::agent_memory::AgentMemoryCoordinator>,
    cloud_sync: Arc<crate::cloud_sync::CloudSyncCoordinator>,
    autofill: Arc<crate::autofill::AutofillCoordinator>,
    global_events: tokio::sync::broadcast::Sender<TaskEvent>,
    active_tasks: Arc<AtomicUsize>,
    max_concurrent_tasks: AtomicUsize,
    usage_atomics: RunnerUsageAtomics,
}

/// How long a live task's row may go untouched before another process may
/// treat it as orphaned. The owning process heartbeats every
/// [`TASK_HEARTBEAT`], so this is several missed beats.
pub const TASK_LEASE: Duration = Duration::from_secs(45);
pub const TASK_HEARTBEAT: Duration = Duration::from_secs(10);

impl AgentRunner {
    pub fn new(
        launcher: Arc<Launcher>,
        service: Arc<Service>,
        data_root: impl Into<PathBuf>,
    ) -> Self {
        let root_buf: PathBuf = data_root.into();
        let sessions = Arc::new(crate::sessions::SessionHub::new(
            launcher.clone(),
            service.clone(),
        ));
        let batches = Arc::new(crate::batches::BatchCoordinator::new(
            service.clone(),
            launcher.clone(),
        ));
        let memory_coord =
            crate::agent_memory::AgentMemoryCoordinator::new(root_buf.clone(), service.clone());
        let cloud_sync = Arc::new(crate::cloud_sync::CloudSyncCoordinator::new(
            service.clone(),
            root_buf.clone(),
        ));
        let autofill = Arc::new(crate::autofill::AutofillCoordinator::new(
            service.clone(),
            launcher.clone(),
            root_buf.clone(),
            crate::autofill::RedactionShield::new(),
        ));
        let (global_events, _) = tokio::sync::broadcast::channel(256);
        let tasks: Arc<Mutex<HashMap<TaskId, Arc<TaskShared>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let svc_wake = service.clone();
            handle.spawn(async move {
                let _ = svc_wake.reconcile_tasks_cold_wake_after(TASK_LEASE).await;
                tokio::time::sleep(TASK_LEASE + TASK_HEARTBEAT).await;
                let _ = svc_wake.reconcile_tasks_cold_wake_after(TASK_LEASE).await;
            });
            let svc_beat = service.clone();
            let beat_tasks = Arc::downgrade(&tasks);
            handle.spawn(async move {
                let mut tick = tokio::time::interval(TASK_HEARTBEAT);
                loop {
                    tick.tick().await;
                    let Some(tasks) = beat_tasks.upgrade() else {
                        break;
                    };
                    let ids: Vec<String> =
                        tasks.lock().await.keys().map(|id| id.to_string()).collect();
                    drop(tasks);
                    if !ids.is_empty() {
                        let _ = svc_beat.heartbeat_tasks(&ids).await;
                    }
                }
            });
        }
        Self {
            launcher,
            service,
            data_root: root_buf,
            tasks,
            sessions,
            batches,
            memory_coord,
            cloud_sync,
            autofill,
            global_events,
            active_tasks: Arc::new(AtomicUsize::new(0)),
            max_concurrent_tasks: AtomicUsize::new(DEFAULT_MAX_CONCURRENT_TASKS),
            usage_atomics: RunnerUsageAtomics::default(),
        }
    }

    pub fn memory(&self) -> &Arc<crate::agent_memory::AgentMemoryCoordinator> {
        &self.memory_coord
    }

    pub fn cloud_sync(&self) -> &Arc<crate::cloud_sync::CloudSyncCoordinator> {
        &self.cloud_sync
    }

    pub fn autofill(&self) -> &Arc<crate::autofill::AutofillCoordinator> {
        &self.autofill
    }

    /// Captures a real-time viewport frame and manoeuvre focus reticle for the
    /// Mirrored Focus Browser Container (`GET /profiles/{id}/agent-mirror`).
    pub async fn capture_profile_mirror(
        &self,
        profile_id: &ProfileId,
    ) -> Result<AgentMirrorFrameView, AgentError> {
        self.service
            .get_profile(profile_id)
            .await
            .map_err(|_| AgentError::NoSuchProfile)?;

        let captured_at_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let memory_account_id = self.memory_coord.active_account_id();

        // Inspect live or most recent task for this profile
        let mut active_task: Option<TaskView> = None;
        let mut active_max_steps: u32 = DEFAULT_MAX_STEPS;
        {
            let tasks = self.tasks.lock().await;
            for t in tasks.values() {
                if t.profile_id == *profile_id {
                    let task_max_steps = t.inner.lock().await.max_steps;
                    let v = t.view().await;
                    if v.state.is_live() {
                        active_max_steps = task_max_steps;
                        active_task = Some(v);
                        break;
                    }
                    if active_task
                        .as_ref()
                        .is_none_or(|prev| v.updated_at > prev.updated_at)
                    {
                        active_max_steps = task_max_steps;
                        active_task = Some(v);
                    }
                }
            }
        }

        let focus_reticle = self.launcher.get_focus_reticle(profile_id).await;
        let last_step = active_task.as_ref().and_then(|t| t.steps.last());
        let active_action_label = focus_reticle
            .as_ref()
            .map(|r| r.label.clone())
            .or_else(|| last_step.map(|s| s.action.brief_label()));
        let active_thought = last_step
            .and_then(|s| s.action.thought_text())
            .map(str::to_string);
        let fallback_frame = last_step.and_then(|s| s.screenshot_data_url.clone());

        let Some(port) = self.launcher.debug_port(profile_id).await else {
            return Ok(AgentMirrorFrameView {
                profile_id: *profile_id,
                browser_running: false,
                url: String::new(),
                title: String::new(),
                viewport_width: 1280.0,
                viewport_height: 800.0,
                frame_data_url: fallback_frame,
                active_task_id: active_task.as_ref().map(|t| t.id),
                task_state: active_task.as_ref().map(|t| t.state),
                step_index: last_step.map(|s| s.index),
                max_steps: Some(active_max_steps),
                active_action_label,
                active_thought,
                focus_reticle,
                recalled_memories: active_task
                    .as_ref()
                    .map(|t| t.recalled_memories.clone())
                    .unwrap_or_default(),
                memory_account_id,
                captured_at_ms,
            });
        };

        let mut url = String::new();
        let mut title = String::new();
        let mut viewport_width = 1280.0;
        let mut viewport_height = 800.0;
        let mut frame_data_url = fallback_frame;

        if let Ok(target) = hollow_cdp::attach_active_page(port, Duration::from_millis(900)).await {
            url = target.info.url.clone();
            title = target.info.title.clone();
            if let Ok(client) = hollow_cdp::CdpClient::connect(&target.ws_url).await {
                if let Ok(meta) = client
                    .evaluate(
                        "(() => ({ u: String(location.href || ''), t: String(document.title || ''), w: Number(window.innerWidth || 1280), h: Number(window.innerHeight || 800) }))()",
                    )
                    .await
                {
                    if let Some(val) = meta.value {
                        if let Some(u) = val["u"].as_str().filter(|s| !s.is_empty()) {
                            url = u.to_string();
                        }
                        if let Some(t) = val["t"].as_str().filter(|s| !s.is_empty()) {
                            title = t.to_string();
                        }
                        if let Some(w) = val["w"].as_f64().filter(|n| *n > 100.0) {
                            viewport_width = w;
                        }
                        if let Some(h) = val["h"].as_f64().filter(|n| *n > 100.0) {
                            viewport_height = h;
                        }
                    }
                }
                if let Ok(shot) = client
                    .screenshot(hollow_cdp::ScreenshotFormat::Jpeg, false)
                    .await
                {
                    if !shot.data.is_empty() {
                        frame_data_url = Some(format!(
                            "data:image/jpeg;base64,{}",
                            encode_base64(&shot.data)
                        ));
                    }
                }
                client.close().await;
            }
        }

        Ok(AgentMirrorFrameView {
            profile_id: *profile_id,
            browser_running: true,
            url,
            title,
            viewport_width,
            viewport_height,
            frame_data_url,
            active_task_id: active_task.as_ref().map(|t| t.id),
            task_state: active_task.as_ref().map(|t| t.state),
            step_index: last_step.map(|s| s.index),
            max_steps: Some(active_max_steps),
            active_action_label,
            active_thought,
            focus_reticle,
            recalled_memories: active_task
                .as_ref()
                .map(|t| t.recalled_memories.clone())
                .unwrap_or_default(),
            memory_account_id,
            captured_at_ms,
        })
    }

    /// Subscribes to the workspace-wide `TaskEvent` bus (`GET /agent/events`).
    pub fn subscribe_all(&self) -> tokio::sync::broadcast::Receiver<TaskEvent> {
        self.global_events.subscribe()
    }

    pub fn sessions(&self) -> &Arc<crate::sessions::SessionHub> {
        &self.sessions
    }

    pub fn batches(&self) -> &Arc<crate::batches::BatchCoordinator> {
        &self.batches
    }

    pub fn active_task_count(&self) -> usize {
        self.active_tasks.load(Ordering::SeqCst)
    }

    pub fn max_concurrent_tasks(&self) -> usize {
        self.max_concurrent_tasks.load(Ordering::SeqCst)
    }

    /// Cumulative token & cost counters across tasks executed in this runner process.
    pub fn usage_totals(&self) -> RunnerUsageTotals {
        self.usage_atomics.snapshot()
    }

    pub fn data_root(&self) -> &std::path::Path {
        &self.data_root
    }

    pub fn config(&self) -> AgentConfigView {
        AgentConfig::load_sealed(&self.data_root, self.service.secret_box()).view()
    }

    pub fn raw_config(&self) -> AgentConfig {
        AgentConfig::load_sealed(&self.data_root, self.service.secret_box())
    }

    /// Probes the active OpenAI-compatible endpoint with a short-lived minimal
    /// `/chat/completions` POST so operators can confirm reachability and JSON
    /// compliance before starting a task.
    pub async fn probe_config_health(&self) -> AgentConfigHealth {
        let cfg = AgentConfig::load_sealed(&self.data_root, self.service.secret_box());
        let base_url = cfg.base_url.trim().trim_end_matches('/').to_string();
        let model = cfg.model.trim().to_string();
        if base_url.is_empty() || model.is_empty() {
            return AgentConfigHealth {
                reachable: false,
                configured: false,
                base_url,
                model,
                status_code: None,
                latency_ms: 0,
                error: Some(
                    "No LLM model endpoint configured. Set base_url and model in Agents settings."
                        .into(),
                ),
            };
        }

        let url = format!("{base_url}/chat/completions");
        let client = match build_llm_http_client(&base_url, Duration::from_secs(30)) {
            Ok(c) => c,
            Err(e) => {
                return AgentConfigHealth {
                    reachable: false,
                    configured: true,
                    base_url,
                    model,
                    status_code: None,
                    latency_ms: 0,
                    error: Some(format!("could not build HTTP client: {e}")),
                };
            }
        };

        let payload = serde_json::json!({
            "model": model,
            "messages": [{ "role": "user", "content": "ping" }],
            "max_tokens": 1,
        });
        let mut req = client.post(&url).json(&payload);
        if let Some(key) = cfg
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
        {
            req = req.bearer_auth(key);
        }

        let started = Instant::now();
        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                return AgentConfigHealth {
                    reachable: false,
                    configured: true,
                    base_url,
                    model,
                    status_code: None,
                    latency_ms: started.elapsed().as_millis() as u64,
                    error: Some(format!(
                        "could not reach {url}: {}",
                        format_reqwest_error(&e)
                    )),
                };
            }
        };

        let latency_ms = started.elapsed().as_millis() as u64;
        let status = resp.status();
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("unknown")
            .to_string();
        let raw_body = resp.text().await.unwrap_or_default();

        match serde_json::from_str::<serde_json::Value>(&raw_body) {
            Ok(body) if status.is_success() => {
                let _ = body;
                AgentConfigHealth {
                    reachable: true,
                    configured: true,
                    base_url,
                    model,
                    status_code: Some(status.as_u16()),
                    latency_ms,
                    error: None,
                }
            }
            Ok(body) => {
                let detail = body
                    .get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(|m| m.as_str())
                    .or_else(|| body.get("detail").and_then(|d| d.as_str()))
                    .map(|s| preview_body_snippet(s, 220))
                    .unwrap_or_else(|| preview_body_snippet(&raw_body, 220));
                AgentConfigHealth {
                    reachable: false,
                    configured: true,
                    base_url,
                    model,
                    status_code: Some(status.as_u16()),
                    latency_ms,
                    error: Some(format!("provider answered {status}: {detail}")),
                }
            }
            Err(e) => {
                let preview = preview_body_snippet(&raw_body, 220);
                tracing::warn!(
                    status = %status,
                    content_type = %content_type,
                    body_len = raw_body.len(),
                    body_preview = %preview,
                    error = %e,
                    "agent config health probe received non-JSON reply"
                );
                AgentConfigHealth {
                    reachable: false,
                    configured: true,
                    base_url,
                    model,
                    status_code: Some(status.as_u16()),
                    latency_ms,
                    error: Some(format!(
                        "reply was not JSON (status {status}, content-type {content_type}, body: {preview:?}): {e}"
                    )),
                }
            }
        }
    }

    /// Replaces parts of the provider configuration and persists it.
    pub async fn set_config(&self, input: AgentConfigInput) -> Result<AgentConfigView, AgentError> {
        let mut cfg = AgentConfig::load_file_sealed(&self.data_root, self.service.secret_box());
        input.apply_to(&mut cfg).map_err(AgentError::BadRequest)?;
        cfg.save_sealed(&self.data_root, self.service.secret_box())
            .map_err(|e| AgentError::ConfigStore(e.to_string()))?;
        Ok(cfg.view())
    }

    /// Starts a task: validates, checks idempotency, registers in SQLite, and spawns.
    pub async fn start(
        &self,
        profile_id: ProfileId,
        spec: TaskSpec,
    ) -> Result<TaskView, AgentError> {
        self.start_for_batch(profile_id, spec, None).await
    }

    pub async fn start_for_batch(
        &self,
        profile_id: ProfileId,
        spec: TaskSpec,
        batch_id: Option<String>,
    ) -> Result<TaskView, AgentError> {
        spec.clone().normalized()?;
        self.service
            .get_profile(&profile_id)
            .await
            .map_err(|_| AgentError::NoSuchProfile)?;
        if !AgentConfig::load_sealed(&self.data_root, self.service.secret_box()).has_model() {
            return Err(AgentError::ModelNotConfigured);
        }
        let cap = self.max_concurrent_tasks.load(Ordering::SeqCst);
        if self.active_tasks.fetch_add(1, Ordering::SeqCst) >= cap {
            self.active_tasks.fetch_sub(1, Ordering::SeqCst);
            return Err(AgentError::Busy(cap));
        }
        let guard = ActiveTaskSlot(self.active_tasks.clone());
        self.start_for_batch_inner(profile_id, spec, batch_id, guard)
            .await
    }

    async fn start_for_batch_inner(
        &self,
        profile_id: ProfileId,
        spec: TaskSpec,
        batch_id: Option<String>,
        slot: ActiveTaskSlot,
    ) -> Result<TaskView, AgentError> {
        let vault_records = self
            .service
            .list_vault_secrets()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|v| v.profile_id.is_none() || v.profile_id == Some(profile_id))
            .map(|v| hollow_store::VaultSecretRecord {
                id: v.id,
                alias: v.alias,
                primary_origin: v.primary_origin,
                allowed_origins: v.allowed_origins,
                profile_id: v.profile_id,
                allow_non_password_input: v.allow_non_password_input,
                has_username: v.has_username,
                has_password: v.has_password,
                has_totp: v.has_totp,
                has_token: v.has_token,
                created_at: v.created_at,
                updated_at: v.updated_at,
            })
            .collect();
        let playbooks = self.service.list_playbooks().await.unwrap_or_default();
        if let Ok(rows) = self.service.list_task_journals(8).await {
            let mut recent = Vec::new();
            for r in rows {
                let t = r.task.trim().to_string();
                if !t.is_empty() && !recent.contains(&t) {
                    recent.push(t);
                }
            }
            self.launcher.set_recent_prompts(recent).await;
        }
        let context_extras = build_copilot_context_extras(&self.launcher, profile_id, &spec).await;
        let profile_context = load_profile_context(&self.service, profile_id).await;
        let decider = LlmDecider::new(
            spec.task.clone(),
            AgentConfig::load_sealed(&self.data_root, self.service.secret_box()),
            spec.credentials.clone(),
        )
        .with_vault_and_claims(vault_records, spec.claim_schema.clone())
        .with_playbooks(playbooks)
        .with_proofs(spec.proofs.clone())
        .with_context_extras(context_extras)
        .with_profile_context(profile_context)
        .with_output_format(spec.output_format);
        self.register_and_spawn_with_batch(profile_id, spec, batch_id, decider, Some(slot))
            .await
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn start_with_decider(
        &self,
        profile_id: ProfileId,
        spec: TaskSpec,
        decider: impl Decider + 'static,
    ) -> Result<TaskView, AgentError> {
        self.register_and_spawn_with_batch(profile_id, spec, None, decider, None)
            .await
    }

    async fn register_and_spawn_with_batch<D>(
        &self,
        profile_id: ProfileId,
        mut spec: TaskSpec,
        batch_id: Option<String>,
        decider: D,
        slot: Option<ActiveTaskSlot>,
    ) -> Result<TaskView, AgentError>
    where
        D: Decider + Send + 'static,
    {
        let profile = self
            .service
            .get_profile(&profile_id)
            .await
            .map_err(|_| AgentError::NoSuchProfile)?;
        if matches!(spec.max_steps, None | Some(0)) {
            if let Some(profile_default) = profile.settings.default_max_steps {
                spec.max_steps = Some(profile_default.clamp(1, MAX_STEPS_CAP));
            }
        }
        let spec = spec.normalized()?;

        if let Some(ref idem) = spec.idempotency_key {
            if let Ok(Some(existing)) = self.service.get_task_by_idempotency(idem).await {
                if let Ok(uid) = Uuid::parse_str(&existing.id) {
                    let tid = TaskId::from(uid);
                    if let Ok(v) = self.get(&tid).await {
                        return Ok(v);
                    }
                }
            }
        }

        let mut tasks = self.tasks.lock().await;
        for t in tasks.values() {
            if t.profile_id == profile_id && t.inner.lock().await.state.is_live() {
                return Err(AgentError::TaskAlreadyRunning(t.id.to_string()));
            }
        }

        let shared = Arc::new(
            TaskShared::with_metadata(
                profile_id,
                batch_id,
                &spec,
                Some(self.service.clone()),
                Some(self.memory_coord.clone()),
                Some(self.global_events.clone()),
            )
            .with_autofill(self.autofill.clone()),
        );
        {
            let inner = shared.inner.lock().await;
            let row = shared.to_stored_row(&inner);
            let _ = self.service.upsert_task_journal(&row).await;
        }
        let view = shared.view().await;
        tasks.insert(shared.id, shared.clone());
        Self::prune(&mut tasks);

        let ctx = RunCtx {
            launcher: self.launcher.clone(),
            service: self.service.clone(),
            cloud_sync: self.cloud_sync.clone(),
            usage_atomics: self.usage_atomics.clone(),
            data_root: self.data_root.clone(),
            default_headless: self.raw_config().default_headless,
        };
        tokio::spawn(async move {
            let _slot = slot;
            run_task(ctx, shared, spec, decider).await;
        });
        Ok(view)
    }

    fn prune(tasks: &mut HashMap<TaskId, Arc<TaskShared>>) {
        if tasks.len() <= MAX_FINISHED_TASKS {
            return;
        }
        let mut finished: Vec<(TaskId, OffsetDateTime)> = tasks
            .iter()
            .filter_map(|(id, t)| {
                t.inner
                    .try_lock()
                    .ok()
                    .filter(|i| !i.state.is_live())
                    .map(|i| (*id, i.updated_at))
            })
            .collect();
        finished.sort_by_key(|(_, at)| *at);
        let excess = tasks.len().saturating_sub(MAX_FINISHED_TASKS);
        for (id, _) in finished.into_iter().take(excess) {
            tasks.remove(&id);
        }
    }

    /// Every vault secret value, scrubbed from the view whatever token asked.
    async fn history_scrubber(&self) -> crate::redact::SecretScrubber {
        let scrubber = crate::redact::SecretScrubber::new();
        scrubber.add(self.service.vault_secret_values().await.unwrap_or_default());
        scrubber
    }

    /// Scrubs vault secret values from a string (used for text artifacts on the way out).
    pub async fn scrub_text(&self, text: &str) -> String {
        self.history_scrubber().await.scrub(text)
    }

    /// Directory containing captured live/step screenshots and prompts for `id`.
    pub fn artifact_dir(&self, id: &TaskId) -> PathBuf {
        artifact_dir(&self.data_root, id)
    }

    /// One task's current view (live memory first, then SQLite durable journal).
    pub async fn get(&self, id: &TaskId) -> Result<TaskView, AgentError> {
        let view = self.get_unscrubbed(id).await?;
        let scrubber = self.history_scrubber().await;
        Ok(scrubber.scrub_serde(&view))
    }

    async fn get_unscrubbed(&self, id: &TaskId) -> Result<TaskView, AgentError> {
        if let Some(task) = self.tasks.lock().await.get(id).cloned() {
            return Ok(task.view().await);
        }
        if let Ok(Some(row)) = self.service.get_task_journal(&id.to_string()).await {
            let steps = self
                .service
                .list_task_steps(&row.id)
                .await
                .unwrap_or_default();
            let ws = self
                .service
                .get_task_workspace(&row.id)
                .await
                .ok()
                .flatten()
                .map(TaskWorkspaceView::from);
            let mut view = stored_to_view(row, steps);
            view.workspace = ws;
            if let Ok(Some(cp)) = self.service.get_task_checkpoint(&id.to_string()).await {
                view.plan_dag = cp.plan_dag;
                view.ledger = Some(cp.ledger);
                view.matched_skills = cp.matched_skill_ids;
            }
            return Ok(view);
        }
        Err(AgentError::NoSuchTask)
    }

    /// Every task, newest first by creation (merging live memory + SQLite history).
    pub async fn list(&self) -> Vec<TaskView> {
        let mut seen = std::collections::HashSet::new();
        let mut views = Vec::new();
        {
            let tasks = self.tasks.lock().await;
            for t in tasks.values() {
                seen.insert(t.id);
                views.push(t.view().await);
            }
        }
        if let Ok(rows) = self.service.list_task_journals(MAX_FINISHED_TASKS).await {
            for row in rows {
                let Ok(uid) = Uuid::parse_str(&row.id) else {
                    continue;
                };
                let tid = TaskId::from(uid);
                if seen.insert(tid) {
                    let steps = self
                        .service
                        .list_task_steps(&row.id)
                        .await
                        .unwrap_or_default();
                    let ws = self
                        .service
                        .get_task_workspace(&row.id)
                        .await
                        .ok()
                        .flatten()
                        .map(TaskWorkspaceView::from);
                    let mut view = stored_to_view(row, steps);
                    view.workspace = ws;
                    if let Ok(Some(cp)) =
                        self.service.get_task_checkpoint(&view.id.to_string()).await
                    {
                        view.plan_dag = cp.plan_dag;
                        view.ledger = Some(cp.ledger);
                        view.matched_skills = cp.matched_skill_ids;
                    }
                    views.push(view);
                }
            }
        }
        views.sort_by_key(|v| std::cmp::Reverse(v.created_at));
        let scrubber = self.history_scrubber().await;
        views.iter().map(|v| scrubber.scrub_serde(v)).collect()
    }

    /// Queues a live operator guidance note into the running task's next step
    /// (`POST /tasks/{id}/nudge`, `#12` Mid-Run Note Injection).
    pub async fn nudge(&self, id: &TaskId, message: String) -> Result<TaskView, AgentError> {
        let clean = message.trim().to_string();
        if clean.is_empty() {
            return Err(AgentError::BadRequest(
                "nudge message must not be empty".into(),
            ));
        }
        if clean.len() > 1024 {
            return Err(AgentError::BadRequest(
                "nudge message must be at most 1024 bytes".into(),
            ));
        }
        let task = self
            .tasks
            .lock()
            .await
            .get(id)
            .cloned()
            .ok_or(AgentError::NoSuchTask)?;
        task.push_nudge(clean).await?;
        let view = task.view().await;
        Ok(self.history_scrubber().await.scrub_serde(&view))
    }

    /// Resumes a task paused in `awaiting_human` (`POST /tasks/{id}/resume`).
    pub async fn resume(
        &self,
        id: &TaskId,
        req: ResumeTaskRequest,
    ) -> Result<TaskView, AgentError> {
        let task = self.tasks.lock().await.get(id).cloned();
        let Some(task) = task else {
            // Check that the task exists before enqueueing an IPC command.
            let existing = self.get(id).await?;
            if existing.state != TaskState::AwaitingHuman {
                return Err(AgentError::NotAwaitingHuman(id.to_string()));
            }
            let payload = serde_json::to_string(&req).ok();
            self.service
                .enqueue_task_command(&id.to_string(), "handback", payload.as_deref())
                .await
                .map_err(|e| AgentError::BadRequest(e.to_string()))?;
            return Ok(existing);
        };
        let row = {
            let mut inner = task.inner.lock().await;
            if inner.state != TaskState::AwaitingHuman && !inner.paused {
                return Err(AgentError::NotAwaitingHuman(id.to_string()));
            }
            if inner.human_gate.as_ref().map(|g| g.kind.as_str()) == Some("closure_approval")
                || inner.pending_approval.as_ref().map(|p| p.risk)
                    == Some(crate::workflow::ActionRisk::Finish)
            {
                inner.human_approved_closure = true;
            }
            inner.state = TaskState::Running;
            inner.human_gate = None;
            inner.paused = false;
            inner.control = None;
            inner.pending_approval = None;
            inner.lease_deadline = None;
            inner.yield_reason = None;
            inner.operator_note = req
                .operator_note
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            inner.updated_at = OffsetDateTime::now_utc();
            inner.event_seq += 1;
            task.emit_event(TaskEvent {
                seq: inner.event_seq,
                task_id: task.id,
                kind: "gate_resumed".into(),
                state: TaskState::Running,
                step_index: None,
                detail: inner.operator_note.clone(),
                timestamp: hollow_store::now_rfc3339(),
            });
            task.to_stored_row(&inner)
        };
        if let Some(ref svc) = task.service {
            let _ = svc.upsert_task_journal(&row).await;
        }
        task.yield_requested.store(false, Ordering::SeqCst);
        task.resume_notify.notify_waiters();
        let view = task.view().await;
        Ok(self.history_scrubber().await.scrub_serde(&view))
    }

    /// Yields control of a running task to the human operator (`POST /tasks/{id}/yield`).
    pub async fn yield_task(
        &self,
        id: &TaskId,
        reason: Option<String>,
    ) -> Result<TaskView, AgentError> {
        let task = self
            .tasks
            .lock()
            .await
            .get(id)
            .cloned()
            .ok_or(AgentError::NoSuchTask)?;
        let clean_reason = reason
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Operator took over in browser".into());
        let last_origin = {
            let mut inner = task.inner.lock().await;
            if !inner.state.is_live() {
                let view = task.view().await;
                return Ok(self.history_scrubber().await.scrub_serde(&view));
            }
            inner.yield_reason = Some(clean_reason.clone());
            inner.had_friction = true;
            inner.last_origin.clone()
        };
        if let Some(origin) = last_origin {
            let _ = self
                .service
                .record_origin_friction_decay(&task.profile_id, &origin)
                .await;
        }
        task.yield_requested.store(true, Ordering::SeqCst);
        let now = OffsetDateTime::now_utc();
        let exp = now + time::Duration::seconds(900);
        let fmt = &time::format_description::well_known::Rfc3339;
        task.enter_human_gate(crate::proofs::HumanGateView {
            kind: "copilot_yield".into(),
            reason: clean_reason,
            observed_url: String::new(),
            triggered_at: now.format(fmt).unwrap_or_default(),
            lease_expires_at: exp.format(fmt).unwrap_or_default(),
            timeout_policy: crate::proofs::HumanTimeoutPolicy::DetachKeepBrowser,
        })
        .await;
        let view = task.view().await;
        Ok(self.history_scrubber().await.scrub_serde(&view))
    }

    /// Subscribes to live `SSE` events for `id` (if currently active in memory).
    pub async fn subscribe(
        &self,
        id: &TaskId,
    ) -> Result<
        (
            TaskView,
            Option<tokio::sync::broadcast::Receiver<TaskEvent>>,
        ),
        AgentError,
    > {
        let view = self.get(id).await?;
        let rx = self
            .tasks
            .lock()
            .await
            .get(id)
            .map(|t| t.events.subscribe());
        Ok((view, rx))
    }

    /// Cancels a task. Idempotent.
    pub async fn cancel(&self, id: &TaskId) -> Result<TaskView, AgentError> {
        let Some(task) = self.tasks.lock().await.get(id).cloned() else {
            let view = self.get(id).await?;
            if view.state.is_live() {
                let _ = self
                    .service
                    .enqueue_task_command(&id.to_string(), "cancel", None)
                    .await;
            }
            return Ok(view);
        };
        let last_origin = {
            let mut inner = task.inner.lock().await;
            inner.had_friction = true;
            inner.last_origin.clone()
        };
        if let Some(origin) = last_origin {
            let _ = self
                .service
                .record_origin_friction_decay(&task.profile_id, &origin)
                .await;
        }
        task.cancelled.store(true, Ordering::Relaxed);
        task.resume_notify.notify_waiters();
        task.finish(TaskState::Cancelled, Some("cancelled".into()))
            .await;
        let view = task.view().await;
        Ok(self.history_scrubber().await.scrub_serde(&view))
    }

    pub async fn pause(&self, id: &TaskId) -> Result<TaskView, AgentError> {
        self.control(id, "pause", None).await
    }

    pub async fn takeover(&self, id: &TaskId) -> Result<TaskView, AgentError> {
        self.control(id, "takeover", None).await
    }

    pub async fn handback(
        &self,
        id: &TaskId,
        req: ResumeTaskRequest,
    ) -> Result<TaskView, AgentError> {
        let payload = serde_json::to_string(&req).ok();
        self.control(id, "handback", payload.as_deref()).await
    }

    pub async fn message_task(&self, id: &TaskId, text: &str) -> Result<TaskView, AgentError> {
        let payload = serde_json::json!({ "text": text }).to_string();
        self.control(id, "message", Some(&payload)).await
    }

    pub async fn extend_lease(&self, id: &TaskId, extra_secs: u64) -> Result<TaskView, AgentError> {
        let payload = serde_json::json!({ "extra_secs": extra_secs }).to_string();
        self.control(id, "extend", Some(&payload)).await
    }

    pub async fn approve(&self, id: &TaskId) -> Result<TaskView, AgentError> {
        self.control(id, "approve", None).await
    }

    pub async fn set_auto_approve(
        &self,
        id: &TaskId,
        enabled: bool,
    ) -> Result<TaskView, AgentError> {
        let payload = serde_json::json!({ "enabled": enabled }).to_string();
        self.control(id, "auto_approve", Some(&payload)).await
    }

    pub async fn set_max_steps(&self, id: &TaskId, max_steps: u32) -> Result<TaskView, AgentError> {
        if max_steps == 0 || max_steps > MAX_STEPS_CAP {
            return Err(AgentError::BadRequest(format!(
                "max_steps must be between 1 and {MAX_STEPS_CAP} (got {max_steps})"
            )));
        }
        let payload = serde_json::json!({ "max_steps": max_steps }).to_string();
        self.control(id, "set_max_steps", Some(&payload)).await
    }

    pub async fn skip_approval(&self, id: &TaskId) -> Result<TaskView, AgentError> {
        self.control(id, "skip", None).await
    }

    /// Starts a follow-on task on the same profile, restoring the persisted DAG checkpoint
    /// and Task Ledger (`done`, `blocked`, `next`, `open_questions`) across crashes,
    /// interruptions, or model handoffs (`Pillar 7`).
    pub async fn continue_task(
        &self,
        id: &TaskId,
        extra_steps: Option<u32>,
    ) -> Result<TaskView, AgentError> {
        let view = self.get(id).await?;
        if view.state.is_live() {
            return Err(AgentError::TaskAlreadyRunning(id.to_string()));
        }
        let extra = extra_steps.unwrap_or(10).clamp(1, MAX_STEPS_CAP);
        let summary: String = view
            .steps
            .iter()
            .rev()
            .take(8)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|s| {
                let label = s.label.clone().unwrap_or_else(|| s.action.brief_label());
                format!("{}. {label} -> {}", s.index, s.outcome)
            })
            .collect::<Vec<_>>()
            .join("\n");
        let saved_cp = self
            .service
            .get_task_checkpoint(&id.to_string())
            .await
            .ok()
            .flatten();
        let ledger_context = saved_cp
            .as_ref()
            .map(|cp| {
                crate::cognitive::format_dag_and_ledger_banner(
                    &cp.plan_dag,
                    &cp.ledger,
                    cp.plan_deltas.last(),
                )
            })
            .filter(|s| !s.is_empty())
            .map(|s| format!("\n{s}"))
            .unwrap_or_default();
        let original_goal = saved_cp
            .as_ref()
            .map(|cp| cp.goal.clone())
            .unwrap_or_else(|| view.task.clone());
        let mut spec = TaskSpec {
            task: format!(
                "Resume long-horizon task from checkpoint on the current page.\nOriginal goal: {original_goal}{ledger_context}\nRecent steps:\n{summary}"
            ),
            url: None,
            max_steps: Some(extra),
            resume_checkpoint_task_id: Some(id.to_string()),
            ..Default::default()
        };
        if let Ok(Some(row)) = self.service.get_task_journal(&id.to_string()).await {
            if let Ok(prev) = serde_json::from_str::<TaskSpec>(&row.spec_json) {
                spec.guardrails = prev.guardrails;
                spec.output_format = prev.output_format;
                spec.input_realism = prev.input_realism;
                spec.navigation_policy = prev.navigation_policy;
                spec.claim_schema = prev.claim_schema;
                spec.confidence_threshold = prev.confidence_threshold;
                spec.headless = prev.headless;
            }
        }
        self.start(view.profile_id, spec).await
    }

    pub async fn step_prompt(&self, id: &TaskId, index: u32) -> Result<Option<String>, AgentError> {
        let scrubber = self.history_scrubber().await;
        let file = self.artifact_dir(id).join(format!("prompt-{index}.txt"));
        if let Ok(text) = std::fs::read_to_string(&file) {
            return Ok(Some(scrubber.scrub(&text)));
        }
        let task = self
            .tasks
            .lock()
            .await
            .get(id)
            .cloned()
            .ok_or(AgentError::NoSuchTask)?;
        let prompt = task.inner.lock().await.last_prompt.clone();
        Ok(prompt.map(|p| scrubber.scrub(&p)))
    }

    async fn control(
        &self,
        id: &TaskId,
        command: &str,
        payload: Option<&str>,
    ) -> Result<TaskView, AgentError> {
        if let Some(task) = self.tasks.lock().await.get(id).cloned() {
            apply_task_command(&task, command, payload).await?;
            let view = task.view().await;
            return Ok(self.history_scrubber().await.scrub_serde(&view));
        }
        let view = self.get(id).await?;
        self.service
            .enqueue_task_command(&id.to_string(), command, payload)
            .await
            .map_err(|e| AgentError::BadRequest(e.to_string()))?;
        Ok(view)
    }
}

fn infer_stored_failure_kind(state: TaskState, error: Option<&str>) -> Option<String> {
    if state != TaskState::Failed {
        return None;
    }
    let msg = error.unwrap_or_default();
    if msg.contains("step budget") {
        Some("budget_exhausted".into())
    } else if msg.contains("completion proof failed") {
        Some("proof_failed".into())
    } else if msg.contains("the model call failed")
        || msg.contains("the model provider answered")
        || msg.contains("the model's reply")
        || msg.contains("could not read the action")
        || msg.contains("No LLM model endpoint")
    {
        Some("provider_error".into())
    } else if msg.contains("could not observe")
        || msg.contains("could not attach")
        || msg.contains("could not start the profile's browser")
    {
        Some("browser_error".into())
    } else {
        Some("model_refused".into())
    }
}

fn stored_to_view(
    row: hollow_store::StoredTaskRow,
    step_rows: Vec<hollow_store::StoredStepRow>,
) -> TaskView {
    let fmt = &time::format_description::well_known::Rfc3339;
    let id = Uuid::parse_str(&row.id)
        .map(TaskId::from)
        .unwrap_or_else(|_| TaskId::new());
    let created_at =
        OffsetDateTime::parse(&row.created_at, fmt).unwrap_or_else(|_| OffsetDateTime::now_utc());
    let updated_at = OffsetDateTime::parse(&row.updated_at, fmt).unwrap_or(created_at);
    let steps = step_rows
        .into_iter()
        .filter_map(|s| {
            let action: Decision = serde_json::from_str(&s.action_json).ok()?;
            let elapsed = s.elapsed_ms.map(|n| n.max(0) as u64);
            Some(StepRecord {
                index: s.step_index,
                action,
                outcome: s.outcome,
                label: s.label,
                screenshot: s.screenshot,
                elapsed_ms: elapsed,
                duration_ms: elapsed,
                usage: None,
                screenshot_data_url: None,
            })
        })
        .collect();
    let closure_tier = match row.closure_tier.as_str() {
        "skim" => crate::proofs::ClosureTier::Skim,
        "human_gate" => crate::proofs::ClosureTier::HumanGate,
        _ => crate::proofs::ClosureTier::Auto,
    };
    let human_gate = row
        .human_gate_json
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok());
    let proof_results = serde_json::from_str(&row.proof_results_json).unwrap_or_default();
    let state = TaskState::from_str_lossy(&row.state);
    let failure_kind = infer_stored_failure_kind(state, row.error.as_deref());
    let (error_class, error_message) = match row.error.as_deref() {
        Some(raw) if !raw.is_empty() => {
            let class = crate::workflow::FailureClass::classify(raw);
            (Some(class.as_str().to_string()), Some(class.message(raw)))
        }
        _ => (None, None),
    };
    let parsed_spec = serde_json::from_str::<serde_json::Value>(&row.spec_json).ok();
    let output_format = parsed_spec.as_ref().and_then(|v| {
        v.get("output_format")
            .and_then(|f| f.as_str())
            .map(str::to_string)
    });
    let auto_approve = parsed_spec
        .as_ref()
        .and_then(|v| v.get("auto_approve"))
        .and_then(|b| b.as_bool())
        .unwrap_or(false);
    let headless = parsed_spec
        .as_ref()
        .and_then(|v| v.get("headless"))
        .and_then(|b| b.as_bool())
        .unwrap_or(false);
    let max_steps = parsed_spec
        .as_ref()
        .and_then(|v| v.get("max_steps"))
        .and_then(|n| n.as_u64())
        .map(|n| (n as u32).clamp(1, MAX_STEPS_CAP))
        .unwrap_or(DEFAULT_MAX_STEPS);

    TaskView {
        id,
        profile_id: row.profile_id,
        state,
        task: row.task,
        max_steps,
        steps,
        result: row.result,
        error: row.error,
        error_class,
        error_message,
        failure_kind,
        usage: TaskUsageView::default(),
        idempotency_key: row.idempotency_key,
        closure_tier,
        human_gate,
        proof_results,
        phase: None,
        live_screenshot: None,
        control: None,
        pending_approval: None,
        auto_approve,
        headless,
        output_format,
        structured_result: None,
        workspace: None,
        recalled_memories: Vec::new(),
        matched_skills: Vec::new(),
        plan_dag: Vec::new(),
        ledger: None,
        created_at,
        updated_at,
    }
}

async fn load_profile_context(
    service: &Service,
    profile_id: ProfileId,
) -> Option<crate::workflow::ProfileContext> {
    let profile = service.get_profile(&profile_id).await.ok()?;
    let mut ctx = crate::workflow::ProfileContext {
        name: profile.name.clone(),
        expected_country: None,
        timezone: profile.settings.timezone.clone(),
        language: profile.settings.accept_languages.clone(),
    };
    if let Some(proxy_id) = profile.proxy_id {
        if let Ok(proxy) = service.get_proxy(&proxy_id).await {
            if ctx.expected_country.is_none() {
                ctx.expected_country = proxy.expected_country.clone();
            }
        }
    }
    if let Some(identity_id) = profile.identity_id {
        if let Ok(identity) = service.get_identity(&identity_id).await {
            if ctx.timezone.as_deref().is_none_or(str::is_empty) {
                ctx.timezone = Some(identity.timezone.clone());
            }
            if ctx.language.as_deref().is_none_or(str::is_empty) {
                ctx.language = Some(if identity.languages.is_empty() {
                    identity.language.clone()
                } else {
                    identity.languages.join(",")
                });
            }
        }
    }
    Some(ctx)
}

async fn apply_task_command(
    task: &TaskShared,
    command: &str,
    payload: Option<&str>,
) -> Result<(), AgentError> {
    let payload_json: serde_json::Value = payload
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or(serde_json::Value::Null);
    match command {
        "cancel" => {
            task.cancelled.store(true, Ordering::Relaxed);
            task.resume_notify.notify_waiters();
            task.finish(TaskState::Cancelled, Some("cancelled".into()))
                .await;
            Ok(())
        }
        "pause" | "takeover" => {
            let mut inner = task.inner.lock().await;
            if !inner.state.is_live() {
                return Err(AgentError::BadRequest(format!(
                    "task {} is not running",
                    task.id
                )));
            }
            inner.paused = true;
            inner.control = Some(command.to_string());
            inner.updated_at = OffsetDateTime::now_utc();
            drop(inner);
            task.set_state(
                TaskState::AwaitingHuman,
                "task_paused",
                Some(command.to_string()),
            )
            .await;
            Ok(())
        }
        "handback" | "resume" => {
            let note = payload_json
                .get("operator_note")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let row = {
                let mut inner = task.inner.lock().await;
                if inner.state != TaskState::AwaitingHuman && !inner.paused {
                    return Err(AgentError::NotAwaitingHuman(task.id.to_string()));
                }
                if inner.human_gate.as_ref().map(|g| g.kind.as_str()) == Some("closure_approval")
                    || inner.pending_approval.as_ref().map(|p| p.risk)
                        == Some(crate::workflow::ActionRisk::Finish)
                {
                    inner.human_approved_closure = true;
                }
                inner.state = TaskState::Running;
                inner.human_gate = None;
                inner.paused = false;
                inner.control = None;
                inner.pending_approval = None;
                inner.approval_resolution = None;
                inner.lease_deadline = None;
                inner.yield_reason = None;
                inner.operator_note = note.clone();
                inner.updated_at = OffsetDateTime::now_utc();
                inner.event_seq += 1;
                task.emit_event(TaskEvent {
                    seq: inner.event_seq,
                    task_id: task.id,
                    kind: "gate_resumed".into(),
                    state: TaskState::Running,
                    step_index: None,
                    detail: note,
                    timestamp: hollow_store::now_rfc3339(),
                });
                task.to_stored_row(&inner)
            };
            if let Some(ref svc) = task.service {
                let _ = svc.upsert_task_journal(&row).await;
            }
            task.yield_requested.store(false, Ordering::SeqCst);
            task.resume_notify.notify_waiters();
            Ok(())
        }
        "message" => {
            let text = payload_json
                .get("text")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| AgentError::BadRequest("message text is empty".into()))?;
            let mut inner = task.inner.lock().await;
            match inner.operator_note.as_mut() {
                Some(existing) => {
                    existing.push('\n');
                    existing.push_str(text);
                }
                None => inner.operator_note = Some(text.to_string()),
            }
            inner.updated_at = OffsetDateTime::now_utc();
            Ok(())
        }
        "extend" => {
            let extra = payload_json
                .get("extra_secs")
                .and_then(|v| v.as_u64())
                .unwrap_or(900)
                .clamp(5, 14_400);
            let mut inner = task.inner.lock().await;
            let new_deadline = OffsetDateTime::now_utc() + time::Duration::seconds(extra as i64);
            inner.lease_deadline = Some(new_deadline);
            if let Some(gate) = inner.human_gate.as_mut() {
                let fmt = &time::format_description::well_known::Rfc3339;
                gate.lease_expires_at = new_deadline.format(fmt).unwrap_or_default();
            }
            inner.updated_at = OffsetDateTime::now_utc();
            Ok(())
        }
        "approve" | "skip" | "stop" => {
            let mut inner = task.inner.lock().await;
            if inner.pending_approval.is_none() && inner.state != TaskState::AwaitingHuman {
                return Err(AgentError::NotPaused(task.id.to_string()));
            }
            inner.approval_resolution = Some(command.to_string());
            if command == "stop" {
                drop(inner);
                task.cancelled.store(true, Ordering::Relaxed);
                task.resume_notify.notify_waiters();
                task.finish(TaskState::Cancelled, Some("stopped by operator".into()))
                    .await;
                return Ok(());
            }
            if command == "approve"
                && (inner.human_gate.as_ref().map(|g| g.kind.as_str()) == Some("closure_approval")
                    || inner.pending_approval.as_ref().map(|p| p.risk)
                        == Some(crate::workflow::ActionRisk::Finish))
            {
                inner.human_approved_closure = true;
            }
            inner.state = TaskState::Running;
            inner.human_gate = None;
            inner.paused = false;
            inner.control = None;
            inner.pending_approval = None;
            inner.lease_deadline = None;
            inner.yield_reason = None;
            inner.updated_at = OffsetDateTime::now_utc();
            let row = task.to_stored_row(&inner);
            drop(inner);
            if let Some(ref svc) = task.service {
                let _ = svc.upsert_task_journal(&row).await;
            }
            task.yield_requested.store(false, Ordering::SeqCst);
            task.resume_notify.notify_waiters();
            Ok(())
        }
        "auto_approve" => {
            let enabled = payload
                .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
                .and_then(|v| v.get("enabled").and_then(|b| b.as_bool()))
                .unwrap_or(true);
            let mut inner = task.inner.lock().await;
            inner.auto_approve = enabled;
            let sensitive_read = inner.pending_approval.as_ref().map(|p| p.risk)
                == Some(crate::workflow::ActionRisk::SensitiveRead);
            let gate_kind = inner
                .human_gate
                .as_ref()
                .map(|g| g.kind.clone())
                .unwrap_or_default();
            let is_approvable_gate = (!sensitive_read && inner.pending_approval.is_some())
                || matches!(
                    gate_kind.as_str(),
                    "action_approval" | "high_stakes_commit" | "closure_approval"
                )
                || (gate_kind.starts_with("approval:") && gate_kind != "approval:sensitive_read")
                || gate_kind.starts_with("confidence")
                || gate_kind.starts_with("escalation");
            let should_resume =
                enabled && inner.state == TaskState::AwaitingHuman && is_approvable_gate;
            if should_resume {
                inner.approval_resolution = Some("approve".into());
                if gate_kind == "closure_approval"
                    || inner.pending_approval.as_ref().map(|p| p.risk)
                        == Some(crate::workflow::ActionRisk::Finish)
                {
                    inner.human_approved_closure = true;
                }
                inner.state = TaskState::Running;
                inner.human_gate = None;
                inner.paused = false;
                inner.control = None;
                inner.pending_approval = None;
                inner.lease_deadline = None;
                inner.yield_reason = None;
            }
            inner.updated_at = OffsetDateTime::now_utc();
            let row = task.to_stored_row(&inner);
            drop(inner);
            if let Some(ref svc) = task.service {
                let _ = svc.upsert_task_journal(&row).await;
            }
            if should_resume {
                task.yield_requested.store(false, Ordering::SeqCst);
                task.resume_notify.notify_waiters();
            }
            Ok(())
        }
        "set_max_steps" => {
            let requested = payload_json
                .get("max_steps")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| AgentError::BadRequest("missing max_steps".into()))?;
            let clamped = (requested as u32).clamp(1, MAX_STEPS_CAP);
            let mut inner = task.inner.lock().await;
            inner.max_steps = clamped;
            inner.updated_at = OffsetDateTime::now_utc();
            inner.event_seq += 1;
            task.emit_event(TaskEvent {
                seq: inner.event_seq,
                task_id: task.id,
                kind: "max_steps_updated".into(),
                state: inner.state,
                step_index: None,
                detail: Some(format!("max_steps={clamped}")),
                timestamp: hollow_store::now_rfc3339(),
            });
            let row = task.to_stored_row(&inner);
            drop(inner);
            if let Some(ref svc) = task.service {
                let _ = svc.upsert_task_journal(&row).await;
            }
            Ok(())
        }
        other => Err(AgentError::BadRequest(format!("unknown command {other}"))),
    }
}

async fn apply_pending_commands(shared: &TaskShared) {
    let Some(svc) = shared.service.as_ref() else {
        return;
    };
    if let Ok(cmds) = svc.take_task_commands(&shared.id.to_string()).await {
        for c in cmds {
            let _ = apply_task_command(shared, &c.command, c.payload_json.as_deref()).await;
        }
    }
}

async fn wait_if_paused(shared: &TaskShared, spec: &TaskSpec) -> Option<Terminal> {
    apply_pending_commands(shared).await;
    if shared.is_cancelled() {
        shared
            .finish(TaskState::Cancelled, Some("cancelled".into()))
            .await;
        return Some(Terminal::Cancelled);
    }
    let paused = shared.inner.lock().await.paused;
    if !paused {
        return None;
    }
    let kind = shared
        .inner
        .lock()
        .await
        .control
        .clone()
        .unwrap_or_else(|| "pause".into());
    wait_at_human_gate(
        shared,
        spec,
        kind,
        "The agent is paused. Hand back when you want it to continue.".into(),
        String::new(),
    )
    .await
}

fn artifact_dir(data_root: &std::path::Path, id: &TaskId) -> std::path::PathBuf {
    data_root.join("task-artifacts").join(id.to_string())
}

fn write_artifact(dir: &std::path::Path, name: &str, bytes: &[u8]) -> Option<String> {
    if std::fs::create_dir_all(dir).is_err() {
        return None;
    }
    let path = dir.join(name);
    std::fs::write(&path, bytes).ok()?;
    Some(name.to_string())
}

struct RunCtx {
    launcher: Arc<Launcher>,
    service: Arc<Service>,
    cloud_sync: Arc<crate::cloud_sync::CloudSyncCoordinator>,
    usage_atomics: RunnerUsageAtomics,
    data_root: PathBuf,
    default_headless: bool,
}

async fn launch_browser_for_task(
    ctx: &RunCtx,
    shared: &TaskShared,
    task_headless: Option<bool>,
) -> Option<u16> {
    let profile = match ctx.service.get_profile(&shared.profile_id).await {
        Ok(p) => p,
        Err(_) => {
            ctx.usage_atomics
                .failed_tasks
                .fetch_add(1, Ordering::Relaxed);
            shared
                .finish_with_kind(
                    TaskState::Failed,
                    Some("the profile disappeared before the task started".into()),
                    Some("browser_error"),
                )
                .await;
            return None;
        }
    };
    if let Err(e) = ctx.service.enforce_launch_lifecycle_gate(&profile) {
        ctx.usage_atomics
            .failed_tasks
            .fetch_add(1, Ordering::Relaxed);
        shared
            .finish_with_kind(
                TaskState::Failed,
                Some(e.to_string()),
                Some("browser_error"),
            )
            .await;
        return None;
    }
    if let Err(e) =
        crate::fingerprint::enforce_prelaunch_coherence_gate(&ctx.service, &ctx.launcher, &profile)
            .await
    {
        ctx.usage_atomics
            .failed_tasks
            .fetch_add(1, Ordering::Relaxed);
        shared
            .finish_with_kind(
                TaskState::Failed,
                Some(e.to_string()),
                Some("browser_error"),
            )
            .await;
        return None;
    }
    let upstream = match ctx.service.profile_proxy(&shared.profile_id).await {
        Ok(u) => u,
        Err(e) => {
            ctx.usage_atomics
                .failed_tasks
                .fetch_add(1, Ordering::Relaxed);
            shared
                .finish_with_kind(
                    TaskState::Failed,
                    Some(format!("the profile's proxy could not be resolved: {e}")),
                    Some("browser_error"),
                )
                .await;
            return None;
        }
    };
    let identity = match profile.identity_id {
        Some(iid) => match ctx.service.get_identity(&iid).await {
            Ok(i) => Some(i),
            Err(e) => {
                ctx.usage_atomics
                    .failed_tasks
                    .fetch_add(1, Ordering::Relaxed);
                shared
                    .finish_with_kind(
                        TaskState::Failed,
                        Some(format!("the profile's identity could not be resolved: {e}")),
                        Some("browser_error"),
                    )
                    .await;
                return None;
            }
        },
        None => None,
    };
    if let Err(e) = ctx
        .cloud_sync
        .acquire_launch_lease(&shared.profile_id, &profile.name)
        .await
    {
        ctx.usage_atomics
            .failed_tasks
            .fetch_add(1, Ordering::Relaxed);
        shared
            .finish_with_kind(
                TaskState::Failed,
                Some(e.to_string()),
                Some("browser_error"),
            )
            .await;
        return None;
    }
    let mut launch_profile = profile.clone();
    let effective_headless = task_headless.unwrap_or(profile.settings.headless || ctx.default_headless);
    launch_profile.settings.headless = effective_headless;
    match ctx
        .launcher
        .launch(&launch_profile, upstream.as_ref(), identity.as_ref(), false)
        .await
    {
        Ok(l) => {
            ctx.launcher
                .finalize_post_launch(&ctx.service, &launch_profile, &l)
                .await;
            Some(l.debug_port)
        }
        Err(e) => {
            let _ = ctx.cloud_sync.force_release_lease(&shared.profile_id).await;
            let _ = ctx
                .service
                .record_velocity_event(&shared.profile_id, "launch", "failed")
                .await;
            ctx.usage_atomics
                .failed_tasks
                .fetch_add(1, Ordering::Relaxed);
            shared
                .finish_with_kind(
                    TaskState::Failed,
                    Some(format!("could not start the profile's browser: {e}")),
                    Some("browser_error"),
                )
                .await;
            None
        }
    }
}

async fn run_task<D: Decider + Send>(
    ctx: RunCtx,
    shared: Arc<TaskShared>,
    spec: TaskSpec,
    decider: D,
) {
    let mut decider = decider;
    shared
        .set_state(TaskState::Launching, "task_launching", None)
        .await;

    let profile_humanize = ctx
        .service
        .get_profile(&shared.profile_id)
        .await
        .map(|p| p.settings.humanize_input)
        .unwrap_or(false);

    let (port, reused_running_browser) = match ctx.launcher.debug_port(&shared.profile_id).await {
        Some(p) => {
            let currently_headless = ctx
                .launcher
                .expected_environment(&shared.profile_id)
                .await
                .is_some_and(|(_, h)| h);
            if currently_headless && spec.headless == Some(false) {
                if let Ok(profile) = ctx.service.get_profile(&shared.profile_id).await {
                    let upstream = ctx.service.profile_proxy(&shared.profile_id).await.ok().flatten();
                    let identity = match profile.identity_id {
                        Some(iid) => ctx.service.get_identity(&iid).await.ok(),
                        None => None,
                    };
                    let _ = ctx
                        .launcher
                        .open_window(&profile, upstream.as_ref(), identity.as_ref())
                        .await;
                }
                if let Some(fresh) = ctx.launcher.debug_port(&shared.profile_id).await {
                    (fresh, true)
                } else {
                    match launch_browser_for_task(&ctx, &shared, spec.headless).await {
                        Some(np) => (np, false),
                        None => return,
                    }
                }
            } else {
                (p, true)
            }
        }
        None => match launch_browser_for_task(&ctx, &shared, spec.headless).await {
            Some(p) => (p, false),
            None => return,
        },
    };
    let actual_headless = ctx
        .launcher
        .expected_environment(&shared.profile_id)
        .await
        .map(|(_, h)| h)
        .unwrap_or_else(|| spec.headless.unwrap_or(ctx.default_headless));
    shared.set_headless(actual_headless).await;

    let effective_mode = match spec.input_realism {
        Some(mode) => mode,
        None if profile_humanize => crate::sessions::InputRealismMode::NaturalSeeded,
        None => spec.resolved_input_realism(),
    };
    let realism = effective_mode.to_cdp(shared.profile_id);
    let first_connect = CdpTaskDriver::connect(
        port,
        shared.profile_id,
        ctx.service.clone(),
        ctx.launcher.clone(),
        realism,
        spec.navigation_policy.clone(),
        spec.target_tab_id.as_deref(),
        spec.scope_selector.clone(),
    )
    .await;

    let driver = match first_connect {
        Ok(d) => d.with_site_credentials(&spec.credentials),
        Err(_first_err) if reused_running_browser => {
            tracing::warn!(
                profile = %shared.profile_id,
                stale_port = port,
                "existing browser debug port did not respond; stopping stale handle and relaunching profile"
            );
            let _ = ctx.launcher.stop(&shared.profile_id).await;
            let _ = std::fs::remove_file(
                ctx.data_root
                    .join("locks")
                    .join(format!("{}.lease", shared.profile_id)),
            );
            let Some(fresh_port) = launch_browser_for_task(&ctx, &shared, spec.headless).await else {
                return;
            };
            match CdpTaskDriver::connect(
                fresh_port,
                shared.profile_id,
                ctx.service.clone(),
                ctx.launcher.clone(),
                realism,
                spec.navigation_policy.clone(),
                spec.target_tab_id.as_deref(),
                spec.scope_selector.clone(),
            )
            .await
            {
                Ok(d) => d.with_site_credentials(&spec.credentials),
                Err(e) => {
                    ctx.usage_atomics
                        .failed_tasks
                        .fetch_add(1, Ordering::Relaxed);
                    shared
                        .finish_with_kind(
                            TaskState::Failed,
                            Some(format!("could not attach to the browser: {e}")),
                            Some("browser_error"),
                        )
                        .await;
                    return;
                }
            }
        }
        Err(e) => {
            ctx.usage_atomics
                .failed_tasks
                .fetch_add(1, Ordering::Relaxed);
            shared
                .finish_with_kind(
                    TaskState::Failed,
                    Some(format!("could not attach to the browser: {e}")),
                    Some("browser_error"),
                )
                .await;
            return;
        }
    };

    let outcome = drive_to_completion_with_usage(
        &driver,
        &mut decider,
        &spec,
        &shared,
        Some(&ctx.usage_atomics),
        Some(&ctx.data_root),
    )
    .await;
    match outcome {
        Terminal::Done(_) => {
            ctx.usage_atomics
                .completed_tasks
                .fetch_add(1, Ordering::Relaxed);
        }
        Terminal::Failed(_) | Terminal::DetachedStopBrowser => {
            ctx.usage_atomics
                .failed_tasks
                .fetch_add(1, Ordering::Relaxed);
        }
        _ => {}
    }
    // Only record a failed velocity event on actual browser/transport faults;
    // local LLM endpoint errors, step limits, or operator cancellations must
    // never flag the browser profile for G9 Attempt Velocity / Cooldown.
    let fail_kind_for_vel = shared.inner.lock().await.failure_kind.clone();
    if matches!(outcome, Terminal::Done(_)) {
        let _ = ctx
            .service
            .record_velocity_event(&shared.profile_id, "agent_task", "ok")
            .await;
    } else if matches!(outcome, Terminal::Failed(_))
        && fail_kind_for_vel.as_deref() == Some("browser_error")
    {
        let _ = ctx
            .service
            .record_velocity_event(&shared.profile_id, "agent_task", "failed")
            .await;
    }
    if let Some(ref mc) = shared.memory_coord {
        let (
            last_origin,
            steps_snap,
            recalled_ids,
            matched_skills,
            term_state,
            res_msg,
            err_msg,
            fail_kind,
            ws_snap,
        ) = {
            let inner = shared.inner.lock().await;
            (
                inner.last_origin.clone(),
                inner.steps.clone(),
                inner.recalled_memory_ids.clone(),
                inner.matched_skills.clone(),
                inner.state,
                inner.result.clone(),
                inner.error.clone(),
                inner.failure_kind.clone(),
                inner.workspace.clone(),
            )
        };
        mc.learn_from_attempt(
            shared.profile_id,
            &shared.id.to_string(),
            &shared.task,
            &spec.credentials,
            last_origin.as_deref(),
            &steps_snap,
            &recalled_ids,
            term_state,
            err_msg.as_deref(),
            fail_kind.as_deref(),
            ws_snap.as_ref(),
        )
        .await;
        if let Some(ref svc) = shared.service {
            let acct = mc.active_account_id();
            crate::cognitive::post_run_cognitive_learning(
                svc,
                &acct,
                shared.profile_id,
                &shared.id.to_string(),
                &shared.task,
                last_origin.as_deref(),
                &steps_snap,
                &matched_skills,
                term_state,
                res_msg.as_deref(),
                err_msg.as_deref(),
            )
            .await;
        }
    }
    driver.close().await;
    if matches!(outcome, Terminal::DetachedStopBrowser)
        && ctx.launcher.stop(&shared.profile_id).await.is_ok()
    {
        ctx.cloud_sync.on_profile_stopped(&shared.profile_id).await;
    }
}

#[allow(dead_code)]
pub(crate) enum Terminal {
    Done(String),
    Failed(String),
    Cancelled,
    DetachedKeepBrowser,
    DetachedStopBrowser,
}

async fn wait_at_human_gate(
    shared: &TaskShared,
    spec: &TaskSpec,
    kind: String,
    reason: String,
    observed_url: String,
) -> Option<Terminal> {
    wait_at_human_gate_inner(shared, spec, kind, reason, observed_url, false).await
}

async fn wait_at_human_gate_inner(
    shared: &TaskShared,
    spec: &TaskSpec,
    kind: String,
    reason: String,
    observed_url: String,
    entered_via_yield: bool,
) -> Option<Terminal> {
    let ttl_secs = spec.human_timeout_secs.unwrap_or(900).clamp(5, 14_400);
    let now = OffsetDateTime::now_utc();
    let exp = now + time::Duration::seconds(ttl_secs as i64);

    if shared.is_cancelled() {
        shared
            .finish(TaskState::Cancelled, Some("cancelled".into()))
            .await;
        return Some(Terminal::Cancelled);
    }

    let already_in_gate = {
        let mut inner = shared.inner.lock().await;
        if inner.state == TaskState::AwaitingHuman {
            if let Some(g) = inner
                .human_gate
                .as_mut()
                .filter(|g| g.observed_url.is_empty() && !observed_url.is_empty())
            {
                g.observed_url = observed_url.clone();
            }
            if inner.lease_deadline.is_none() {
                inner.lease_deadline = Some(exp);
            }
            inner.phase = Some("needs_you".into());
            true
        } else {
            false
        }
    };

    if !already_in_gate {
        if entered_via_yield {
            // `yield_task` already called `enter_human_gate`; if `state` is no longer
            // `AwaitingHuman`, `resume()` or `cancel()` already ran before we arrived.
            if shared.is_cancelled() {
                shared
                    .finish(TaskState::Cancelled, Some("cancelled".into()))
                    .await;
                return Some(Terminal::Cancelled);
            }
            return None;
        }
        let fmt = &time::format_description::well_known::Rfc3339;
        let gate = crate::proofs::HumanGateView {
            kind,
            reason,
            observed_url,
            triggered_at: now.format(fmt).unwrap_or_default(),
            lease_expires_at: exp.format(fmt).unwrap_or_default(),
            timeout_policy: spec.human_timeout_policy,
        };
        {
            let mut inner = shared.inner.lock().await;
            inner.lease_deadline = Some(exp);
            inner.phase = Some("needs_you".into());
        }
        shared.enter_human_gate(gate).await;
    }

    loop {
        let notified = shared.resume_notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();

        apply_pending_commands(shared).await;
        if shared.is_cancelled() {
            shared
                .finish(TaskState::Cancelled, Some("cancelled".into()))
                .await;
            return Some(Terminal::Cancelled);
        }
        let deadline = {
            let inner = shared.inner.lock().await;
            if inner.state == TaskState::Running && !inner.paused {
                return None;
            }
            if !inner.state.is_live() {
                return Some(Terminal::Failed(String::new()));
            }
            inner.lease_deadline.unwrap_or(exp)
        };
        let remaining = deadline - OffsetDateTime::now_utc();
        if remaining <= time::Duration::ZERO {
            match spec.human_timeout_policy {
                crate::proofs::HumanTimeoutPolicy::DetachKeepBrowser => {
                    shared
                        .finish(
                            TaskState::Detached,
                            Some("human gate timeout reached; detached while keeping browser session open".into()),
                        )
                        .await;
                    return Some(Terminal::DetachedKeepBrowser);
                }
                crate::proofs::HumanTimeoutPolicy::StopBrowser => {
                    shared
                        .finish_with_kind(
                            TaskState::Failed,
                            Some("human gate timeout reached; browser stopped".into()),
                            Some("gate_timeout"),
                        )
                        .await;
                    return Some(Terminal::DetachedStopBrowser);
                }
            }
        }
        let rem_std = remaining
            .try_into()
            .unwrap_or_else(|_| Duration::from_millis(1));
        let slice = rem_std.min(Duration::from_millis(500));
        let _ = tokio::time::timeout(slice, notified).await;
    }
}

fn fnv1a_update(mut h: u64, bytes: &[u8]) -> u64 {
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

pub(crate) fn page_dom_fingerprint(page: &hollow_cdp::PageSnapshot) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    h = fnv1a_update(h, page.url.as_bytes());
    h = fnv1a_update(h, b"\x1f");
    h = fnv1a_update(h, page.title.as_bytes());
    h = fnv1a_update(h, b"\x1f");
    h = fnv1a_update(h, &(page.elements.len() as u64).to_le_bytes());
    for el in page.elements.iter().take(32) {
        h = fnv1a_update(h, el.id.as_bytes());
        h = fnv1a_update(h, el.role.as_bytes());
        h = fnv1a_update(h, el.name.as_bytes());
        if let Some(ref v) = el.value {
            h = fnv1a_update(h, v.as_bytes());
        }
        h = fnv1a_update(
            h,
            &[
                u8::from(el.checked.unwrap_or(false)),
                u8::from(el.selected.unwrap_or(false)),
                u8::from(el.disabled.unwrap_or(false)),
            ],
        );
    }
    for ch in page.text.chars().take(512) {
        let mut buf = [0u8; 4];
        h = fnv1a_update(h, ch.encode_utf8(&mut buf).as_bytes());
    }
    h
}

pub(crate) fn decision_stall_signature(decision: &Decision) -> Option<String> {
    match decision {
        Decision::Click { reference, .. } => Some(format!("click:{reference}")),
        Decision::Fill { reference, .. } => Some(format!("fill:{reference}")),
        Decision::Press { reference, key, .. } => Some(format!(
            "press:{}:{key}",
            reference.as_deref().unwrap_or("page")
        )),
        Decision::Select {
            reference, option, ..
        } => Some(format!("select:{reference}:{option}")),
        Decision::Toggle { reference, .. } => Some(format!("toggle:{reference}")),
        Decision::Hover { reference, .. } => Some(format!("hover:{reference}")),
        Decision::Scroll { dx, dy, edge, .. } => match edge.as_deref() {
            Some(e) => Some(format!("scroll:{e}")),
            None => Some(format!(
                "scroll:{}:{}",
                dx.round() as i64,
                dy.round() as i64
            )),
        },
        Decision::Navigate { url, .. } => Some(format!("navigate:{url}")),
        Decision::SwitchTab { target_id, .. } => Some(format!("switch_tab:{target_id}")),
        Decision::HandleDialog { accept, .. } => Some(format!("dialog:{accept}")),
        // Read-only / planning / terminal / wait steps are intentionally excluded.
        Decision::Wait { .. }
        | Decision::Extract { .. }
        | Decision::Read { .. }
        | Decision::UpdateWorkspace { .. }
        | Decision::Screenshot { .. }
        | Decision::StageFills { .. }
        | Decision::InvokePlaybook { .. }
        | Decision::NewTab { .. }
        | Decision::CloseTab { .. }
        | Decision::UploadFile { .. }
        | Decision::RequestHuman { .. }
        | Decision::RequestAutofill { .. }
        | Decision::Done { .. }
        | Decision::Fail { .. } => None,
    }
}

/// Sliding-window stall & cycle detector for the agent loop (`#4`).
#[derive(Debug, Default)]
pub(crate) struct StallTracker {
    last_observed_fp: Option<u64>,
    last_step: Option<(u64, String)>,
    unchanged_streak: u32,
    recent_unchanged_sigs: Vec<String>,
    recent_pairs: std::collections::VecDeque<(u64, String)>,
}

impl StallTracker {
    pub(crate) fn observe_and_diagnose(&mut self, cur_fp: u64) -> Option<String> {
        let dom_changed = self.last_observed_fp.is_some_and(|prev| prev != cur_fp);
        self.last_observed_fp = Some(cur_fp);

        if dom_changed {
            self.unchanged_streak = 0;
            self.recent_unchanged_sigs.clear();
            self.last_step = None;
        } else if let Some((prev_fp, prev_sig)) = self.last_step.take() {
            if cur_fp == prev_fp {
                self.unchanged_streak = self.unchanged_streak.saturating_add(1);
                self.recent_unchanged_sigs.push(prev_sig);
                if self.recent_unchanged_sigs.len() > 4 {
                    self.recent_unchanged_sigs.remove(0);
                }
            }
        }

        if self.unchanged_streak >= 3 {
            let joined = self.recent_unchanged_sigs.join(", ");
            return Some(format!(
                "CRITICAL STALL RECOVERY: The last {} actions ({joined}) left the page DOM unchanged. Stop repeating the same interaction — inspect for a blocking modal/overlay, scroll, extract DOM state, or emit request_human/fail.",
                self.unchanged_streak
            ));
        }
        if self.unchanged_streak == 2 {
            let joined = self.recent_unchanged_sigs.join(", ");
            return Some(format!(
                "STALL RECOVERY: The last 2 actions ({joined}) left the page DOM unchanged. Do not repeat the same action — try scrolling into view, waiting, extracting page state, or selecting a different control."
            ));
        }

        // Detect alternating 2-step oscillation: (A, B, A, B) where A != B.
        if self.recent_pairs.len() >= 4 {
            let n = self.recent_pairs.len();
            let a1 = &self.recent_pairs[n - 4];
            let b1 = &self.recent_pairs[n - 3];
            let a2 = &self.recent_pairs[n - 2];
            let b2 = &self.recent_pairs[n - 1];
            if a1 == a2 && b1 == b2 && a1 != b1 {
                return Some(format!(
                    "CYCLE RECOVERY: Detected a repeating 2-step loop ({} <-> {}). Break the cycle by choosing a different control, using extract, or emitting request_human/fail.",
                    a1.1, b1.1
                ));
            }
        }
        None
    }

    pub(crate) fn record_action(&mut self, pre_fp: u64, decision: &Decision) {
        if let Some(sig) = decision_stall_signature(decision) {
            self.last_step = Some((pre_fp, sig.clone()));
            self.recent_pairs.push_back((pre_fp, sig));
            while self.recent_pairs.len() > 6 {
                self.recent_pairs.pop_front();
            }
        } else {
            self.last_step = None;
        }
    }

    pub(crate) fn reset(&mut self) {
        self.last_observed_fp = None;
        self.last_step = None;
        self.unchanged_streak = 0;
        self.recent_unchanged_sigs.clear();
        self.recent_pairs.clear();
    }
}

pub(crate) fn check_task_budget_breach(spec: &TaskSpec, usage: TaskUsageView) -> Option<String> {
    if let Some(cap) = spec.max_tokens {
        if usage.total_tokens >= cap {
            return Some(format!(
                "task token budget exhausted ({} / {} tokens)",
                usage.total_tokens, cap
            ));
        }
    }
    if let Some(cap_usd) = spec.max_cost_usd {
        if usage.estimated_cost_usd >= cap_usd {
            return Some(format!(
                "task cost budget exhausted (${:.4} / ${:.4} USD)",
                usage.estimated_cost_usd, cap_usd
            ));
        }
    }
    None
}

/// How many times a failed completion proof lets the model try `done` again
/// before the task is ended for review. The first failure is not a retry.
const MAX_DONE_PROOF_RETRIES: u32 = 2;

/// Identical unproductive steps before the loop tells the model to change approach.
const REPEAT_WARN_AFTER: u32 = 3;
/// Identical unproductive steps after which the task fails instead of burning budget.
const REPEAT_FAIL_AFTER: u32 = REPEAT_WARN_AFTER + 1;

fn repeat_signature(decision: &Decision) -> String {
    match serde_json::to_value(decision) {
        Ok(serde_json::Value::Object(mut m)) => {
            m.remove("thought");
            serde_json::Value::Object(m).to_string()
        }
        Ok(v) => v.to_string(),
        Err(_) => decision.kind().to_string(),
    }
}

fn unproductive_outcome(outcome: &str) -> bool {
    let o = outcome.trim();
    let lower = o.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "" | "null" | "undefined" | "[]" | "{}" | "\"\""
    ) || lower.starts_with("err:")
        || lower.starts_with("the expression failed")
        || lower.starts_with("could not")
        || lower.contains(" refused")
        || lower.contains("is not a valid ref")
        || lower.contains("stale")
}

fn is_pure_read(decision: &Decision) -> bool {
    matches!(decision, Decision::Extract { .. } | Decision::Read { .. })
}

#[derive(Default)]
struct RepeatGuard {
    signature: String,
    outcome: String,
    count: u32,
}

impl RepeatGuard {
    fn observe(&mut self, decision: &Decision, outcome: &str) -> u32 {
        if !unproductive_outcome(outcome) && !is_pure_read(decision) {
            *self = Self::default();
            return 0;
        }
        let sig = repeat_signature(decision);
        if self.count > 0 && sig == self.signature && outcome.trim() == self.outcome {
            self.count += 1;
        } else {
            self.signature = sig;
            self.outcome = outcome.trim().to_string();
            self.count = 1;
        }
        self.count
    }
}

const OBSERVE_ATTEMPTS: u32 = 3;
const OBSERVE_RETRY_DELAY: Duration = Duration::from_millis(180);

async fn observe_with_retry(
    driver: &impl PageDriver,
    shared: &TaskShared,
) -> Result<(PageSnapshot, RefTable), String> {
    let mut last = String::new();
    for attempt in 0..OBSERVE_ATTEMPTS {
        if attempt > 0 {
            if shared.is_cancelled() {
                break;
            }
            tokio::time::sleep(OBSERVE_RETRY_DELAY).await;
        }
        match driver.observe().await {
            Ok(observed) => return Ok(observed),
            Err(e) => last = e,
        }
    }
    Err(last)
}

#[allow(dead_code)]
pub(crate) async fn drive_to_completion<D: Decider>(
    driver: &impl PageDriver,
    decider: &mut D,
    spec: &TaskSpec,
    shared: &TaskShared,
) -> Terminal {
    drive_to_completion_with_usage(driver, decider, spec, shared, None, None).await
}

async fn drive_to_completion_with_usage<D: Decider>(
    driver: &impl PageDriver,
    decider: &mut D,
    spec: &TaskSpec,
    shared: &TaskShared,
    runner_usage: Option<&RunnerUsageAtomics>,
    artifacts: Option<&std::path::Path>,
) -> Terminal {
    if let Some(spec_max) = spec.max_steps {
        shared.inner.lock().await.max_steps = spec_max;
    }
    // The starting url is step 0 and counts against the budget, so a task
    // records at most `max_steps` steps in all. The model still always gets
    // at least one decision.
    let compute_last_index = |budget: u32| -> u32 {
        if spec.url.is_some() {
            budget.saturating_sub(1).max(1)
        } else {
            budget
        }
    };

    if let Some(url) = &spec.url {
        if shared.is_cancelled() {
            shared
                .finish(TaskState::Cancelled, Some("cancelled".into()))
                .await;
            return Terminal::Cancelled;
        }
        let nav_started = Instant::now();
        let start_nav = Decision::Navigate {
            url: url.clone(),
            thought: Some("the starting url".into()),
        };
        shared.emit_step_started(0, start_nav.brief_label()).await;
        let outcome = match driver.navigate(url).await {
            Ok(_) => format!("navigated to {url}"),
            Err(e) => format!("could not navigate to {url}: {}", driver.scrub(&e)),
        };
        let outcome = driver.scrub(&outcome);
        shared
            .record(
                StepRecord::new(0, start_nav, outcome)
                    .with_page(None)
                    .with_elapsed(nav_started.elapsed().as_millis() as u64),
            )
            .await;
    }

    let mut index: u32 = 1;
    let mut vision_clip_pending = spec.vision_clip;
    let mut verify_on_resume_from_url: Option<String> = None;
    let mut cached_memory_origin: Option<Option<String>> = None;
    let mut cached_memory_banner: Option<String> = None;
    let mut cached_skills_origin: Option<Option<String>> = None;
    let mut cached_skills_banner: Option<String> = None;
    let mut stall_tracker = StallTracker::default();
    let mut failed_done_attempts: u32 = 0;
    let mut self_critique_retries: u32 = 0;
    let mut repeats = RepeatGuard::default();
    let cached_autofill_banner: Option<String> = if let Some(ref svc) = shared.service {
        svc.list_autofill_presets(None)
            .await
            .ok()
            .and_then(|presets| {
                let applicable: Vec<_> = presets
                    .into_iter()
                    .filter(|p| p.profile_id.is_none() || p.profile_id == Some(shared.profile_id))
                    .take(12)
                    .collect();
                if applicable.is_empty() {
                    return None;
                }
                let mut banner = String::from(
                    "AVAILABLE ENCRYPTED AUTOFILL PRESETS (use request_autofill with preset_alias; never invent raw secrets):\n",
                );
                for p in &applicable {
                    let summary = p
                        .metadata
                        .masked_summary
                        .as_deref()
                        .unwrap_or(p.label.as_str());
                    banner.push_str(&format!(
                        "  - alias={:?} handle={} kind={} label={:?} summary={:?}\n",
                        p.alias,
                        p.handle,
                        p.kind.as_str(),
                        p.label,
                        summary
                    ));
                }
                Some(banner)
            })
    } else {
        None
    };
    let task_mentions_autofill = {
        let lower = spec.task.to_ascii_lowercase();
        [
            "card", "pay", "checkout", "deposit", "billing", "address", "autofill", "preset",
            "fill",
        ]
        .iter()
        .any(|kw| lower.contains(kw))
    };

    // Initialize or restore long-horizon DAG + Task Ledger checkpoint (Pillars 2 & 7).
    let mut task_checkpoint = if let Some(ref svc) = shared.service {
        let lookup_id = spec.resume_checkpoint_task_id.as_deref().unwrap_or("");
        let mut cp = if !lookup_id.is_empty() {
            if let Ok(Some(mut restored)) = svc.get_task_checkpoint(lookup_id).await {
                restored.task_id = shared.id.to_string();
                restored.resumable = true;
                let _ = svc.upsert_task_checkpoint(&restored).await;
                restored
            } else {
                crate::cognitive::load_or_init_checkpoint(
                    svc,
                    &shared.id.to_string(),
                    shared.profile_id,
                    &spec.task,
                    spec.url.as_deref(),
                    None,
                    Vec::new(),
                )
                .await
            }
        } else {
            crate::cognitive::load_or_init_checkpoint(
                svc,
                &shared.id.to_string(),
                shared.profile_id,
                &spec.task,
                spec.url.as_deref(),
                None,
                Vec::new(),
            )
            .await
        };
        cp.task_id = shared.id.to_string();
        cp
    } else {
        let plan_dag = hollow_store::build_initial_plan_dag(&spec.task);
        let ledger = hollow_store::sync_ledger_from_dag(&plan_dag, &[], None);
        hollow_store::StoredTaskCheckpoint {
            task_id: shared.id.to_string(),
            profile_id: shared.profile_id,
            goal: spec.task.clone(),
            current_url: spec.url.clone(),
            step_cursor: 0,
            model_id: None,
            plan_dag,
            plan_deltas: Vec::new(),
            ledger,
            matched_skill_ids: Vec::new(),
            resumable: true,
            updated_at: hollow_store::now_rfc3339(),
        }
    };
    {
        let mut inner = shared.inner.lock().await;
        inner.plan_dag = task_checkpoint.plan_dag.clone();
        inner.ledger = Some(task_checkpoint.ledger.clone());
    }
    loop {
        apply_pending_commands(shared).await;
        let mut max_steps = shared.max_steps().await;
        let mut last_index = compute_last_index(max_steps);
        if shared.is_cancelled() {
            driver
                .notify_task_status(
                    &shared.id,
                    TaskState::Cancelled,
                    index,
                    max_steps,
                    "Cancelled",
                    None,
                )
                .await;
            shared
                .finish(TaskState::Cancelled, Some("cancelled".into()))
                .await;
            return Terminal::Cancelled;
        }
        if let Some(yield_reason) = shared.take_yield_reason().await {
            let prev_url = shared
                .inner
                .lock()
                .await
                .last_origin
                .clone()
                .unwrap_or_default();
            driver
                .notify_task_status(
                    &shared.id,
                    TaskState::AwaitingHuman,
                    index,
                    max_steps,
                    "Yielded to you",
                    Some(("copilot_yield", &yield_reason)),
                )
                .await;
            if let Some(term) = wait_at_human_gate_inner(
                shared,
                spec,
                "copilot_yield".into(),
                yield_reason,
                prev_url.clone(),
                true,
            )
            .await
            {
                return term;
            }
            verify_on_resume_from_url = Some(prev_url);
            stall_tracker.reset();
            continue;
        }
        if let Some(budget_reason) = check_task_budget_breach(spec, shared.usage_snapshot().await) {
            driver
                .notify_task_status(
                    &shared.id,
                    TaskState::Failed,
                    index,
                    max_steps,
                    &budget_reason,
                    None,
                )
                .await;
            shared
                .finish_with_kind(
                    TaskState::Failed,
                    Some(budget_reason),
                    Some("budget_exhausted"),
                )
                .await;
            return Terminal::Failed(String::new());
        }
        if index > last_index {
            let (ws_snap, last_url, outcomes): (Option<TaskWorkspaceView>, Option<String>, Vec<String>) = {
                let inner = shared.inner.lock().await;
                let url = task_checkpoint.current_url.clone();
                let outs = inner.steps.iter().map(|s| s.outcome.clone()).collect();
                (inner.workspace.clone(), url, outs)
            };
            let partial = crate::cognitive::synthesize_budget_exhausted_summary(
                max_steps,
                &spec.task,
                last_url.as_deref(),
                ws_snap.as_ref(),
                &outcomes,
            );
            let reason = format!(
                "the step budget of {max_steps} was exhausted before the task completed\n\n{partial}"
            );
            driver
                .notify_task_status(
                    &shared.id,
                    TaskState::Failed,
                    index,
                    max_steps,
                    &reason,
                    None,
                )
                .await;
            shared
                .finish_with_kind(TaskState::Failed, Some(reason), Some("budget_exhausted"))
                .await;
            return Terminal::Failed(String::new());
        }
        if let Some(term) = wait_if_paused(shared, spec).await {
            return term;
        }
        max_steps = shared.max_steps().await;
        let _ = compute_last_index(max_steps);
        last_index = compute_last_index(max_steps);

        {
            let mut inner = shared.inner.lock().await;
            inner.phase = Some("reading".into());
        }

        let step_started_at = Instant::now();
        let (mut page, refs) = match observe_with_retry(driver, shared).await {
            Ok(p) => p,
            Err(e) => {
                let reason = format!("could not observe the page: {}", driver.scrub(&e));
                driver
                    .notify_task_status(
                        &shared.id,
                        TaskState::Failed,
                        index,
                        max_steps,
                        &reason,
                        None,
                    )
                    .await;
                shared
                    .finish_with_kind(TaskState::Failed, Some(reason), Some("browser_error"))
                    .await;
                return Terminal::Failed(String::new());
            }
        };

        // Post-Fill Redaction Shield: scrub any blind-filled secrets (PAN, CVV,
        // personal/entity values) from page text and input echoes BEFORE the LLM sees them.
        if let Some(ref af) = shared.autofill {
            af.shield().scrub_snapshot(&shared.profile_id, &mut page);
        }

        let page_fp = page_dom_fingerprint(&page);
        let stall_banner = stall_tracker.observe_and_diagnose(page_fp);

        let current_origin = crate::vault::normalize_origin_from_url(&page.url);
        if let Some(ref orig) = current_origin {
            shared.inner.lock().await.last_origin = Some(orig.clone());
        }

        let mut step_banners: Vec<String> = Vec::new();

        // Hot-path Continuous Learning Memory Recall (origin-cached across consecutive same-origin steps)
        if let (Some(ref svc), Some(ref mc)) = (&shared.service, &shared.memory_coord) {
            if mc.is_auto_recall_enabled() {
                if cached_memory_origin.as_ref() != Some(&current_origin) {
                    cached_memory_origin = Some(current_origin.clone());
                    cached_memory_banner = None;
                    let acct = mc.active_account_id();
                    if let Ok(recalled) = svc
                        .recall_agent_memories_for_step(
                            &acct,
                            &shared.profile_id,
                            current_origin.as_deref(),
                            &spec.task,
                            5,
                        )
                        .await
                    {
                        if !recalled.is_empty() {
                            let mut newly_seen_ids = Vec::new();
                            {
                                let mut inner = shared.inner.lock().await;
                                for m in &recalled {
                                    if !inner.recalled_memory_ids.contains(&m.id) {
                                        inner.recalled_memory_ids.push(m.id.clone());
                                        inner.recalled_memories.push(m.title.clone());
                                        newly_seen_ids.push(m.id.clone());
                                    }
                                }
                            }
                            if !newly_seen_ids.is_empty() {
                                let _ = svc.mark_agent_memories_recalled(&newly_seen_ids).await;
                            }
                            cached_memory_banner = Some(
                                crate::agent_memory::AgentMemoryCoordinator::format_recalled_prompt_banner(
                                    &acct, &recalled,
                                ),
                            );
                        }
                    }
                }
                if let Some(ref banner) = cached_memory_banner {
                    step_banners.push(banner.clone());
                }
            }
        }

        // Pillar 4: Check Procedural Skill Library before reasoning from scratch.
        if let Some(ref svc) = shared.service {
            if cached_skills_origin.as_ref() != Some(&current_origin) {
                cached_skills_origin = Some(current_origin.clone());
                cached_skills_banner = None;
                if let Ok(matched) = svc
                    .match_agent_skills(current_origin.as_deref(), &spec.task, 3)
                    .await
                {
                    if !matched.is_empty() {
                        {
                            let mut inner = shared.inner.lock().await;
                            for s in &matched {
                                if !inner.matched_skills.contains(&s.id) {
                                    inner.matched_skills.push(s.id.clone());
                                }
                                if !task_checkpoint.matched_skill_ids.contains(&s.id) {
                                    task_checkpoint.matched_skill_ids.push(s.id.clone());
                                }
                            }
                        }
                        let banner = crate::cognitive::format_matched_skills_banner(&matched);
                        if !banner.is_empty() {
                            cached_skills_banner = Some(banner);
                        }
                    }
                }
            }
            if let Some(ref sb) = cached_skills_banner {
                step_banners.push(sb.clone());
            }
        }

        if index == last_index && max_steps >= 3 {
            step_banners.push(
                "FINAL STEP REACHED: This is your last allowed step. Synthesize all verified findings gathered so far into a complete, coherent `done.result` that thoroughly answers the original goal (or emit `fail` only if an essential step remains unverified)."
                    .into(),
            );
        }

        // Pillars 2 & 7: Inject live Subtask DAG, Task Ledger, and active PlanDelta banner.
        let dag_banner = crate::cognitive::format_dag_and_ledger_banner(
            &task_checkpoint.plan_dag,
            &task_checkpoint.ledger,
            task_checkpoint.plan_deltas.last(),
        );
        if !dag_banner.is_empty() && shared.service.is_some() {
            step_banners.push(dag_banner);
        }

        if let Some(prev_gate_url) = verify_on_resume_from_url.take() {
            let mut resume_banner = format!(
                "VERIFY-ON-RESUME: re-observed fresh DOM at {:?} (prior={:?}). Earlier RefTable discarded.",
                page.url, prev_gate_url
            );
            if !spec.proofs.is_empty() {
                let proof_snap = driver.evaluate_proofs(&page, &spec.proofs, None).await;
                let passed = proof_snap.iter().filter(|p| p.passed).count();
                resume_banner.push_str(&format!(
                    " Proofs currently satisfied: {}/{}.",
                    passed,
                    proof_snap.len()
                ));
            }
            step_banners.push(resume_banner);
        }

        // Non-bypass challenge guard: immediately pause for direct human review!
        if let Some((gate_kind, gate_reason)) = crate::proofs::detect_challenge_gate(&page) {
            let gate_url = page.url.clone();
            driver
                .notify_task_status(
                    &shared.id,
                    TaskState::AwaitingHuman,
                    index,
                    max_steps,
                    "Human verification required",
                    Some((&gate_kind, &gate_reason)),
                )
                .await;
            if let Some(term) =
                wait_at_human_gate(shared, spec, gate_kind, gate_reason, gate_url.clone()).await
            {
                return term;
            }
            verify_on_resume_from_url = Some(gate_url);
            stall_tracker.reset();
            continue;
        }

        if let Some(note) = shared.inner.lock().await.operator_note.take() {
            step_banners.push(format!("OPERATOR RESUME NOTE: {}", driver.scrub(&note)));
        }

        let nudges = shared.take_nudges().await;
        if !nudges.is_empty() {
            let joined = nudges.join(" | ");
            step_banners.push(format!("LIVE OPERATOR NUDGE: {}", driver.scrub(&joined)));
        }

        if let Some(ref stall_msg) = stall_banner {
            step_banners.push(stall_msg.clone());
        }

        // Blind-handle discovery: cached once per task and injected when form fields exist
        // or the task mentions checkout/payment/autofill, avoiding per-step SQLite reads and prompt bloat.
        if let Some(ref af_banner) = cached_autofill_banner {
            let page_has_inputs = page.elements.iter().any(|e| {
                matches!(e.tag.as_str(), "input" | "textarea" | "select")
                    || matches!(
                        e.role.as_str(),
                        "textbox" | "combobox" | "searchbox" | "spinbutton"
                    )
            });
            if page_has_inputs || task_mentions_autofill {
                step_banners.push(af_banner.clone());
            }
        }

        if decider.supports_step_banners() {
            decider.set_step_banners(step_banners);
        } else if !step_banners.is_empty() {
            page.text = format!("{}\n{}", step_banners.join("\n"), page.text);
        }

        let mut step_screenshot: Option<String> = None;
        if let Some(clip) = vision_clip_pending.take() {
            if let Some(data_url) = driver.capture_vision_clip(clip).await {
                decider.set_step_image(data_url.clone());
                step_screenshot = Some(data_url);
            }
        } else if decider.is_vision_enabled() || stall_banner.is_some() {
            let captured_url = if let Some(jpeg_bytes) = driver.capture_safe_jpeg().await {
                if let Some(root) = artifacts {
                    if let Some(name) =
                        write_artifact(&artifact_dir(root, &shared.id), "live.jpg", &jpeg_bytes)
                    {
                        shared.inner.lock().await.live_screenshot = Some(name);
                    }
                }
                Some(format!(
                    "data:image/jpeg;base64,{}",
                    encode_base64(&jpeg_bytes)
                ))
            } else if !driver.has_native_safe_jpeg() {
                driver.capture_step_thumbnail().await
            } else {
                None
            };
            if let Some(data_url) = captured_url {
                if decider.is_vision_enabled() {
                    decider.set_step_image(data_url.clone());
                }
                step_screenshot = Some(data_url);
            }
        } else if index == 1 {
            if let Some(root) = artifacts {
                if let Some(jpeg_bytes) = driver.capture_safe_jpeg().await {
                    if let Some(name) =
                        write_artifact(&artifact_dir(root, &shared.id), "live.jpg", &jpeg_bytes)
                    {
                        shared.inner.lock().await.live_screenshot = Some(name);
                    }
                }
            }
        }

        let history = {
            let inner = shared.inner.lock().await;
            inner.steps.clone()
        };
        {
            let mut inner = shared.inner.lock().await;
            inner.phase = Some("thinking".into());
        }
        let decision = match decider.next_action(&page, &history).await {
            Ok(d) => scrub_decision(driver, &d),
            Err(e) => {
                let e = driver.scrub(&e);
                if let Some(u) = decider.take_last_usage() {
                    let cost = decider
                        .estimate_cost_usd(u.prompt_tokens as u64, u.completion_tokens as u64);
                    shared.add_usage(u, cost).await;
                    if let Some(ru) = runner_usage {
                        ru.record_step(u, cost);
                    }
                }
                driver
                    .notify_task_status(&shared.id, TaskState::Failed, index, max_steps, &e, None)
                    .await;
                shared
                    .finish_with_kind(TaskState::Failed, Some(e.clone()), Some("provider_error"))
                    .await;
                return Terminal::Failed(e);
            }
        };

        let decision_meta = decider.take_last_decision_meta();
        let step_usage = decider.take_last_usage();
        if let Some(u) = step_usage {
            let cost =
                decider.estimate_cost_usd(u.prompt_tokens as u64, u.completion_tokens as u64);
            shared.add_usage(u, cost).await;
            if let Some(ru) = runner_usage {
                ru.record_step(u, cost);
            }
        }
        if let Some(prompt) = decider.last_prompt() {
            let text = driver.scrub(prompt);
            shared.inner.lock().await.last_prompt = Some(text.clone());
            if let Some(root) = artifacts {
                let dir = artifact_dir(root, &shared.id);
                let _ = write_artifact(&dir, &format!("prompt-{index}.txt"), text.as_bytes());
            }
        }

        if shared.is_cancelled() {
            driver
                .notify_task_status(
                    &shared.id,
                    TaskState::Cancelled,
                    index,
                    max_steps,
                    "Cancelled",
                    None,
                )
                .await;
            shared
                .finish(TaskState::Cancelled, Some("cancelled".into()))
                .await;
            return Terminal::Cancelled;
        }
        if let Some(term) = wait_if_paused(shared, spec).await {
            return term;
        }
        max_steps = shared.max_steps().await;
        let _ = compute_last_index(max_steps);
        last_index = compute_last_index(max_steps);
        if let Some(yield_reason) = shared.take_yield_reason().await {
            let gate_url = page.url.clone();
            driver
                .notify_task_status(
                    &shared.id,
                    TaskState::AwaitingHuman,
                    index,
                    max_steps,
                    "Yielded to you",
                    Some(("copilot_yield", &yield_reason)),
                )
                .await;
            if let Some(term) = wait_at_human_gate_inner(
                shared,
                spec,
                "copilot_yield".into(),
                yield_reason,
                gate_url.clone(),
                true,
            )
            .await
            {
                return term;
            }
            verify_on_resume_from_url = Some(gate_url);
            stall_tracker.reset();
            continue;
        }

        let start_host = shared.inner.lock().await.start_host.clone();
        let auto_approve = shared.is_auto_approve().await;
        let risk = crate::workflow::classify_risk(&decision, Some(&page), start_host.as_deref());
        let guardrail_requires = if auto_approve {
            crate::workflow::TaskGuardrails::none().requires(risk)
        } else {
            spec.guardrails.requires(risk)
        };
        if guardrail_requires {
            let label = driver.scrub(&crate::workflow::plain_label(&decision, Some(&page)));
            let approval = crate::workflow::PendingApproval {
                risk,
                label: label.clone(),
                url: driver.scrub(&page.url),
            };
            {
                let mut inner = shared.inner.lock().await;
                inner.pending_approval = Some(approval);
                inner.approval_resolution = None;
            }
            let gate_kind = risk.gate_kind();
            let gate_msg = format!("Approve this action: {label}");
            driver
                .notify_task_status(
                    &shared.id,
                    TaskState::AwaitingHuman,
                    index,
                    max_steps,
                    &gate_msg,
                    Some((&gate_kind, &gate_msg)),
                )
                .await;
            if let Some(term) =
                wait_at_human_gate(shared, spec, gate_kind, gate_msg, page.url.clone()).await
            {
                return term;
            }
            let resolution = shared.inner.lock().await.approval_resolution.clone();
            if resolution.as_deref() == Some("skip") {
                shared
                    .record(
                        StepRecord::new(index, decision, format!("operator skipped: {label}"))
                            .with_page(Some(&page))
                            .with_elapsed(step_started_at.elapsed().as_millis() as u64)
                            .with_usage(step_usage)
                            .with_screenshot_data_url(step_screenshot),
                    )
                    .await;
                index += 1;
                continue;
            }
        }

        {
            let mut inner = shared.inner.lock().await;
            inner.phase = Some("acting".into());
        }

        if let Decision::RequestHuman {
            ref kind,
            ref reason,
        } = decision
        {
            let gate_url = page.url.clone();
            shared
                .record(
                    StepRecord::new(
                        index,
                        decision.clone(),
                        format!("paused awaiting human ({kind}): {reason}"),
                    )
                    .with_page(Some(&page))
                    .with_elapsed(step_started_at.elapsed().as_millis() as u64)
                    .with_usage(step_usage)
                    .with_screenshot_data_url(step_screenshot),
                )
                .await;
            driver
                .notify_task_status(
                    &shared.id,
                    TaskState::AwaitingHuman,
                    index,
                    max_steps,
                    reason,
                    Some((kind, reason)),
                )
                .await;
            if let Some(term) =
                wait_at_human_gate(shared, spec, kind.clone(), reason.clone(), gate_url.clone())
                    .await
            {
                return term;
            }
            verify_on_resume_from_url = Some(gate_url);
            stall_tracker.reset();
            index += 1;
            continue;
        }

        if let Decision::RequestAutofill {
            ref preset_alias,
            ref fields,
            ref visible_total,
            ref currency,
            ..
        } = decision
        {
            let gate_url = page.url.clone();
            let req_origin = current_origin.clone().unwrap_or_else(|| gate_url.clone());
            let (outcome, gate_reason) = if let Some(ref af) = shared.autofill {
                match af
                    .request_approval(crate::autofill::RequestFillApprovalBody {
                        preset_alias: preset_alias.clone(),
                        origin: req_origin.clone(),
                        profile_id: Some(shared.profile_id),
                        task_id: Some(shared.id.to_string()),
                        form_action: None,
                        frame_origin: None,
                        visible_total: visible_total.clone(),
                        currency: currency.clone(),
                        fields: fields.clone(),
                    })
                    .await
                {
                    Ok(pending) => (
                        format!(
                            "requested human fill approval {} for {} on {}",
                            pending.id, pending.preset_label, pending.origin
                        ),
                        format!(
                            "Approve encrypted fill [{}] for {} ({}) — Hollow fills only and never submits automatically.",
                            pending.id,
                            pending.preset_label,
                            pending.approval_target_summary()
                        ),
                    ),
                    Err(e) => (
                        format!("autofill request rejected: {e}"),
                        format!("Autofill preset {preset_alias:?} could not be staged: {e}"),
                    ),
                }
            } else {
                (
                    format!("requested human fill approval for {preset_alias:?}"),
                    format!(
                        "Approve encrypted fill for {preset_alias:?} on {req_origin} — Hollow fills only and never submits automatically."
                    ),
                )
            };
            shared
                .record(
                    StepRecord::new(index, decision.clone(), outcome)
                        .with_page(Some(&page))
                        .with_elapsed(step_started_at.elapsed().as_millis() as u64)
                        .with_usage(step_usage)
                        .with_screenshot_data_url(step_screenshot),
                )
                .await;
            driver
                .notify_task_status(
                    &shared.id,
                    TaskState::AwaitingHuman,
                    index,
                    max_steps,
                    &gate_reason,
                    Some(("autofill_approval", &gate_reason)),
                )
                .await;
            if let Some(term) = wait_at_human_gate(
                shared,
                spec,
                "autofill_approval".into(),
                gate_reason,
                gate_url.clone(),
            )
            .await
            {
                return term;
            }
            verify_on_resume_from_url = Some(gate_url);
            stall_tracker.reset();
            index += 1;
            continue;
        }

        // Hard Post-Card Non-Submit Click Freeze: once a Saved Card has been filled on
        // this origin, structurally block clicks/Enter so the agent can NEVER submit an order.
        if matches!(decision, Decision::Click { .. } | Decision::Press { .. }) {
            if let Some(freeze_reason) = shared.autofill.as_ref().and_then(|af| {
                af.shield()
                    .post_card_freeze_reason(&shared.profile_id, &page.url)
            }) {
                let gate_url = page.url.clone();
                shared
                    .record(
                        StepRecord::new(
                            index,
                            decision.clone(),
                            format!("blocked by post-card non-submit freeze: {freeze_reason}"),
                        )
                        .with_page(Some(&page))
                        .with_elapsed(step_started_at.elapsed().as_millis() as u64)
                        .with_usage(step_usage)
                        .with_screenshot_data_url(step_screenshot),
                    )
                    .await;
                driver
                    .notify_task_status(
                        &shared.id,
                        TaskState::AwaitingHuman,
                        index,
                        max_steps,
                        &freeze_reason,
                        Some(("post_card_non_submit_boundary", &freeze_reason)),
                    )
                    .await;
                if let Some(term) = wait_at_human_gate(
                    shared,
                    spec,
                    "post_card_non_submit_boundary".into(),
                    freeze_reason,
                    gate_url.clone(),
                )
                .await
                {
                    return term;
                }
                verify_on_resume_from_url = Some(gate_url);
                stall_tracker.reset();
                index += 1;
                continue;
            }
        }

        if let Decision::UpdateWorkspace {
            ref milestones,
            ref entities,
            ..
        } = decision
        {
            let (done_cnt, total_cnt, verified_cnt) =
                shared.update_workspace(&page, milestones, entities).await;
            driver
                .notify_workspace(&shared.task, done_cnt, total_cnt)
                .await;
            shared
                .record(
                    StepRecord::new(
                        index,
                        decision.clone(),
                        format!(
                            "updated workspace ({done_cnt}/{total_cnt} milestones, {verified_cnt}/{} provenance-verified entities)",
                            entities.len()
                        ),
                    )
                    .with_page(Some(&page))
                    .with_elapsed(step_started_at.elapsed().as_millis() as u64)
                    .with_usage(step_usage)
                    .with_screenshot_data_url(step_screenshot),
                )
                .await;
            index += 1;
            continue;
        }

        let recorded_action = scrub_decision(
            driver,
            &redact_legacy_credentials(&decision, &spec.credentials),
        );
        let taint_active = driver.is_secret_tainted().await;
        let sink_risk = classify_sink_risk(&decision, &page, taint_active);
        let origin_trust_tier = match (&shared.service, &current_origin) {
            (Some(svc), Some(orig)) => svc
                .get_origin_trust(&shared.profile_id, orig)
                .await
                .ok()
                .flatten()
                .map(|r| r.trust_tier)
                .unwrap_or(hollow_store::OriginAutonomyTier::Stage),
            _ => hollow_store::OriginAutonomyTier::Stage,
        };
        let auto_approve_now = shared.is_auto_approve().await;
        let effective_require_approval = !auto_approve_now && spec.require_action_approval;
        let confidence_escalation = if auto_approve_now && !taint_active {
            None
        } else {
            crate::cognitive::evaluate_confidence_escalation(
                &decision,
                sink_risk,
                decision_meta.as_ref(),
                origin_trust_tier,
                taint_active,
                effective_require_approval,
            )
        };
        let needs_high_stakes_gate = sink_risk == SinkRiskTier::HighStakesCommit
            && (taint_active
                || (!auto_approve_now
                    && (spec.require_action_approval
                        || (shared.service.is_some()
                            && origin_trust_tier == hollow_store::OriginAutonomyTier::Confirm))));
        let needs_action_approval = (effective_require_approval && decision.is_mutating())
            || needs_high_stakes_gate
            || confidence_escalation.is_some();
        driver
            .preview_decision(
                &refs,
                &shared.id,
                index,
                max_steps,
                &recorded_action,
                needs_action_approval,
            )
            .await;

        if needs_action_approval {
            let (gate_kind, approval_reason) = if let Some((ck, cr)) = confidence_escalation {
                (ck, driver.scrub(&cr))
            } else if needs_high_stakes_gate {
                (
                    "high_stakes_commit".to_string(),
                    format!(
                        "Confirm high-stakes action on {}: {}",
                        current_origin.as_deref().unwrap_or("this site"),
                        recorded_action.brief_label()
                    ),
                )
            } else {
                (
                    "action_approval".to_string(),
                    format!("Approve browser action: {}", recorded_action.brief_label()),
                )
            };
            if let Some(term) =
                wait_at_human_gate(shared, spec, gate_kind, approval_reason, page.url.clone()).await
            {
                return term;
            }
        }

        shared
            .emit_step_started(index, recorded_action.brief_label())
            .await;
        if decision.is_mutating() {
            shared
                .log_intent(index, &recorded_action, Some(&page.url))
                .await;
        }

        stall_tracker.record_action(page_fp, &decision);
        let outcome = driver.scrub(&execute(driver, &refs, &decision, spec.closure_tier).await);
        let elapsed_ms = step_started_at.elapsed().as_millis() as u64;
        let mut step_shot = None;
        // Single post-action JPEG capture reused across `step-{index}.jpg`, `live.jpg`,
        // and the inline `step_screenshot` data URL (replacing 3 separate CDP captures).
        let is_non_visual_terminal =
            matches!(decision, Decision::Done { .. } | Decision::Fail { .. });
        if !is_non_visual_terminal || step_screenshot.is_none() || artifacts.is_some() {
            if let Some(jpeg_bytes) = driver.capture_safe_jpeg().await {
                if let Some(root) = artifacts {
                    let dir = artifact_dir(root, &shared.id);
                    if let Some(name) =
                        write_artifact(&dir, &format!("step-{index}.jpg"), &jpeg_bytes)
                    {
                        step_shot = Some(name);
                    }
                    if let Some(live) = write_artifact(&dir, "live.jpg", &jpeg_bytes) {
                        shared.inner.lock().await.live_screenshot = Some(live);
                    }
                }
                if step_screenshot.is_none() {
                    step_screenshot = Some(format!(
                        "data:image/jpeg;base64,{}",
                        encode_base64(&jpeg_bytes)
                    ));
                }
            } else if step_screenshot.is_none() && !driver.has_native_safe_jpeg() {
                step_screenshot = driver.capture_step_thumbnail().await;
            }
        }

        match decision {
            Decision::Done { result } => {
                if !spec.proofs.is_empty() {
                    shared
                        .set_state(TaskState::Verifying, "task_verifying", None)
                        .await;
                    let proof_results = driver
                        .evaluate_proofs(&page, &spec.proofs, Some(&result))
                        .await;
                    let failed: Vec<String> = proof_results
                        .iter()
                        .filter(|p| !p.passed)
                        .map(|p| p.detail.clone())
                        .collect();
                    shared.record_proof_results(proof_results).await;

                    if !failed.is_empty() {
                        let fail_msg = format!("completion proof failed: {}", failed.join("; "));
                        shared
                            .record(
                                StepRecord::new(index, recorded_action, fail_msg.clone())
                                    .with_page(Some(&page))
                                    .with_shot(step_shot.clone())
                                    .with_elapsed(elapsed_ms)
                                    .with_usage(step_usage)
                                    .with_screenshot_data_url(step_screenshot),
                            )
                            .await;
                        failed_done_attempts += 1;
                        if failed_done_attempts > MAX_DONE_PROOF_RETRIES {
                            let gave_up = format!(
                                "{fail_msg} (gave up after {failed_done_attempts} attempts to finish; needs review)"
                            );
                            driver
                                .notify_task_status(
                                    &shared.id,
                                    TaskState::Failed,
                                    index,
                                    max_steps,
                                    &gave_up,
                                    None,
                                )
                                .await;
                            shared
                                .finish_with_kind(
                                    TaskState::Failed,
                                    Some(gave_up),
                                    Some("proof_failed"),
                                )
                                .await;
                            return Terminal::Failed(String::new());
                        }
                        if index >= last_index {
                            driver
                                .notify_task_status(
                                    &shared.id,
                                    TaskState::Failed,
                                    index,
                                    max_steps,
                                    &fail_msg,
                                    None,
                                )
                                .await;
                            shared
                                .finish_with_kind(
                                    TaskState::Failed,
                                    Some(fail_msg),
                                    Some("proof_failed"),
                                )
                                .await;
                            return Terminal::Failed(String::new());
                        }
                        index += 1;
                        continue;
                    }
                }

                // Pillar 3: Stakes-gated Self-Critique & Verification Loop before finalizing Done!
                // Fast zero-latency structural check runs on every task; second-pass LLM critic
                // runs only on high-stakes, structured-JSON, proof-bound, or Skim completions.
                let expect_json = spec.output_format == crate::workflow::OutputFormat::Json;
                if self_critique_retries == 0 && index < last_index {
                    let mut critique_rejection = crate::cognitive::check_done_answer_quality(
                        &spec.task,
                        &result,
                        expect_json,
                    );
                    if critique_rejection.is_none() {
                        let high_stakes_done = taint_active
                            || expect_json
                            || spec.closure_tier == crate::proofs::ClosureTier::Skim
                            || !spec.proofs.is_empty();
                        if high_stakes_done {
                            if let Some(verdict) = decider
                                .run_self_critique(&spec.task, &result, &page.url, &page.text, true)
                                .await
                            {
                                if let Some(u) = decider.take_last_usage() {
                                    let cost = decider.estimate_cost_usd(
                                        u.prompt_tokens as u64,
                                        u.completion_tokens as u64,
                                    );
                                    shared.add_usage(u, cost).await;
                                    if let Some(ru) = runner_usage {
                                        ru.record_step(u, cost);
                                    }
                                }
                                if !verdict.verified || !verdict.satisfies_goal {
                                    let fix_hint = verdict
                                        .suggested_fix
                                        .as_deref()
                                        .map(|f| format!(" Suggested fix: {f}"))
                                        .unwrap_or_default();
                                    critique_rejection = Some(format!(
                                        "self-critique verification rejected premature done: {}{fix_hint}",
                                        driver.scrub(&verdict.critique)
                                    ));
                                }
                            }
                        }
                    }
                    if let Some(reject_msg) = critique_rejection {
                        self_critique_retries += 1;
                        shared
                            .record(
                                StepRecord::new(index, recorded_action, reject_msg)
                                    .with_page(Some(&page))
                                    .with_shot(step_shot.clone())
                                    .with_elapsed(elapsed_ms)
                                    .with_usage(step_usage)
                                    .with_screenshot_data_url(step_screenshot),
                            )
                            .await;
                        index += 1;
                        continue;
                    }
                }

                if !shared.is_auto_approve().await
                    && spec.closure_tier == crate::proofs::ClosureTier::HumanGate
                    && !shared.inner.lock().await.human_approved_closure
                {
                    let gate_msg = format!("Approve task completion result: {result}");
                    driver
                        .notify_task_status(
                            &shared.id,
                            TaskState::AwaitingHuman,
                            index,
                            max_steps,
                            &gate_msg,
                            Some(("closure_approval", &gate_msg)),
                        )
                        .await;
                    if let Some(term) = wait_at_human_gate(
                        shared,
                        spec,
                        "closure_approval".into(),
                        gate_msg,
                        page.url.clone(),
                    )
                    .await
                    {
                        return term;
                    }
                }

                let ws_snap = { shared.inner.lock().await.workspace.clone() };
                let result = crate::cognitive::polish_and_enrich_task_result(
                    &result,
                    expect_json,
                    ws_snap.as_ref(),
                    Some(page.url.as_str()),
                );

                if spec.output_format == crate::workflow::OutputFormat::Json {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(result.trim()) {
                        shared.inner.lock().await.structured_result = Some(val);
                    }
                }

                shared
                    .record(
                        StepRecord::new(index, recorded_action, outcome.clone())
                            .with_page(Some(&page))
                            .with_shot(step_shot.clone())
                            .with_elapsed(elapsed_ms)
                            .with_usage(step_usage)
                            .with_screenshot_data_url(step_screenshot),
                    )
                    .await;
                let clean_finish = !shared.inner.lock().await.had_friction;
                if clean_finish {
                    if let (Some(ref svc), Some(ref orig)) = (&shared.service, &current_origin) {
                        let _ = svc.record_origin_clean_run(&shared.profile_id, orig).await;
                    }
                }
                crate::cognitive::update_plan_dag_for_step(
                    &mut task_checkpoint.plan_dag,
                    index,
                    &Decision::Done {
                        result: result.clone(),
                    },
                    &outcome,
                    false,
                    None,
                );
                task_checkpoint.step_cursor = index;
                task_checkpoint.current_url = Some(page.url.clone());
                task_checkpoint.resumable = false;
                task_checkpoint.ledger = hollow_store::sync_ledger_from_dag(
                    &task_checkpoint.plan_dag,
                    std::slice::from_ref(&result),
                    None,
                );
                {
                    let mut inner = shared.inner.lock().await;
                    inner.plan_dag = task_checkpoint.plan_dag.clone();
                    inner.ledger = Some(task_checkpoint.ledger.clone());
                }
                if let Some(ref svc) = shared.service {
                    let _ = svc.upsert_task_checkpoint(&task_checkpoint).await;
                }
                driver
                    .notify_task_status(&shared.id, TaskState::Done, index, max_steps, "Done", None)
                    .await;
                shared.finish(TaskState::Done, Some(result)).await;
                return Terminal::Done(String::new());
            }
            Decision::Fail { reason } => {
                shared
                    .record(
                        StepRecord::new(index, recorded_action, outcome.clone())
                            .with_page(Some(&page))
                            .with_shot(step_shot.clone())
                            .with_elapsed(elapsed_ms)
                            .with_usage(step_usage)
                            .with_screenshot_data_url(step_screenshot),
                    )
                    .await;
                driver
                    .notify_task_status(
                        &shared.id,
                        TaskState::Failed,
                        index,
                        max_steps,
                        &reason,
                        None,
                    )
                    .await;
                shared
                    .finish_with_kind(TaskState::Failed, Some(reason), Some("model_refused"))
                    .await;
                return Terminal::Failed(String::new());
            }
            _ => {
                let streak = repeats.observe(&decision, &outcome);
                let kind = decision.kind();
                let shown = if streak >= REPEAT_FAIL_AFTER {
                    format!("{outcome} [repeat guard: stopped after {streak} identical attempts]")
                } else if streak >= REPEAT_WARN_AFTER && !unproductive_outcome(&outcome) {
                    format!(
                        "{outcome} [repeat guard: this exact {kind} has returned this same result \
                         {streak} times in a row. Reading it again will not change it. Use what it \
                         says: if it answers the task, finish with done now; otherwise do something \
                         different. Repeating it once more ends the task.]"
                    )
                } else if streak >= REPEAT_WARN_AFTER {
                    format!(
                        "{outcome} [repeat guard: this exact {kind} has returned the same empty or \
                         error result {streak} times in a row, so it will not work. Do something \
                         different: use another action or arguments, answer from the page text and \
                         elements you can see, or finish with done or fail. Repeating it once more \
                         ends the task.]"
                    )
                } else {
                    outcome.clone()
                };
                shared
                    .record(
                        StepRecord::new(index, recorded_action, shown)
                            .with_page(Some(&page))
                            .with_shot(step_shot.clone())
                            .with_elapsed(elapsed_ms)
                            .with_usage(step_usage)
                            .with_screenshot_data_url(step_screenshot),
                    )
                    .await;
                let had_surprise = unproductive_outcome(&outcome) || stall_banner.is_some();
                if had_surprise {
                    let surprise_desc = stall_banner.as_deref().unwrap_or(&outcome);
                    let _ = crate::cognitive::apply_surprise_plan_delta(
                        &mut task_checkpoint,
                        index,
                        surprise_desc,
                        last_index.saturating_sub(index),
                        sink_risk == SinkRiskTier::HighStakesCommit,
                        &decision,
                        &outcome,
                    );
                } else {
                    crate::cognitive::update_plan_dag_for_step(
                        &mut task_checkpoint.plan_dag,
                        index,
                        &decision,
                        &outcome,
                        false,
                        None,
                    );
                }
                task_checkpoint.step_cursor = index;
                task_checkpoint.current_url = Some(page.url.clone());
                let recent_findings: Vec<String> = {
                    let inner = shared.inner.lock().await;
                    inner
                        .steps
                        .iter()
                        .rev()
                        .take(3)
                        .rev()
                        .map(|s| format!("{}: {}", s.action.brief_label(), s.outcome))
                        .collect()
                };
                task_checkpoint.ledger = hollow_store::sync_ledger_from_dag(
                    &task_checkpoint.plan_dag,
                    &recent_findings,
                    None,
                );
                {
                    let mut inner = shared.inner.lock().await;
                    inner.plan_dag = task_checkpoint.plan_dag.clone();
                    inner.ledger = Some(task_checkpoint.ledger.clone());
                }
                if let Some(ref svc) = shared.service {
                    let _ = svc.upsert_task_checkpoint(&task_checkpoint).await;
                }

                if streak >= REPEAT_FAIL_AFTER {
                    let fail_reason = format!(
                        "stopped by the repeat guard: the same {kind} returned the same result \
                         {streak} times in a row without progress; needs review"
                    );
                    driver
                        .notify_task_status(
                            &shared.id,
                            TaskState::Failed,
                            index,
                            max_steps,
                            &fail_reason,
                            None,
                        )
                        .await;
                    shared
                        .finish_with_kind(
                            TaskState::Failed,
                            Some(fail_reason),
                            Some("model_refused"),
                        )
                        .await;
                    return Terminal::Failed(String::new());
                }
            }
        }
        index += 1;
    }
}

fn scrub_decision(driver: &impl PageDriver, decision: &Decision) -> Decision {
    let Ok(mut v) = serde_json::to_value(decision) else {
        return decision.clone();
    };
    fn walk(v: &mut serde_json::Value, d: &impl PageDriver) {
        match v {
            serde_json::Value::String(s) => *s = d.scrub(s),
            serde_json::Value::Array(a) => a.iter_mut().for_each(|x| walk(x, d)),
            serde_json::Value::Object(m) => m.values_mut().for_each(|x| walk(x, d)),
            _ => {}
        }
    }
    walk(&mut v, driver);
    serde_json::from_value(v).unwrap_or_else(|_| decision.clone())
}

fn redact_legacy_credentials(decision: &Decision, creds: &[SiteCredential]) -> Decision {
    if creds.is_empty() {
        return decision.clone();
    }
    if let Decision::Fill {
        reference,
        value,
        thought,
    } = decision
    {
        if creds
            .iter()
            .any(|c| !c.password.is_empty() && value.contains(&c.password))
        {
            return Decision::Fill {
                reference: reference.clone(),
                value: "<redacted-password>".into(),
                thought: thought.clone(),
            };
        }
    }
    decision.clone()
}

/// Performs one decision and reports what happened, in the model's terms.
async fn execute(
    driver: &impl PageDriver,
    refs: &RefTable,
    decision: &Decision,
    closure_tier: crate::proofs::ClosureTier,
) -> String {
    match decision {
        Decision::Navigate { url, .. } => match driver.navigate(url).await {
            Ok(_) => format!("navigated to {url}"),
            Err(e) => format!("navigation failed: {e}"),
        },
        Decision::Click { reference, .. } => match driver.click(refs, reference).await {
            Ok(_) => format!("clicked {reference}"),
            Err(e) => format!("could not click {reference}: {e}"),
        },
        Decision::Fill {
            reference, value, ..
        } => match driver.fill(refs, reference, value).await {
            Ok(_) => format!("filled {reference}"),
            Err(e) => format!("could not fill {reference}: {e}"),
        },
        Decision::StageFills { fields, .. } => match driver.stage_fills(refs, fields).await {
            Ok(msg) => msg,
            Err(e) => format!("could not stage form diffs: {e}"),
        },
        Decision::Press {
            reference,
            key,
            ctrl,
            alt,
            shift,
            meta,
            ..
        } => {
            let mods = hollow_cdp::Modifiers {
                ctrl: *ctrl,
                alt: *alt,
                shift: *shift,
                meta: *meta,
            };
            match driver.press(refs, reference.as_deref(), key, mods).await {
                Ok(msg) => msg,
                Err(e) => format!("could not press {key}: {e}"),
            }
        }
        Decision::Select {
            reference, option, ..
        } => match driver.select(refs, reference, option).await {
            Ok(msg) => msg,
            Err(e) => format!("could not select {option:?} on {reference}: {e}"),
        },
        Decision::Toggle { reference, .. } => match driver.toggle(refs, reference).await {
            Ok(msg) => msg,
            Err(e) => format!("could not toggle {reference}: {e}"),
        },
        Decision::Hover { reference, .. } => match driver.hover(refs, reference).await {
            Ok(msg) => msg,
            Err(e) => format!("could not hover {reference}: {e}"),
        },
        Decision::Scroll {
            reference,
            dx,
            dy,
            edge,
            ..
        } => match driver
            .scroll(refs, reference.as_deref(), *dx, *dy, edge.as_deref())
            .await
        {
            Ok(msg) => msg,
            Err(e) => format!("could not scroll: {e}"),
        },
        Decision::Wait {
            kind,
            value,
            timeout_ms,
            ..
        } => match driver.wait(kind, value.as_deref(), *timeout_ms).await {
            Ok(msg) => msg,
            Err(e) => format!("wait failed: {e}"),
        },
        Decision::SwitchTab { target_id, .. } => match driver.switch_tab(target_id).await {
            Ok(msg) => msg,
            Err(e) => format!("could not switch tab: {e}"),
        },
        Decision::NewTab { url, .. } => match driver.new_tab(url.as_deref()).await {
            Ok(msg) => msg,
            Err(e) => format!("could not open tab: {e}"),
        },
        Decision::CloseTab { target_id, .. } => match driver.close_tab(target_id).await {
            Ok(msg) => msg,
            Err(e) => format!("could not close tab: {e}"),
        },
        Decision::UploadFile {
            reference, files, ..
        } => match driver.upload_file(refs, reference, files).await {
            Ok(msg) => msg,
            Err(e) => format!("could not upload file: {e}"),
        },
        Decision::HandleDialog {
            accept,
            prompt_text,
            ..
        } => match driver.handle_dialog(*accept, prompt_text.as_deref()).await {
            Ok(msg) => msg,
            Err(e) => format!("could not handle dialog: {e}"),
        },
        Decision::UpdateWorkspace { milestones, .. } => {
            format!("updated workspace ({} milestones)", milestones.len())
        }
        Decision::InvokePlaybook {
            playbook_id,
            params,
            ..
        } => match driver
            .invoke_playbook(playbook_id, params, closure_tier)
            .await
        {
            Ok(msg) => msg,
            Err(e) => format!("could not invoke playbook {playbook_id}: {e}"),
        },
        Decision::Extract { expression, .. } => match driver.extract(expression).await {
            Ok(value) => {
                let shown: String = value.chars().take(EXTRACT_CHARS_FOR_PROMPT).collect();
                if value.chars().count() > EXTRACT_CHARS_FOR_PROMPT {
                    format!("{shown} [value truncated]")
                } else {
                    shown
                }
            }
            Err(e) => format!("the expression failed: {e}"),
        },
        Decision::Read {
            reference, from, ..
        } => match driver
            .read(refs, reference.as_deref(), from.unwrap_or(0))
            .await
        {
            Ok(text) => text,
            Err(e) => format!("could not read: {e}"),
        },
        Decision::Screenshot {
            format, full_page, ..
        } => match driver.screenshot(format, *full_page).await {
            Ok(msg) => msg,
            Err(e) => format!("could not capture screenshot: {e}"),
        },
        Decision::RequestHuman { kind, reason } => {
            format!("paused awaiting human ({kind}): {reason}")
        }
        Decision::RequestAutofill { preset_alias, .. } => {
            format!("paused awaiting autofill approval for {preset_alias:?}")
        }
        Decision::Done { .. } => "task complete".into(),
        Decision::Fail { .. } => "task abandoned".into(),
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod slice2_tests {
    use super::*;

    #[tokio::test]
    async fn resume_only_approves_closure_on_closure_approval_gate_and_mirror_reports_task_max_steps(
    ) {
        let dir = std::env::temp_dir().join(format!("hollow-agent-slice2-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let secrets = Arc::new(hollow_store::SecretBox::new(
            &hollow_store::MasterKey::from_bytes([5u8; 32]),
        ));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        let app = Arc::new(crate::appearance::Appearance::load(&dir));
        let service = Arc::new(Service::new(conn, secrets, app));
        let launcher = Arc::new(Launcher::new(&dir));
        let runner = AgentRunner::new(launcher, service.clone(), &dir);

        let prof = service.create_profile("mirror-prof".into()).await.unwrap();
        let spec = TaskSpec {
            task: "verify custom max steps".into(),
            max_steps: Some(9),
            ..Default::default()
        }
        .normalized()
        .unwrap();

        let shared = Arc::new(TaskShared::with_metadata(
            prof.id,
            None,
            &spec,
            Some(service.clone()),
            Some(runner.memory().clone()),
            None,
        ));
        let tid = shared.id;
        runner.tasks.lock().await.insert(tid, shared.clone());

        let mirror = runner.capture_profile_mirror(&prof.id).await.unwrap();
        assert_eq!(mirror.max_steps, Some(9));

        // 1. Yield / action_approval resume must NOT set human_approved_closure.
        shared
            .enter_human_gate(crate::proofs::HumanGateView {
                kind: "action_approval".into(),
                reason: "approve click".into(),
                observed_url: "https://example.com".into(),
                triggered_at: String::new(),
                lease_expires_at: String::new(),
                timeout_policy: crate::proofs::HumanTimeoutPolicy::DetachKeepBrowser,
            })
            .await;
        runner
            .resume(&tid, ResumeTaskRequest::default())
            .await
            .unwrap();
        assert!(!shared.inner.lock().await.human_approved_closure);

        // 2. closure_approval resume MUST set human_approved_closure = true.
        shared
            .enter_human_gate(crate::proofs::HumanGateView {
                kind: "closure_approval".into(),
                reason: "approve completion".into(),
                observed_url: "https://example.com".into(),
                triggered_at: String::new(),
                lease_expires_at: String::new(),
                timeout_policy: crate::proofs::HumanTimeoutPolicy::DetachKeepBrowser,
            })
            .await;
        runner
            .resume(&tid, ResumeTaskRequest::default())
            .await
            .unwrap();
        assert!(shared.inner.lock().await.human_approved_closure);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn live_set_max_steps_updates_task_view_and_enforces_200_cap() {
        let dir = std::env::temp_dir().join(format!("hollow-agent-steps-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let secrets = Arc::new(hollow_store::SecretBox::new(
            &hollow_store::MasterKey::from_bytes([7u8; 32]),
        ));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        let app = Arc::new(crate::appearance::Appearance::load(&dir));
        let service = Arc::new(Service::new(conn, secrets, app));
        let launcher = Arc::new(Launcher::new(&dir));
        let runner = AgentRunner::new(launcher, service.clone(), &dir);

        let prof = service.create_profile("steps-prof".into()).await.unwrap();
        let spec = TaskSpec {
            task: "long multi-page workflow".into(),
            max_steps: Some(24),
            ..Default::default()
        }
        .normalized()
        .unwrap();

        let shared = Arc::new(TaskShared::with_metadata(
            prof.id,
            None,
            &spec,
            Some(service),
            Some(runner.memory().clone()),
            None,
        ));
        let tid = shared.id;
        runner.tasks.lock().await.insert(tid, shared.clone());

        assert_eq!(runner.get(&tid).await.unwrap().max_steps, 24);
        let updated = runner.set_max_steps(&tid, 120).await.unwrap();
        assert_eq!(updated.max_steps, 120);
        assert_eq!(shared.max_steps().await, 120);

        assert!(runner.set_max_steps(&tid, 0).await.is_err());
        assert!(runner.set_max_steps(&tid, MAX_STEPS_CAP + 1).await.is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
