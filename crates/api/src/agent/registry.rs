//! Task specs, recorded steps, usage/cost views, live task state, and unified SSE emission.

use super::decider::StepTokenUsage;
use super::decision::{
    Decision, SiteCredential, TaskWorkspaceView, WorkspaceEntityInput, WorkspaceMilestoneInput,
};
use super::{DEFAULT_MAX_STEPS, MAX_STEPS_CAP, MAX_TASK_BYTES};
use crate::service::Service;
use hollow_cdp::PageSnapshot;
use hollow_core::ProfileId;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use time::OffsetDateTime;
use tokio::sync::Mutex;
use uuid::Uuid;

/// Identifies a task. Fresh per run, like the gateway's session id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(transparent)]
pub struct TaskId(#[schemars(with = "String")] Uuid);

impl TaskId {
    pub(crate) fn new() -> Self {
        Self(Uuid::new_v4())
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

/// Rectangular viewport region selected via `⌘⇧E` Drag-to-Snip for step-1 visual grounding.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct VisionClipSpec {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Request body for `POST /tasks/{id}/yield` (Zero-Friction Co-Pilot Shared Control).
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct YieldTaskRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Request body for `POST /tasks/{id}/nudge` (`#12` Mid-Run Note Injection).
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct NudgeTaskRequest {
    pub message: String,
}

/// What a caller may ask to run.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TaskSpec {
    /// The task, in words.
    pub task: String,
    /// Where to start. Omitted means "wherever the browser is now".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Step budget. Defaults to [`DEFAULT_MAX_STEPS`], capped at [`MAX_STEPS_CAP`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_steps: Option<u32>,
    /// Optional per-task total token circuit breaker (prompt + completion).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u64>,
    /// Optional per-task estimated USD spend circuit breaker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cost_usd: Option<f64>,
    /// Legacy in-memory site credentials (prefer `{{secret:alias.field}}` vault handles).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub credentials: Vec<SiteCredential>,
    /// Optional idempotency key preventing duplicate task spawns across retries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
    /// Risk-tiered closure policy (`auto`, `skim`, or `human_gate`).
    #[serde(default)]
    pub closure_tier: crate::proofs::ClosureTier,
    /// Seconds to hold lease in `awaiting_human` before applying `human_timeout_policy`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human_timeout_secs: Option<u64>,
    /// Timeout behavior in `awaiting_human` (`detach_keep_browser` or `stop_browser`).
    #[serde(default)]
    pub human_timeout_policy: crate::proofs::HumanTimeoutPolicy,
    /// Optional host allowlist & post-secret navigation taint policy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub navigation_policy: Option<crate::vault::NavigationPolicy>,
    /// Behavioral pointer & typing cadence mode (`instant` or `natural_seeded`).
    /// Omitted chooses automatically (`instant` on loopback, `natural_seeded` on external sites).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_realism: Option<crate::sessions::InputRealismMode>,
    /// Per-task confirmation guardrails (submit, payment, post, leave-site, finish).
    #[serde(default)]
    pub guardrails: crate::workflow::TaskGuardrails,
    /// Requested structured/prose output shape (`plain`, `json`, `markdown`, `table`).
    #[serde(default)]
    pub output_format: crate::workflow::OutputFormat,
    /// External world-truth assertions required before `verifying -> done`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proofs: Vec<crate::proofs::ProofSpec>,
    /// Optional JSON schema enabling `Read != Act` isolated claim extraction on untrusted page text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim_schema: Option<serde_json::Value>,
    /// Highlighted text snippet passed from the in-browser selection micro-pill or Side Panel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_text: Option<String>,
    /// Optional CSS selector scoping DOM observation to a subtree (`⌥Click` element picker).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_selector: Option<String>,
    /// Optional exact element locator pinned via `⌥Click`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_locator: Option<String>,
    /// Optional viewport crop (`⌘⇧E` Drag-to-Snip) attached as multimodal vision on step 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vision_clip: Option<VisionClipSpec>,
    /// Pause before mutating browser actions for inline approval.
    #[serde(default)]
    pub require_action_approval: bool,
    /// Auto-approve routine, submit, payment, post, high-stakes, and closure gates
    /// unattended (still enforces `SensitiveRead` and post-card non-submit boundaries).
    #[serde(default)]
    pub auto_approve: bool,
    /// Optional explicit CDP page `target_id` to attach to instead of auto-detecting the focused tab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_tab_id: Option<String>,
    /// Minimum self-reported confidence (`0.0..=1.0`) required on high-impact actions before human escalation (`Pillar 5`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence_threshold: Option<f64>,
    /// Optional prior `task_id` checkpoint to restore live DAG & Task Ledger state from (`Pillar 7`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume_checkpoint_task_id: Option<String>,
    /// Optional per-task headless launch override (`true` launches `--headless=new` without a
    /// visible window; `false` launches headed; omitted uses `AgentConfig.default_headless` or
    /// the profile's saved `settings.headless`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headless: Option<bool>,
}

impl TaskSpec {
    pub(crate) fn normalized(&self) -> Result<TaskSpec, AgentError> {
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
        if let Some(0) = self.max_tokens {
            return Err(AgentError::BadRequest(
                "max_tokens must be greater than 0".into(),
            ));
        }
        if let Some(cost) = self.max_cost_usd {
            if !cost.is_finite() || cost <= 0.0 {
                return Err(AgentError::BadRequest(
                    "max_cost_usd must be a positive finite number".into(),
                ));
            }
        }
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
        let clean_opt = |opt: &Option<String>, max_chars: usize| -> Option<String> {
            opt.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.chars().take(max_chars).collect())
        };
        let (guardrails, require_action_approval, closure_tier) = if self.auto_approve {
            (
                crate::workflow::TaskGuardrails::none(),
                false,
                crate::proofs::ClosureTier::Auto,
            )
        } else {
            let ct = if self.guardrails.ask_before_finish
                && self.closure_tier == crate::proofs::ClosureTier::Auto
            {
                crate::proofs::ClosureTier::HumanGate
            } else {
                self.closure_tier
            };
            (self.guardrails.clone(), self.require_action_approval, ct)
        };
        Ok(TaskSpec {
            task,
            url: explicit_url,
            max_steps: Some(max_steps),
            max_tokens: self.max_tokens,
            max_cost_usd: self.max_cost_usd,
            credentials: self.credentials.clone(),
            idempotency_key: idem,
            closure_tier,
            human_timeout_secs: self.human_timeout_secs,
            human_timeout_policy: self.human_timeout_policy,
            navigation_policy: self.navigation_policy.clone(),
            input_realism: self.input_realism,
            guardrails,
            output_format: self.output_format,
            proofs: self.proofs.clone(),
            claim_schema: self.claim_schema.clone(),
            selected_text: clean_opt(&self.selected_text, 3_000),
            scope_selector: clean_opt(&self.scope_selector, 256),
            pinned_locator: clean_opt(&self.pinned_locator, 256),
            vision_clip: self.vision_clip,
            require_action_approval,
            auto_approve: self.auto_approve,
            target_tab_id: clean_opt(&self.target_tab_id, 128),
            confidence_threshold: self
                .confidence_threshold
                .filter(|c| c.is_finite())
                .map(|c| c.clamp(0.1, 0.99)),
            resume_checkpoint_task_id: clean_opt(&self.resume_checkpoint_task_id, 128),
            headless: self.headless,
        })
    }

    pub(crate) fn scrubbed_for_storage(&self) -> Self {
        let mut copy = self.clone();
        copy.credentials.clear();
        copy
    }

    /// The effective typing/pointer mode after applying the auto default.
    pub fn resolved_input_realism(&self) -> crate::sessions::InputRealismMode {
        self.input_realism
            .unwrap_or_else(|| crate::workflow::default_input_realism(self.url.as_deref()))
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

/// One recorded step: what the model chose, what happened, timing, tokens, and optional frame.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StepRecord {
    pub index: u32,
    /// The action as the model phrased it, with any inline legacy password redacted.
    pub action: Decision,
    /// What came of it: the page it produced, the value an extract read, or the error it failed with.
    pub outcome: String,
    /// Plain-language title, e.g. `Click 'Sign in' button`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Screenshot filename under the task artifact directory, when one was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screenshot: Option<String>,
    /// Wall time for this step, in milliseconds, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
    /// Wall-clock step execution time in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// Token usage reported by the model provider for this step, when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<StepTokenUsage>,
    /// Optional compact screenshot data URL (`data:image/...;base64,...`) captured for this step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screenshot_data_url: Option<String>,
}

impl StepRecord {
    pub fn new(index: u32, action: Decision, outcome: impl Into<String>) -> Self {
        let label = Some(crate::workflow::plain_label(&action, None));
        Self {
            index,
            action,
            outcome: outcome.into(),
            label,
            screenshot: None,
            elapsed_ms: None,
            duration_ms: None,
            usage: None,
            screenshot_data_url: None,
        }
    }

    pub fn simple(index: u32, action: Decision, outcome: String) -> Self {
        Self::new(index, action, outcome)
    }

    pub(crate) fn with_page(mut self, page: Option<&hollow_cdp::PageSnapshot>) -> Self {
        self.label = Some(crate::workflow::plain_label(&self.action, page));
        self
    }

    pub(crate) fn with_shot(mut self, name: Option<String>) -> Self {
        self.screenshot = name;
        self
    }

    pub(crate) fn with_elapsed(mut self, ms: u64) -> Self {
        self.elapsed_ms = Some(ms);
        self.duration_ms = Some(ms);
        self
    }

    pub(crate) fn with_usage(mut self, usage: Option<StepTokenUsage>) -> Self {
        self.usage = usage;
        self
    }

    pub(crate) fn with_screenshot_data_url(mut self, data_url: Option<String>) -> Self {
        self.screenshot_data_url = data_url;
        self
    }

    pub(crate) fn thought(&self) -> Option<&str> {
        self.action.thought()
    }
}

/// Where a task is in its life.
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
            TaskState::Queued
                | TaskState::Launching
                | TaskState::Running
                | TaskState::AwaitingHuman
                | TaskState::Verifying
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            TaskState::Queued => "queued",
            TaskState::Launching => "launching",
            TaskState::Running => "running",
            TaskState::AwaitingHuman => "awaiting_human",
            TaskState::Verifying => "verifying",
            TaskState::Done => "done",
            TaskState::Failed => "failed",
            TaskState::Cancelled => "cancelled",
            TaskState::Detached => "detached",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim() {
            "queued" => TaskState::Queued,
            "launching" => TaskState::Launching,
            "running" => TaskState::Running,
            "awaiting_human" => TaskState::AwaitingHuman,
            "verifying" => TaskState::Verifying,
            "done" => TaskState::Done,
            "cancelled" => TaskState::Cancelled,
            "detached" => TaskState::Detached,
            _ => TaskState::Failed,
        }
    }
}

