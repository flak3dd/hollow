//! Canonical task, step, guardrail, and health wire DTOs owned by `harness/`.
//!
//! Preserves wire compatibility on `/tasks*`, `/agent/config*`, `GET /agent/events`,
//! `hollow-mcp`, and `Hollow Carry` companion snapshots after deleting the legacy
//! `agent/` and `workflow.rs` modules.

use crate::sessions::InputRealismMode;
use hollow_core::ProfileId;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

pub const MAX_TASK_BYTES: usize = 4096;
pub const DEFAULT_MAX_STEPS: u32 = 24;
pub const MAX_STEPS_CAP: u32 = 200;

/// Identifies a task run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(transparent)]
pub struct TaskId(#[schemars(with = "String")] Uuid);

impl TaskId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for TaskId {
    fn default() -> Self {
        Self::new()
    }
}

impl From<Uuid> for TaskId {
    fn from(u: Uuid) -> Self {
        Self(u)
    }
}

impl std::fmt::Display for TaskId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Rectangular viewport region selected via `⌘⇧E` Drag-to-Snip.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct VisionClipSpec {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct YieldTaskRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct NudgeTaskRequest {
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ResumeTaskRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operator_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited_plan_steps: Option<Vec<String>>,
}

/// Legacy inline site credential DTO (scrubbed before persistence; prefer `{{secret:alias.field}}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SiteCredential {
    pub origin: String,
    pub username: String,
    #[serde(default)]
    pub password: String,
}

/// Action risk classification for confirmation gates.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ActionRisk {
    #[default]
    None,
    Submit,
    Payment,
    Post,
    LeaveSite,
    Finish,
    SensitiveRead,
}

impl ActionRisk {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Submit => "submit",
            Self::Payment => "payment",
            Self::Post => "post",
            Self::LeaveSite => "leave_site",
            Self::Finish => "finish",
            Self::SensitiveRead => "sensitive_read",
        }
    }
}

fn default_true() -> bool {
    true
}

/// Per-task confirmation guardrails.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TaskGuardrails {
    #[serde(default = "default_true")]
    pub ask_before_submit: bool,
    #[serde(default = "default_true")]
    pub ask_before_payment: bool,
    #[serde(default = "default_true")]
    pub ask_before_post: bool,
    #[serde(default)]
    pub ask_before_leave_site: bool,
    #[serde(default)]
    pub ask_before_finish: bool,
}

impl Default for TaskGuardrails {
    fn default() -> Self {
        Self {
            ask_before_submit: true,
            ask_before_payment: true,
            ask_before_post: true,
            ask_before_leave_site: false,
            ask_before_finish: false,
        }
    }
}

impl TaskGuardrails {
    pub fn none() -> Self {
        Self {
            ask_before_submit: false,
            ask_before_payment: false,
            ask_before_post: false,
            ask_before_leave_site: false,
            ask_before_finish: false,
        }
    }
}

/// Requested output format for task verdicts.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum OutputFormat {
    #[default]
    #[serde(alias = "plain", alias = "markdown")]
    Text,
    Table,
    Json,
}

impl OutputFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Table => "table",
            Self::Json => "json",
        }
    }
}

/// Pending operator confirmation card attached to a paused task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PendingApproval {
    pub risk: ActionRisk,
    pub label: String,
    pub url: String,
}

/// Structured failure classifier for UI remediation banners.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FailureClass {
    AuthOrKey,
    RateLimit,
    ModelUnreachable,
    StepBudget,
    BrowserAttach,
    Other,
}

impl FailureClass {
    pub fn classify(raw: &str) -> Self {
        let lower = raw.to_ascii_lowercase();
        if lower.contains("401") || lower.contains("403") || lower.contains("api key") {
            Self::AuthOrKey
        } else if lower.contains("429") || lower.contains("rate limit") {
            Self::RateLimit
        } else if lower.contains("connection") || lower.contains("unreachable") {
            Self::ModelUnreachable
        } else if lower.contains("ceiling") || lower.contains("max_steps") {
            Self::StepBudget
        } else if lower.contains("browser") || lower.contains("attach") {
            Self::BrowserAttach
        } else {
            Self::Other
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::AuthOrKey => "auth_or_key",
            Self::RateLimit => "rate_limit",
            Self::ModelUnreachable => "model_unreachable",
            Self::StepBudget => "step_budget",
            Self::BrowserAttach => "browser_attach",
            Self::Other => "other",
        }
    }
}

/// Token counts for one step or turn.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct StepTokenUsage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
}

pub type TokenUsage = StepTokenUsage;

/// Recorded step entry surfaced on [`TaskView::steps`].
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StepRecord {
    pub index: u32,
    pub action: serde_json::Value,
    pub outcome: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screenshot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<StepTokenUsage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screenshot_data_url: Option<String>,
}

