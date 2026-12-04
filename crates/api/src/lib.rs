//! Local HTTP API and MCP server for Hollow.
//!
//! See [`auth`] for the security model and [`service`] for the operations. This
//! module only assembles the two front ends onto that shared layer.

pub mod agent;
pub mod agent_memory;
pub mod api_port;
pub mod appearance;
pub mod archives;
pub mod auth;
pub mod autofill;
pub mod batches;
pub mod cloud_sync;
pub mod cognitive;
pub mod companion_sync;
pub mod cookies;
pub mod fingerprint;
pub mod http;
pub mod launch;
pub mod mailbox_worker;
pub mod mcp;
pub mod mcp_clients;
pub mod mcp_forward;
pub mod node;
pub mod orchestrator;
pub mod panel;
pub mod playbooks;
pub mod practice;
pub mod proofs;
pub mod redact;
pub mod schedule;
pub mod service;
pub mod sessions;
pub mod sidepanel_extension;
pub mod theme_extension;
pub mod tunnel;
pub mod vault;
pub mod workflow;

pub use agent::{
    AgentConfig, AgentConfigHealth, AgentConfigInput, AgentConfigView, AgentError,
    AgentMirrorFrameView, AgentRunner, LocalEndpoint, LocalEndpointInput, LocalEndpointView,
    ResumeTaskRequest, SiteCredential, TaskEvent, TaskId, TaskSpec, TaskState, TaskView,
    VisionClipSpec, YieldTaskRequest,
};
pub use agent_memory::{
    AgentMemoryBankResponse, AgentMemoryCoordinator, AgentMemoryEnvInput, AgentMemoryEnvView,
    AgentMemorySyncResult, ClearAgentMemoryInput, CreateAgentMemoryInput, MemoryCloudProvider,
};
pub use archives::{ArchiveExport, ArchiveInspectView, ArchiveOpError, ArchivePathBody};
pub use autofill::{
    ApproveFillBody, AutofillCoordinator, AutofillGuardrail, AutofillPresetInput,
    AutofillPresetView, ExecuteFillResult, PendingFillApprovalView, ProposedFillField,
    RedactionShield, RejectFillBody, RequestFillApprovalBody,
};
pub use batches::{
    BatchCoordinator, BatchEvent, BatchPartitionView, BatchSpec, BatchView, BatchWorkload,
    PartitionState,
};
pub use cloud_sync::{
    CloudLeaseView, CloudSyncConfigInput, CloudSyncCoordinator, CloudSyncCounts, CloudSyncProvider,
    CloudSyncRunResult, CloudSyncScopes, CloudSyncStatusView, CompanionMailboxGrant,
    EncryptedMailboxEnvelope, GeneratedVaultKeyView, MailboxEnqueueRequest, MailboxEnqueueResult,
};
pub use companion_sync::{
    ActionDrainOutcome, CompanionSyncCoordinator, DrainQueueRequest, DrainQueueResponse,
    QueuedActionEnvelope, QueuedActionPayload, WorkspaceSnapshotView,
};
pub use cognitive::{
    CognitiveOverviewView, ProactiveCoordinator, ProactiveEventFireResult, ProactiveEventPayload,
    SleepConsolidateRequest, SleepConsolidateResponse, UpdateInitiativeBudgetInput,
};
pub use cookies::{CookieImportResult, CookieOpError};
pub use fingerprint::{FingerprintError, FingerprintReport};
pub use node::{
    all_root_scopes, capabilities_to_scope_list, default_companion_capabilities,
    encode_qr_matrix, parse_companion_scopes, render_terminal_qr, NodeInfoView, NodeMetadata,
    NodeRole,
};
pub use orchestrator::{
    MultiAgentCoordinator, OrchestrateRequest, OrchestrationDetailView, OrchestrationTopology,
    SteerOrchestrationRequest,
};
pub use playbooks::{
    LocatorMissPolicy, PendingHealView, PlaybookInput, PlaybookParameter, PlaybookRunResult,
    PlaybookStep, PlaybookStepTrace, PlaybookView, PromoteHealsRequest, RunPlaybookRequest,
};
pub use proofs::{ClosureTier, HumanGateView, HumanTimeoutPolicy, ProofResult, ProofSpec};
pub use schedule::{
    ObserveSpec, ScheduleError, ScheduleRunRow, ScheduleSpec, ScheduleView, MAX_OBSERVES,
    MAX_POSITIONS, MAX_RULE_BYTES, MAX_SCHEDULE_NAME_BYTES,
};
pub use sessions::{
    InputRealismMode, SessionActResult, SessionAction, SessionError, SessionExpirePolicy,
    SessionHub, SessionNetworkConfigRequest, SessionObservation, SessionObserveRequest,
    SessionOpenSpec, SessionView, StopRecordingRequest,
};
pub use tunnel::{
    StartTunnelRequest, TunnelCoordinator, TunnelError, TunnelProvider, TunnelProviderInfo,
    TunnelStatus,
};
pub use vault::{
    MintedScopedToken, NavigationPolicy, ScopedTokenCapabilitiesInput, ScopedTokenInput,
    ScopedTokenView, VaultSecretInput, VaultSecretView,
};

pub use http::{serve, serve_with_role, ServerHandle};
pub use launch::OpenWindowView;
pub use schedule::ScheduleCoordinator;
pub use service::{ApiError, IdentityInput, ProxyInput, ProxyView, Service};
pub use workflow::{
    ActionRisk, FailureClass, OutputFormat, PendingApproval, ProfileContext, TaskGuardrails,
    TokenUsage,
};