/// Payload for `POST /tasks/{id}/resume` (`Pillar 5`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ResumeTaskRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operator_note: Option<String>,
}

/// Live incremental event streamed over `GET /tasks/{id}/events` and `GET /agent/events` (`SSE`).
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

/// Aggregated token & estimated USD spend for one task (`#6`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TaskUsageView {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    pub estimated_cost_usd: f64,
}

/// Runner-wide cumulative token/cost counters surfaced in `GET /agent/budget`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RunnerUsageTotals {
    pub total_prompt_tokens: u64,
    pub total_completion_tokens: u64,
    pub total_tokens: u64,
    pub estimated_cost_usd: f64,
    pub completed_tasks: u64,
    pub failed_tasks: u64,
}

fn default_task_max_steps() -> u32 {
    DEFAULT_MAX_STEPS
}

/// A task as the outside world sees it.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TaskView {
    pub id: TaskId,
    pub profile_id: ProfileId,
    pub state: TaskState,
    pub task: String,
    /// Active step limit for this task (`1..=MAX_STEPS_CAP`); updatable live via `POST /tasks/{id}/max-steps`.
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
    /// Structured failure classification (`provider_error`, `model_refused`, `budget_exhausted`, `proof_failed`, `browser_error`, `gate_timeout`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_kind: Option<String>,
    /// Aggregated token consumption and estimated USD spend across steps.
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
    /// `reading`, `thinking`, `acting`, `waiting`, or `needs_you`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// Filename of the latest live page thumbnail, when one has been captured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_screenshot: Option<String>,
    /// Operator pause / take-over (`pause` or `takeover`), when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_approval: Option<crate::workflow::PendingApproval>,
    /// Whether Auto-Approve is currently active for this task.
    #[serde(default)]
    pub auto_approve: bool,
    /// Whether this task ran with a headless browser (`--headless=new`).
    #[serde(default)]
    pub headless: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured_result: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<TaskWorkspaceView>,
    /// Titles of learned per-account memories recalled during this task run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalled_memories: Vec<String>,
    /// Names of procedural skills matched from the Skill Library (`Pillar 4`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matched_skills: Vec<String>,
    /// Live subtask dependency graph (`Pillar 2`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<serde_json::Value>")]
    pub plan_dag: Vec<hollow_store::PlanSubtaskNode>,
    /// First-class resumable Task Ledger (`done`, `blocked`, `next`, `open_questions` — `Pillar 7`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<serde_json::Value>")]
    pub ledger: Option<hollow_store::TaskLedger>,
    #[serde(with = "time::serde::rfc3339")]
    #[schemars(with = "String")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schemars(with = "String")]
    pub updated_at: OffsetDateTime,
}