impl StepRecord {
    pub fn new(index: u32, label: impl Into<String>, outcome: impl Into<String>) -> Self {
        let lbl = label.into();
        Self {
            index,
            action: serde_json::json!({ "action": lbl, "kind": "step", "label": lbl }),
            outcome: outcome.into(),
            label: Some(lbl),
            screenshot: None,
            elapsed_ms: None,
            duration_ms: None,
            usage: None,
            screenshot_data_url: None,
        }
    }

    pub fn with_elapsed(mut self, ms: u64) -> Self {
        self.elapsed_ms = Some(ms);
        self.duration_ms = Some(ms);
        self
    }
}

/// Lifecycle state of a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Queued,
    Launching,
    Running,
    AwaitingHuman,
    Verifying,
    Done,
    Failed,
    Cancelled,
    Detached,
}

impl TaskState {
    pub fn is_live(self) -> bool {
        matches!(
            self,
            Self::Queued | Self::Launching | Self::Running | Self::AwaitingHuman | Self::Verifying
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Launching => "launching",
            Self::Running => "running",
            Self::AwaitingHuman => "awaiting_human",
            Self::Verifying => "verifying",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Detached => "detached",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim() {
            "queued" => Self::Queued,
            "launching" => Self::Launching,
            "running" => Self::Running,
            "awaiting_human" => Self::AwaitingHuman,
            "verifying" => Self::Verifying,
            "done" => Self::Done,
            "cancelled" => Self::Cancelled,
            "detached" => Self::Detached,
            _ => Self::Failed,
        }
    }
}

/// Incremental SSE event streamed over `/tasks/{id}/events` and `/agent/events`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskEvent {
    pub seq: u64,
    pub task_id: TaskId,
    pub kind: String,
    pub state: TaskState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step_index: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub timestamp: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TaskUsageView {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    pub estimated_cost_usd: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RunnerUsageTotals {
    pub total_prompt_tokens: u64,
    pub total_completion_tokens: u64,
    pub total_tokens: u64,
    pub estimated_cost_usd: f64,
    pub completed_tasks: u64,
    pub failed_tasks: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TaskWorkspaceView {
    pub task_id: String,
    pub profile_id: ProfileId,
    pub goal: String,
    #[schemars(with = "Vec<serde_json::Value>")]
    pub milestones: Vec<hollow_store::WorkspaceMilestone>,
    #[schemars(with = "Vec<serde_json::Value>")]
    pub entities: Vec<hollow_store::WorkspaceEntityFact>,
    pub updated_at: String,
}

/// Attaches to the first active page target on `port` with bounded startup grace
/// so newly launched Chromium instances have time to initialize DevTools.
pub async fn attach_active_with_backoff(
    port: u16,
) -> Result<hollow_cdp::PageTarget, hollow_cdp::CdpError> {
    hollow_cdp::attach_first_page(port, std::time::Duration::from_secs(5)).await
}

impl From<hollow_store::StoredTaskWorkspaceRow> for TaskWorkspaceView {
    fn from(r: hollow_store::StoredTaskWorkspaceRow) -> Self {
        Self {
            task_id: r.task_id,
            profile_id: r.profile_id,
            goal: r.goal,
            milestones: r.milestones,
            entities: r.entities,
            updated_at: r.updated_at,
        }
    }
}

/// Request specification for starting a task on a profile.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TaskSpec {
    pub task: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_steps: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cost_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub credentials: Vec<SiteCredential>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
    #[serde(default)]
    pub closure_tier: crate::proofs::ClosureTier,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human_timeout_secs: Option<u64>,
    #[serde(default)]
    pub human_timeout_policy: crate::proofs::HumanTimeoutPolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub navigation_policy: Option<crate::vault::NavigationPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_realism: Option<InputRealismMode>,
    #[serde(default)]
    pub guardrails: TaskGuardrails,
    #[serde(default)]
    pub output_format: OutputFormat,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proofs: Vec<crate::proofs::ProofSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim_schema: Option<serde_json::Value>,
    /// Optional JSON Schema contract validated against the task's final structured JSON output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_schema: Option<serde_json::Value>,
    /// Optional HTTPS (or loopback HTTP) webhook URL notified with the final `TaskView` JSON when the task finishes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webhook_url: Option<String>,
    /// Captures compact viewport JPEG keyframes onto each recorded `StepRecord` for Flight Recorder scrubbing (default `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_flight_frames: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_selector: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_locator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vision_clip: Option<VisionClipSpec>,
    #[serde(default)]
    pub require_action_approval: bool,
    #[serde(default)]
    pub auto_approve: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_tab_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headless: Option<bool>,
}

impl TaskSpec {
    pub fn normalized(&self) -> Result<TaskSpec, AgentError> {
        let task = self.task.trim().to_string();
        if task.is_empty() {
            return Err(AgentError::BadRequest("the task is empty".into()));
        }
        if task.len() > MAX_TASK_BYTES {
            return Err(AgentError::BadRequest(format!(
                "the task is {} bytes, over the {} byte limit",
                task.len(),
                MAX_TASK_BYTES
            )));
        }
        let max_steps = match self.max_steps {
            None | Some(0) => DEFAULT_MAX_STEPS,
            Some(n) if n > MAX_STEPS_CAP => {
                return Err(AgentError::BadRequest(format!(
                    "max_steps is {n}, over the cap of {MAX_STEPS_CAP}"
                )))
            }
            Some(n) => n,
        };
        let explicit_url = self
            .url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .map(str::to_string)
            .or_else(|| extract_url_from_task(&task));
        let idem = self
            .idempotency_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if let Some(ref k) = idem {
            if k.len() > 128 {
                return Err(AgentError::BadRequest(
                    "idempotency_key must be at most 128 bytes".into(),
                ));
            }
        }
        let mut out = self.clone();
        out.task = task;
        out.url = explicit_url;
        out.max_steps = Some(max_steps);
        out.idempotency_key = idem;
        if out.auto_approve {
            out.guardrails = TaskGuardrails::none();
            out.require_action_approval = false;
            out.closure_tier = crate::proofs::ClosureTier::Auto;
        }
        Ok(out)
    }

    pub fn scrubbed_for_storage(&self) -> Self {
        let mut copy = self.clone();
        copy.credentials.clear();
        copy
    }

    pub fn effective_output_schema(&self) -> Option<&serde_json::Value> {
        self.output_schema.as_ref().or(self.claim_schema.as_ref())
    }

    pub fn resolved_input_realism(&self) -> InputRealismMode {
        self.input_realism.unwrap_or_else(|| {
            let is_loopback = self
                .url
                .as_deref()
                .is_some_and(super::config::is_local_or_tailscale_url);
            if is_loopback {
                InputRealismMode::Instant
            } else {
                InputRealismMode::NaturalSeeded
            }
        })
    }
}

fn extract_url_from_task(task: &str) -> Option<String> {
    for token in task.split_whitespace() {
        let cleaned = token.trim_matches(|c: char| {
            matches!(
                c,
                '"' | '\'' | '(' | ')' | '[' | ']' | '<' | '>' | ',' | ';' | '.'
            )
        });
        if (cleaned.starts_with("https://") || cleaned.starts_with("http://"))
            && cleaned.len() > "https://".len()
            && cleaned.len() <= 2048
        {
            return Some(cleaned.to_string());
        }
    }
    None
}

fn default_task_max_steps() -> u32 {
    DEFAULT_MAX_STEPS
}

/// Canonical task view returned by `/tasks` and MCP task tools.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TaskView {
    pub id: TaskId,
    pub profile_id: ProfileId,
    pub state: TaskState,
    pub task: String,
    #[serde(default = "default_task_max_steps")]
    pub max_steps: u32,
    pub steps: Vec<StepRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_class: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_kind: Option<String>,
    #[serde(default)]
    pub usage: TaskUsageView,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
    #[serde(default)]
    pub closure_tier: crate::proofs::ClosureTier,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human_gate: Option<crate::proofs::HumanGateView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proof_results: Vec<crate::proofs::ProofResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_screenshot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_approval: Option<PendingApproval>,
    #[serde(default)]
    pub auto_approve: bool,
    #[serde(default)]
    pub headless: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured_result: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<TaskWorkspaceView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_harness_tier: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plan_steps: Vec<super::driver::HarnessPlanStep>,
    #[serde(with = "time::serde::rfc3339")]
    #[schemars(with = "String")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schemars(with = "String")]
    pub updated_at: OffsetDateTime,
}

/// Live viewport mirror frame returned by `GET /profiles/{id}/agent-mirror`.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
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

/// Lightweight liveness probe result for the active model endpoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AgentConfigHealth {
    pub reachable: bool,
    pub configured: bool,
    pub base_url: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_code: Option<u16>,
    pub latency_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Task operation errors mapped to HTTP/MCP status codes.
#[derive(Debug, Clone, thiserror::Error)]
pub enum AgentError {
    #[error("{0}")]
    BadRequest(String),

