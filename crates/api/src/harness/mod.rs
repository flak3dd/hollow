//! Pluggable automation harness discovery, sandboxing, 4-tier fallback drivers,
//! canonical task/config DTOs, and mid-flight session lease failover.

pub mod config;
pub mod coordinator;
pub mod copilot;
pub mod driver;
pub mod engine;
pub mod external_acp;
pub mod grok_acp;
pub mod minimal_builtin;
pub mod types;

#[cfg(test)]
mod tests;

pub use config::{
    is_local_or_tailscale_url, HarnessConfig, HarnessConfigInput, HarnessConfigView,
    HarnessEndpoint, HarnessEndpointInput, HarnessEndpointView, DEFAULT_BASE_URL,
    DEFAULT_CONTEXT_WINDOW_TOKENS, DEFAULT_ENDPOINT_ID, DEFAULT_ENDPOINT_NAME,
    DEFAULT_LLM_TIMEOUT_SECS, DEFAULT_MODEL, MAX_LOCAL_ENDPOINTS,
};
pub use coordinator::{
    format_failover_resume_prompt, format_journal_digest, HarnessCoordinator,
    ManagedHarnessTaskHandle, MAX_CONCURRENT_HARNESS_TASKS,
};
pub use copilot::{
    expand_mentions, extract_tab_mentions, extract_vault_mentions, render_workspace_agents_md,
};
pub use driver::{
    DriverFuture, HarnessControl, HarnessDriver, HarnessError, HarnessEvent, HarnessKind,
    HarnessOutcome, HarnessPlanStep, HarnessRunContext,
};
pub use engine::{
    clear_workspace_grok_auth, discover_external_acp_presets, ensure_grok_auth_home,
    grok_auth_file, grok_auth_home, inspect_grok_auth_on_disk, inspect_harness_status,
    prepare_profile_workspace, read_profile_agent_notes, render_requirements_toml,
    render_seatbelt_profile, resolve_command_on_host, sync_grok_auth_from_workspace,
    sync_grok_auth_to_workspace, verify_harness, write_profile_agent_notes, GrokAuthFlowState,
    GrokAuthStatusView, HarnessEngine, HarnessEngineError, HarnessSource, HarnessStatusView,
    HarnessVerification, HollowHarnessManifest, ProfileWorkspaceLayout, DEFAULT_PROFILE_GROK_MD,
    DISALLOWED_HOST_TOOLS, EXPECTED_ACP_SCHEMA, HOLLOW_BROWSER_PERCEPTION_SKILL,
    HOLLOW_CHECKOUT_GUARDRAILS_SKILL, HOLLOW_HARNESS_MARKER,
};
pub use external_acp::ExternalAcpDriver;
pub use grok_acp::GrokBuildAcpDriver;
pub use minimal_builtin::MinimalBuiltinDriver;
pub use types::{
    attach_active_with_backoff, overlay_refusal_message, validate_json_against_schema, ActionRisk,
    AgentConfigHealth, AgentError, AgentMirrorFrameView, CompilePlaybookRequest, FailureClass,
    NudgeTaskRequest, OutputFormat, PendingApproval, PinElementSteerRequest, ResumeTaskRequest,
    RunnerUsageTotals, SiteCredential, StepRecord, StepTokenUsage, TaskEvent, TaskGuardrails,
    TaskId, TaskSpec, TaskState, TaskUsageView, TaskView, TaskWorkspaceView, TokenUsage,
    VisionClipSpec, YieldTaskRequest, DEFAULT_MAX_STEPS, MAX_STEPS_CAP, MAX_TASK_BYTES,
};

/// Drop-in compatibility aliases for HTTP, MCP, companion, and E2E callers.
pub type AgentRunner = HarnessCoordinator;
pub type AgentConfig = HarnessConfig;
pub type AgentConfigInput = HarnessConfigInput;
pub type AgentConfigView = HarnessConfigView;
pub type LocalEndpoint = HarnessEndpoint;
pub type LocalEndpointInput = HarnessEndpointInput;
pub type LocalEndpointView = HarnessEndpointView;