/// The shared, lock-guarded body of one live task.
pub(crate) struct TaskShared {
    pub(crate) id: TaskId,
    pub(crate) profile_id: ProfileId,
    pub(crate) batch_id: Option<String>,
    pub(crate) task: String,
    pub(crate) idempotency_key: Option<String>,
    pub(crate) closure_tier: crate::proofs::ClosureTier,
    pub(crate) spec_json: String,
    pub(crate) service: Option<Arc<Service>>,
    pub(crate) memory_coord: Option<Arc<crate::agent_memory::AgentMemoryCoordinator>>,
    pub(crate) autofill: Option<Arc<crate::autofill::AutofillCoordinator>>,
    pub(crate) inner: Mutex<TaskInner>,
    pub(crate) cancelled: AtomicBool,
    pub(crate) yield_requested: AtomicBool,
    pub(crate) resume_notify: tokio::sync::Notify,
    pub(crate) events: tokio::sync::broadcast::Sender<TaskEvent>,
    pub(crate) global_events: Option<tokio::sync::broadcast::Sender<TaskEvent>>,
}

#[derive(Debug)]
pub(crate) struct TaskInner {
    pub(crate) state: TaskState,
    pub(crate) max_steps: u32,
    pub(crate) steps: Vec<StepRecord>,
    pub(crate) result: Option<String>,
    pub(crate) error: Option<String>,
    pub(crate) failure_kind: Option<String>,
    pub(crate) usage: TaskUsageView,
    pub(crate) human_gate: Option<crate::proofs::HumanGateView>,
    pub(crate) yield_reason: Option<String>,
    pub(crate) operator_note: Option<String>,
    pub(crate) pending_nudges: Vec<String>,
    pub(crate) human_approved_closure: bool,
    pub(crate) proof_results: Vec<crate::proofs::ProofResult>,
    pub(crate) workspace: Option<TaskWorkspaceView>,
    pub(crate) recalled_memory_ids: Vec<String>,
    pub(crate) recalled_memories: Vec<String>,
    pub(crate) matched_skills: Vec<String>,
    pub(crate) plan_dag: Vec<hollow_store::PlanSubtaskNode>,
    pub(crate) ledger: Option<hollow_store::TaskLedger>,
    pub(crate) last_origin: Option<String>,
    pub(crate) had_friction: bool,
    pub(crate) event_seq: u64,
    pub(crate) created_at: OffsetDateTime,
    pub(crate) updated_at: OffsetDateTime,
    /// Operator-initiated pause or take-over. The run loop waits on `resume_notify`.
    pub(crate) paused: bool,
    /// `pause` or `takeover`.
    pub(crate) control: Option<String>,
    pub(crate) pending_approval: Option<crate::workflow::PendingApproval>,
    pub(crate) auto_approve: bool,
    pub(crate) headless: bool,
    /// How the last approval wait was resolved: `approve`, `skip`, or `stop`.
    pub(crate) approval_resolution: Option<String>,
    /// Current lease deadline while awaiting a human or approval.
    pub(crate) lease_deadline: Option<OffsetDateTime>,
    pub(crate) phase: Option<String>,
    pub(crate) live_screenshot: Option<String>,
    pub(crate) last_prompt: Option<String>,
    pub(crate) output_format: crate::workflow::OutputFormat,
    pub(crate) structured_result: Option<serde_json::Value>,
    pub(crate) start_host: Option<String>,
}