    #[error("no such profile")]
    NoSuchProfile,

    #[error("profile {0} already has a live task; cancel it first")]
    TaskAlreadyRunning(String),

    #[error("no such task")]
    NoSuchTask,

    #[error("task {0} is not paused awaiting human input")]
    NotAwaitingHuman(String),

    #[error("task {0} is not paused")]
    NotPaused(String),

    #[error("all {0} concurrent task slots are in use; try again when one finishes")]
    Busy(usize),

    #[error(
        "No AI model is set up yet. Add a model endpoint (base URL and model) in Agents settings, then start the task again."
    )]
    ModelNotConfigured,

    #[error("could not store the agent configuration: {0}")]
    ConfigStore(String),
}

impl AgentError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::BadRequest(_) => "bad_request",
            Self::NoSuchProfile => "no_such_profile",
            Self::TaskAlreadyRunning(_) => "task_already_running",
            Self::NoSuchTask => "no_such_task",
            Self::NotAwaitingHuman(_) => "not_awaiting_human",
            Self::NotPaused(_) => "not_paused",
            Self::Busy(_) => "busy",
            Self::ModelNotConfigured => "model_not_configured",
            Self::ConfigStore(_) => "config_store",
        }
    }
}

pub fn overlay_refusal_message(e: &AgentError) -> String {
    match e {
        AgentError::TaskAlreadyRunning(_) => {
            "A task is already running on this profile. Cancel it first.".to_string()
        }
        AgentError::Busy(cap) => {
            format!("Hollow is already running its {cap} task limit; try again when one finishes.")
        }
        AgentError::NoSuchProfile => "That profile no longer exists.".to_string(),
        AgentError::BadRequest(message) => message.clone(),
        other => other.to_string(),
    }
}

