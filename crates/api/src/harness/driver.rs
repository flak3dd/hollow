//! Core `HarnessDriver` trait, canonical `HarnessEvent` / `HarnessControl`
//! channels, and `HarnessKind` tier definitions for the 4-tier fallback stack.

use super::config::HarnessConfig;
use super::types::TaskId;
use crate::sessions::SessionHub;
use hollow_core::ProfileId;
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::mpsc;

/// Execution tier within Hollow's 4-tier fail-closed automation contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HarnessKind {
    /// Tier 0: Zero-token compiled `hollow-cdp` trace replay (`playbooks.rs`).
    Tier0CompiledTrace,
    /// Tier 1: Bundled or pinned `grok-build` (`grok agent stdio`).
    Tier1GrokBuild,
    /// Tier 2: External ACP `stdio` CLI (`claude`, `codex`, `opencode`, or custom).
    Tier2ExternalAcp,
    /// Tier 3: Zero-binary embedded OpenAI-compatible micro-loop (`<350` LoC).
    Tier3MinimalBuiltin,
}

impl HarnessKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tier0CompiledTrace => "tier0_compiled_trace",
            Self::Tier1GrokBuild => "tier1_grok_build",
            Self::Tier2ExternalAcp => "tier2_external_acp",
            Self::Tier3MinimalBuiltin => "tier3_minimal_builtin",
        }
    }
}

/// One proposed step from ACP Plan Mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct HarnessPlanStep {
    pub index: u32,
    pub title: String,
    pub status: String,
}

/// Normalized events emitted by any [`HarnessDriver`] into [`super::HarnessCoordinator`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HarnessEvent {
    StatusChanged {
        phase: String,
        detail: Option<String>,
    },
    PlanProposed {
        steps: Vec<HarnessPlanStep>,
        summary: String,
    },
    StepStarted {
        step_index: u32,
        label: String,
    },
    StepCompleted {
        step_index: u32,
        action_name: String,
        label: String,
        outcome: String,
        elapsed_ms: u64,
    },
    MessageDelta {
        text: String,
    },
    ApprovalRequired {
        kind: String,
        title: String,
        detail: String,
        target_url: Option<String>,
    },
    UsageReported {
        prompt_tokens: u32,
        completion_tokens: u32,
    },
}

/// Operator control messages delivered into a running [`HarnessDriver`].
#[derive(Debug, Clone)]
pub enum HarnessControl {
    ApprovePlan {
        edited_steps: Option<Vec<String>>,
    },
    ResolveApproval {
        approved: bool,
        note: Option<String>,
    },
    Steer {
        message: String,
    },
    Cancel,
}

/// Immutable per-attempt runtime context passed to [`HarnessDriver::run_session`].
#[derive(Clone)]
pub struct HarnessRunContext {
    pub task_id: TaskId,
    pub profile_id: ProfileId,
    pub session_id: String,
    pub lease_id: String,
    pub prompt: String,
    pub max_steps: u32,
    pub auto_approve: bool,
    pub require_plan_review: bool,
    pub data_root: PathBuf,
    pub api_loopback_url: Option<String>,
    pub worker_bearer_token: Option<String>,
    pub mcp_binary: Option<PathBuf>,
    pub config: HarnessConfig,
    pub sessions: Arc<SessionHub>,
}

/// Completed task verdict returned by a [`HarnessDriver`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HarnessOutcome {
    pub final_text: String,
    pub structured_result: Option<serde_json::Value>,
    pub tier_used: HarnessKind,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

impl HarnessOutcome {
    /// Returns a copy of this outcome whose final text is replaced by a single-turn
    /// repair directive naming the schema violation, so the caller can re-run one turn
    /// and re-validate rather than failing the task outright.
    pub fn with_repair_directive(
        &self,
        schema: &serde_json::Value,
        violation: &str,
    ) -> HarnessOutcome {
        let directive = format!(
            "Your previous answer did not satisfy the required output_schema.\n\
             Violation: {violation}\n\
             Schema: {schema}\n\
             Reply with ONLY a corrected JSON value that validates against that schema. \
             No prose, no markdown fences."
        );
        HarnessOutcome {
            final_text: directive,
            structured_result: None,
            tier_used: self.tier_used,
            prompt_tokens: self.prompt_tokens,
            completion_tokens: self.completion_tokens,
        }
    }
}

/// Structured failure taxonomy governing whether [`super::HarnessCoordinator`]
/// fails over to the next tier or halts.
#[derive(Debug, Clone, thiserror::Error)]
pub enum HarnessError {
    /// Binary or configuration for this tier is absent; proceed immediately to next tier.
    #[error("{0}")]
    NotAvailable(String),

    /// Mid-flight process exit, EOF, HTTP 429/5xx, or timeout; eligible for
    /// journaled lease rotation and failover.
    #[error("{reason}")]
    RecoverableCrash { reason: String },

    /// The page requires human operator verification (CAPTCHA / Cloudflare Turnstile /
    /// 3D Secure / email or SMS OTP) or the upstream model hit a 403 policy boundary
    /// mid-flow; pause in `TaskState::AwaitingHuman` with the browser kept open so the
    /// operator can complete the step and click Resume.
    #[error("{reason}")]
    HumanHandoffRequired { kind: String, reason: String },

    /// Operator cancelled the run.
    #[error("cancelled by operator")]
    Cancelled,

    /// Unrecoverable policy refusal or explicit task error.
    #[error("{0}")]
    Fatal(String),
}

pub type DriverFuture<'a> =
    Pin<Box<dyn Future<Output = Result<HarnessOutcome, HarnessError>> + Send + 'a>>;

/// Object-safe driver contract implemented by Tier 1 (`GrokBuildAcpDriver`),
/// Tier 2 (`ExternalAcpDriver`), and Tier 3 (`MinimalBuiltinDriver`).
pub trait HarnessDriver: Send + Sync {
    fn kind(&self) -> HarnessKind;

    fn run_session<'a>(
        &'a self,
        ctx: HarnessRunContext,
        events_tx: mpsc::Sender<HarnessEvent>,
        control_rx: mpsc::Receiver<HarnessControl>,
    ) -> DriverFuture<'a>;
}