impl TaskShared {
    #[cfg(test)]
    pub(crate) fn new(profile_id: ProfileId, task: String) -> Self {
        Self::with_metadata(
            profile_id,
            None,
            &TaskSpec {
                task,
                ..Default::default()
            },
            None,
            None,
            None,
        )
    }

    pub(crate) fn with_metadata(
        profile_id: ProfileId,
        batch_id: Option<String>,
        spec: &TaskSpec,
        service: Option<Arc<Service>>,
        memory_coord: Option<Arc<crate::agent_memory::AgentMemoryCoordinator>>,
        global_events: Option<tokio::sync::broadcast::Sender<TaskEvent>>,
    ) -> Self {
        let now = OffsetDateTime::now_utc();
        let (tx, _) = tokio::sync::broadcast::channel(128);
        let scrubbed_json =
            serde_json::to_string(&spec.scrubbed_for_storage()).unwrap_or_else(|_| "{}".into());
        Self {
            id: TaskId::new(),
            profile_id,
            batch_id,
            task: spec.task.clone(),
            idempotency_key: spec.idempotency_key.clone(),
            closure_tier: spec.closure_tier,
            spec_json: scrubbed_json,
            service,
            memory_coord,
            autofill: None,
            inner: Mutex::new(TaskInner {
                state: TaskState::Queued,
                max_steps: spec.max_steps.unwrap_or(DEFAULT_MAX_STEPS),
                steps: Vec::new(),
                result: None,
                error: None,
                failure_kind: None,
                usage: TaskUsageView::default(),
                human_gate: None,
                yield_reason: None,
                operator_note: None,
                pending_nudges: Vec::new(),
                human_approved_closure: false,
                proof_results: Vec::new(),
                workspace: None,
                recalled_memory_ids: Vec::new(),
                recalled_memories: Vec::new(),
                matched_skills: Vec::new(),
                plan_dag: Vec::new(),
                ledger: None,
                last_origin: None,
                had_friction: false,
                event_seq: 0,
                created_at: now,
                updated_at: now,
                paused: false,
                control: None,
                pending_approval: None,
                auto_approve: spec.auto_approve,
                headless: spec.headless.unwrap_or(false),
                approval_resolution: None,
                lease_deadline: None,
                phase: None,
                live_screenshot: None,
                last_prompt: None,
                output_format: spec.output_format,
                structured_result: None,
                start_host: spec.url.as_deref().and_then(crate::workflow::host_of),
            }),
            cancelled: AtomicBool::new(false),
            yield_requested: AtomicBool::new(false),
            resume_notify: tokio::sync::Notify::new(),
            events: tx,
            global_events,
        }
    }