/// Request body for `POST /tasks/{id}/compile-playbook` (`Tier 0` trace distillation).
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CompilePlaybookRequest {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

/// Request body for `POST /tasks/{id}/pin` (live mid-flight `⌥Click` element steering).
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PinElementSteerRequest {
    pub selector: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

/// Extracts a JSON object or array from an agent reply (either bare JSON or inside a ```json fence).
pub fn extract_json_value_from_text(raw: &str) -> Option<serde_json::Value> {
    let trimmed = raw.trim();
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) {
        return Some(v);
    }
    if let Some(fence_start) = trimmed.find("```") {
        let rest = &trimmed[fence_start + 3..];
        let after_lang = rest
            .strip_prefix("json")
            .or_else(|| rest.strip_prefix("JSON"))
            .unwrap_or(rest)
            .trim_start();
        if let Some(end) = after_lang.find("```") {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(after_lang[..end].trim()) {
                return Some(v);
            }
        }
    }
    for (open, close) in [('{', '}'), ('[', ']')] {
        if let (Some(s), Some(e)) = (trimmed.find(open), trimmed.rfind(close)) {
            if e > s {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&trimmed[s..=e]) {
                    return Some(v);
                }
            }
        }
    }
    None
}

/// Lightweight deterministic JSON Schema validator (`type`, `required`, `properties`, `enum`, `items`)
/// used to verify structured task verdicts without external crate bloat.
pub fn validate_json_against_schema(
    value: &serde_json::Value,
    schema: &serde_json::Value,
) -> Result<(), String> {
    let Some(schema_obj) = schema.as_object() else {
        return Ok(());
    };
    if let Some(allowed) = schema_obj.get("enum").and_then(|v| v.as_array()) {
        if !allowed.iter().any(|item| item == value) {
            return Err(format!("value {value} is not one of enum {allowed:?}"));
        }
    }
    if let Some(expected_type) = schema_obj.get("type").and_then(|v| v.as_str()) {
        let ok = match expected_type {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "boolean" => value.is_boolean(),
            "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
            "number" => value.is_number(),
            "null" => value.is_null(),
            _ => true,
        };
        if !ok {
            return Err(format!("expected JSON type `{expected_type}`, got {value}"));
        }
    }
    if let Some(obj) = value.as_object() {
        if let Some(req) = schema_obj.get("required").and_then(|v| v.as_array()) {
            for r in req.iter().filter_map(|v| v.as_str()) {
                if !obj.contains_key(r) {
                    return Err(format!("missing required property `{r}`"));
                }
            }
        }
        if let Some(props) = schema_obj.get("properties").and_then(|v| v.as_object()) {
            for (k, prop_schema) in props {
                if let Some(prop_val) = obj.get(k) {
                    validate_json_against_schema(prop_val, prop_schema)
                        .map_err(|e| format!("property `{k}`: {e}"))?;
                }
            }
        }
    }
    if let Some(arr) = value.as_array() {
        if let Some(item_schema) = schema_obj.get("items") {
            for (idx, item) in arr.iter().enumerate() {
                validate_json_against_schema(item, item_schema)
                    .map_err(|e| format!("items[{idx}]: {e}"))?;
            }
        }
    }
    Ok(())
}