    pub(crate) fn with_autofill(
        mut self,
        autofill: Arc<crate::autofill::AutofillCoordinator>,
    ) -> Self {
        self.autofill = Some(autofill);
        self
    }

    /// Unified event emitter shared across per-task SSE, global `/agent/events`, UI clients, and MCP.
    pub(crate) fn emit_event(&self, ev: TaskEvent) {
        let _ = self.events.send(ev.clone());
        if let Some(ref g) = self.global_events {
            let _ = g.send(ev);
        }
    }

    pub(crate) async fn push_nudge(&self, note: String) -> Result<(), AgentError> {
        let mut inner = self.inner.lock().await;
        if !inner.state.is_live() {
            return Err(AgentError::BadRequest(format!(
                "task {} has already finished",
                self.id
            )));
        }
        if inner.pending_nudges.len() >= 8 {
            inner.pending_nudges.remove(0);
        }
        inner.pending_nudges.push(note.clone());
        inner.updated_at = OffsetDateTime::now_utc();
        inner.event_seq += 1;
        self.emit_event(TaskEvent {
            seq: inner.event_seq,
            task_id: self.id,
            kind: "operator_nudge".into(),
            state: inner.state,
            step_index: None,
            detail: Some(note),
            timestamp: hollow_store::now_rfc3339(),
        });
        Ok(())
    }

    pub(crate) async fn take_nudges(&self) -> Vec<String> {
        let mut inner = self.inner.lock().await;
        std::mem::take(&mut inner.pending_nudges)
    }

    pub(crate) async fn add_usage(&self, usage: StepTokenUsage, cost_delta_usd: f64) {
        let mut inner = self.inner.lock().await;
        inner.usage.prompt_tokens = inner
            .usage
            .prompt_tokens
            .saturating_add(u64::from(usage.prompt_tokens));
        inner.usage.completion_tokens = inner
            .usage
            .completion_tokens
            .saturating_add(u64::from(usage.completion_tokens));
        inner.usage.total_tokens = inner
            .usage
            .total_tokens
            .saturating_add(u64::from(usage.total_tokens));
        inner.usage.estimated_cost_usd += cost_delta_usd.max(0.0);
    }

    pub(crate) async fn usage_snapshot(&self) -> TaskUsageView {
        self.inner.lock().await.usage
    }

    pub(crate) async fn take_yield_reason(&self) -> Option<String> {
        if !self.yield_requested.swap(false, Ordering::SeqCst) {
            return None;
        }
        let mut inner = self.inner.lock().await;
        Some(
            inner
                .yield_reason
                .take()
                .unwrap_or_else(|| "Operator took control of the tab".into()),
        )
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    pub(crate) async fn is_auto_approve(&self) -> bool {
        self.inner.lock().await.auto_approve
    }

    pub(crate) async fn set_headless(&self, headless: bool) {
        self.inner.lock().await.headless = headless;
    }

    pub(crate) async fn max_steps(&self) -> u32 {
        self.inner.lock().await.max_steps
    }

    pub(crate) async fn view(&self) -> TaskView {
        let inner = self.inner.lock().await;
        let (error_class, error_message) = match inner.error.as_deref() {
            Some(raw) if !raw.is_empty() => {
                let class = crate::workflow::FailureClass::classify(raw);
                (Some(class.as_str().to_string()), Some(class.message(raw)))
            }
            _ => (None, None),
        };
        TaskView {
            id: self.id,
            profile_id: self.profile_id,
            state: inner.state,
            task: self.task.clone(),
            max_steps: inner.max_steps,
            steps: inner.steps.clone(),
            result: inner.result.clone(),
            error: inner.error.clone(),
            error_class,
            error_message,
            failure_kind: inner.failure_kind.clone(),
            usage: inner.usage,
            idempotency_key: self.idempotency_key.clone(),
            closure_tier: self.closure_tier,
            human_gate: inner.human_gate.clone(),
            proof_results: inner.proof_results.clone(),
            phase: inner.phase.clone(),
            live_screenshot: inner.live_screenshot.clone(),
            control: inner.control.clone(),
            pending_approval: inner.pending_approval.clone(),
            auto_approve: inner.auto_approve,
            headless: inner.headless,
            output_format: Some(inner.output_format.as_str().to_string()),
            structured_result: inner.structured_result.clone(),
            workspace: inner.workspace.clone(),
            recalled_memories: inner.recalled_memories.clone(),
            matched_skills: inner.matched_skills.clone(),
            plan_dag: inner.plan_dag.clone(),
            ledger: inner.ledger.clone(),
            created_at: inner.created_at,
            updated_at: inner.updated_at,
        }
    }

    pub(crate) async fn update_workspace(
        &self,
        page: &PageSnapshot,
        milestones: &[WorkspaceMilestoneInput],
        entities: &[WorkspaceEntityInput],
    ) -> (usize, usize, usize) {
        let mut verified_count = 0usize;
        let stored_entities: Vec<hollow_store::WorkspaceEntityFact> = entities
            .iter()
            .map(|e| {
                let quote = e.raw_quote.trim().to_string();
                let verified = !quote.is_empty() && page.text.contains(&quote);
                if verified {
                    verified_count += 1;
                }
                hollow_store::WorkspaceEntityFact {
                    key: e.key.trim().to_string(),
                    value: e.value.clone(),
                    source_url: page.url.clone(),
                    raw_quote: quote,
                    verified,
                }
            })
            .collect();
        let stored_milestones: Vec<hollow_store::WorkspaceMilestone> = milestones
            .iter()
            .map(|m| hollow_store::WorkspaceMilestone {
                label: m.label.clone(),
                done: m.done,
            })
            .collect();
        let done_count = stored_milestones.iter().filter(|m| m.done).count();
        let total_count = stored_milestones.len();
        let row = hollow_store::StoredTaskWorkspaceRow {
            task_id: self.id.to_string(),
            profile_id: self.profile_id,
            goal: self.task.clone(),
            milestones: stored_milestones,
            entities: stored_entities,
            updated_at: hollow_store::now_rfc3339(),
        };
        let view = TaskWorkspaceView::from(row.clone());
        {
            let mut inner = self.inner.lock().await;
            inner.workspace = Some(view);
            inner.event_seq += 1;
            self.emit_event(TaskEvent {
                seq: inner.event_seq,
                task_id: self.id,
                kind: "workspace_updated".into(),
                state: inner.state,
                step_index: None,
                detail: Some(format!("{done_count}/{total_count} milestones")),
                timestamp: hollow_store::now_rfc3339(),
            });
        }
        if let Some(ref svc) = self.service {
            let _ = svc.upsert_task_workspace(&row).await;
        }
        (done_count, total_count, verified_count)
    }

    pub(crate) async fn set_state(&self, next: TaskState, kind: &str, detail: Option<String>) {
        let row = {
            let mut inner = self.inner.lock().await;
            if !inner.state.is_live() {
                return;
            }
            inner.state = next;
            if next != TaskState::AwaitingHuman {
                inner.human_gate = None;
            }
            inner.updated_at = OffsetDateTime::now_utc();
            inner.event_seq += 1;
            self.emit_event(TaskEvent {
                seq: inner.event_seq,
                task_id: self.id,
                kind: kind.to_string(),
                state: next,
                step_index: None,
                detail,
                timestamp: hollow_store::now_rfc3339(),
            });
            self.to_stored_row(&inner)
        };
        if let Some(ref svc) = self.service {
            let _ = svc.upsert_task_journal(&row).await;
        }
    }

    pub(crate) async fn enter_human_gate(&self, gate: crate::proofs::HumanGateView) {
        let row = {
            let mut inner = self.inner.lock().await;
            if !inner.state.is_live() {
                return;
            }
            inner.state = TaskState::AwaitingHuman;
            inner.human_gate = Some(gate.clone());
            inner.updated_at = OffsetDateTime::now_utc();
            inner.event_seq += 1;
            self.emit_event(TaskEvent {
                seq: inner.event_seq,
                task_id: self.id,
                kind: "gate_requested".into(),
                state: TaskState::AwaitingHuman,
                step_index: None,
                detail: Some(gate.reason.clone()),
                timestamp: hollow_store::now_rfc3339(),
            });
            self.to_stored_row(&inner)
        };
        if let Some(ref svc) = self.service {
            let _ = svc.upsert_task_journal(&row).await;
        }
    }

    pub(crate) async fn record(&self, step: StepRecord) {
        let (row, step_idx, action_json, outcome, step_label, step_shot, step_elapsed) = {
            let mut inner = self.inner.lock().await;
            inner.state = TaskState::Running;
            inner.updated_at = OffsetDateTime::now_utc();
            inner.event_seq += 1;
            let step_idx = step.index;
            let outcome = step.outcome.clone();
            let step_label = step.label.clone();
            let step_shot = step.screenshot.clone();
            let step_elapsed = step.elapsed_ms;
            let action_json = serde_json::to_string(&step.action).unwrap_or_else(|_| "{}".into());
            self.emit_event(TaskEvent {
                seq: inner.event_seq,
                task_id: self.id,
                kind: "step_recorded".into(),
                state: TaskState::Running,
                step_index: Some(step_idx),
                detail: Some(outcome.clone()),
                timestamp: hollow_store::now_rfc3339(),
            });
            inner.steps.push(step);
            (
                self.to_stored_row(&inner),
                step_idx,
                action_json,
                outcome,
                step_label,
                step_shot,
                step_elapsed,
            )
        };
        if let Some(ref svc) = self.service {
            let _ = svc.upsert_task_journal(&row).await;
            let _ = svc
                .log_task_step_intent(&self.id.to_string(), step_idx, &action_json, None)
                .await;
            let _ = svc
                .complete_task_step(&self.id.to_string(), step_idx, "completed", &outcome, None)
                .await;
            let _ = svc
                .complete_task_step_meta(
                    &self.id.to_string(),
                    step_idx,
                    step_label.as_deref(),
                    step_shot.as_deref(),
                    step_elapsed.map(|n| n as i64),
                )
                .await;
        }
    }

    pub(crate) async fn emit_step_started(&self, step_index: u32, detail: String) {
        let mut inner = self.inner.lock().await;
        if !inner.state.is_live() {
            return;
        }
        inner.state = TaskState::Running;
        inner.updated_at = OffsetDateTime::now_utc();
        inner.event_seq += 1;
        self.emit_event(TaskEvent {
            seq: inner.event_seq,
            task_id: self.id,
            kind: "step_started".into(),
            state: TaskState::Running,
            step_index: Some(step_index),
            detail: Some(detail),
            timestamp: hollow_store::now_rfc3339(),
        });
    }

    pub(crate) async fn log_intent(
        &self,
        step_index: u32,
        decision: &Decision,
        url_before: Option<&str>,
    ) {
        if let Some(ref svc) = self.service {
            let action_json = serde_json::to_string(decision).unwrap_or_else(|_| "{}".into());
            let _ = svc
                .log_task_step_intent(&self.id.to_string(), step_index, &action_json, url_before)
                .await;
        }
    }

    pub(crate) async fn record_proof_results(&self, results: Vec<crate::proofs::ProofResult>) {
        let row = {
            let mut inner = self.inner.lock().await;
            inner.proof_results = results;
            inner.updated_at = OffsetDateTime::now_utc();
            inner.event_seq += 1;
            let passed_all = inner.proof_results.iter().all(|r| r.passed);
            self.emit_event(TaskEvent {
                seq: inner.event_seq,
                task_id: self.id,
                kind: "proofs_evaluated".into(),
                state: inner.state,
                step_index: None,
                detail: Some(format!("all_passed={passed_all}")),
                timestamp: hollow_store::now_rfc3339(),
            });
            self.to_stored_row(&inner)
        };
        if let Some(ref svc) = self.service {
            let _ = svc.upsert_task_journal(&row).await;
        }
    }

    pub(crate) async fn finish(&self, state: TaskState, payload: Option<String>) {
        self.finish_with_kind(state, payload, None).await;
    }

    pub(crate) async fn finish_with_kind(
        &self,
        state: TaskState,
        payload: Option<String>,
        failure_kind: Option<&str>,
    ) {
        let row = {
            let mut inner = self.inner.lock().await;
            if !inner.state.is_live() {
                return;
            }
            inner.state = state;
            inner.human_gate = None;
            if let Some(fk) = failure_kind {
                inner.failure_kind = Some(fk.to_string());
            }
            match state {
                TaskState::Done => inner.result = payload.clone(),
                TaskState::Failed | TaskState::Cancelled | TaskState::Detached => {
                    inner.error = payload.clone()
                }
                _ => {}
            }
            inner.updated_at = OffsetDateTime::now_utc();
            inner.event_seq += 1;
            let detail = payload
                .filter(|s| !s.is_empty())
                .or_else(|| Some(state.as_str().to_string()));
            self.emit_event(TaskEvent {
                seq: inner.event_seq,
                task_id: self.id,
                kind: "task_finished".into(),
                state,
                step_index: None,
                detail,
                timestamp: hollow_store::now_rfc3339(),
            });
            tracing::info!(
                task = %self.id,
                profile = %self.profile_id,
                state = ?inner.state,
                failure_kind = ?inner.failure_kind,
                "agent task finished"
            );
            self.to_stored_row(&inner)
        };
        if let Some(ref svc) = self.service {
            let _ = svc.upsert_task_journal(&row).await;
        }
    }

    pub(crate) fn to_stored_row(&self, inner: &TaskInner) -> hollow_store::StoredTaskRow {
        let fmt = &time::format_description::well_known::Rfc3339;
        hollow_store::StoredTaskRow {
            id: self.id.to_string(),
            profile_id: self.profile_id,
            batch_id: self.batch_id.clone(),
            playbook_id: None,
            idempotency_key: self.idempotency_key.clone(),
            state: inner.state.as_str().to_string(),
            task: self.task.clone(),
            spec_json: self.spec_json.clone(),
            closure_tier: self.closure_tier.as_str().to_string(),
            human_gate_json: inner
                .human_gate
                .as_ref()
                .and_then(|g| serde_json::to_string(g).ok()),
            proof_results_json: serde_json::to_string(&inner.proof_results)
                .unwrap_or_else(|_| "[]".into()),
            result: inner.result.clone(),
            error: inner.error.clone(),
            created_at: inner.created_at.format(fmt).unwrap_or_default(),
            updated_at: inner.updated_at.format(fmt).unwrap_or_default(),
        }
    }
}

/// Why a task operation failed.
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

    /// No model endpoint is set up, so a task could never take a step.
    /// Refused before any browser is launched.
    #[error(
        "No AI model is set up yet. Add a model endpoint (base URL and model) in Agents settings, then start the task again."
    )]
    ModelNotConfigured,

    #[error("could not store the agent configuration: {0}")]
    ConfigStore(String),
}

impl AgentError {
    /// A stable machine-readable code for the wire body's `code` key.
    pub fn code(&self) -> &'static str {
        match self {
            AgentError::BadRequest(_) => "bad_request",
            AgentError::NoSuchProfile => "no_such_profile",
            AgentError::TaskAlreadyRunning(_) => "task_already_running",
            AgentError::NoSuchTask => "no_such_task",
            AgentError::NotAwaitingHuman(_) => "not_awaiting_human",
            AgentError::NotPaused(_) => "not_paused",
            AgentError::Busy(_) => "busy",
            AgentError::ModelNotConfigured => "model_not_configured",
            AgentError::ConfigStore(_) => "config_store",
        }
    }
}

pub(crate) fn overlay_refusal(e: AgentError) -> String {
    match e {
        AgentError::TaskAlreadyRunning(_) => {
            "A task is already running on this profile. Cancel it first.".to_string()
        }
        AgentError::Busy(cap) => {
            format!("Hollow is already running its {cap} task limit; try again when one finishes.")
        }
        AgentError::NoSuchProfile => "That profile no longer exists.".to_string(),
        AgentError::BadRequest(message) => message,
        other => other.to_string(),
    }
}

/// The public form of [`overlay_refusal`], for callers outside this module.
pub fn overlay_refusal_message(e: &AgentError) -> String {
    overlay_refusal(e.clone())
}
