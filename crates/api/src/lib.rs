//! Local HTTP API and MCP server for Hollow.
//!
//! See [`auth`] for the security model and [`service`] for the operations. This
//! module only assembles the two front ends onto that shared layer.

/// Compatibility namespace re-exporting [`harness`] task/config types and [`HarnessCoordinator`].
pub mod agent {
    pub use crate::harness::*;
}
pub mod api_port;
pub mod appearance;
pub mod archives;
pub mod auth;
pub mod autofill;
pub mod batches;
pub mod cleanip;
pub mod cloud_sync;
pub mod companion_sync;
pub mod cookies;
pub mod fingerprint;
pub mod fleet;
pub mod harness;
pub mod http;
pub mod launch;
pub mod mailbox_worker;
pub mod mcp;
pub mod mcp_clients;
pub mod mcp_forward;
pub mod node;
pub mod panel;
pub mod playbooks;
pub mod proofs;
pub mod redact;
pub mod schedule;
pub mod service;
pub mod sessions;
pub mod sidepanel_extension;
pub mod team;
pub mod theme_extension;
pub mod tunnel;
pub mod vault;
pub mod vault_csv;

pub use archives::{ArchiveExport, ArchiveInspectView, ArchiveOpError, ArchivePathBody};
pub use autofill::{
    ApproveFillBody, AutofillCoordinator, AutofillGuardrail, AutofillPresetInput,
    AutofillPresetView, CardTransactionInput, CardTransactionOutcomeView, ExecuteFillResult,
    PendingFillApprovalView, ProposedFillField, RedactionShield, RejectFillBody,
    RequestFillApprovalBody,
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
pub use cookies::{CookieImportResult, CookieOpError};
pub use fingerprint::{FingerprintError, FingerprintReport};
pub use harness::{
    ActionRisk, AgentConfig, AgentConfigHealth, AgentConfigInput, AgentConfigView, AgentError,
    AgentMirrorFrameView, AgentRunner, ExternalAcpDriver, FailureClass, GrokBuildAcpDriver,
    HarnessConfig, HarnessConfigInput, HarnessConfigView, HarnessCoordinator, HarnessDriver,
    HarnessEngine, HarnessKind, HarnessSource, HarnessStatusView, LocalEndpoint,
    LocalEndpointInput, LocalEndpointView, MinimalBuiltinDriver, NudgeTaskRequest, OutputFormat,
    PendingApproval, ResumeTaskRequest, SiteCredential, TaskEvent, TaskGuardrails, TaskId,
    TaskSpec, TaskState, TaskView, TokenUsage, VisionClipSpec, YieldTaskRequest,
};
pub use http::{serve, serve_with_role, ServerHandle};
pub use launch::OpenWindowView;
pub use node::{
    all_root_scopes, capabilities_to_scope_list, default_companion_capabilities, encode_qr_matrix,
    parse_companion_scopes, render_terminal_qr, NodeInfoView, NodeMetadata, NodeRole,
};
pub use playbooks::{
    export_playbook_readonly_skill, LocatorMissPolicy, PendingHealView, PlaybookInput,
    PlaybookParameter, PlaybookRunResult, PlaybookStep, PlaybookStepTrace, PlaybookView,
    PromoteHealsRequest, RunPlaybookRequest,
};
pub use proofs::{ClosureTier, HumanGateView, HumanTimeoutPolicy, ProofResult, ProofSpec};
pub use schedule::{
    ObserveSpec, ScheduleCoordinator, ScheduleError, ScheduleRunRow, ScheduleSpec, ScheduleView,
    MAX_OBSERVES, MAX_POSITIONS, MAX_RULE_BYTES, MAX_SCHEDULE_NAME_BYTES,
};
pub use service::{ApiError, IdentityInput, ProxyInput, ProxyView, Service};
pub use sessions::{
    ActionJournalEntry, InputRealismMode, SessionActResult, SessionAction, SessionError,
    SessionExpirePolicy, SessionHub, SessionNetworkConfigRequest, SessionObservation,
    SessionObserveRequest, SessionOpenSpec, SessionRiskClass, SessionView, StopRecordingRequest,
};
pub use tunnel::{
    StartTunnelRequest, TunnelCoordinator, TunnelError, TunnelProvider, TunnelProviderInfo,
    TunnelStatus,
};
pub use vault::{
    MintedScopedToken, NavigationPolicy, ScopedTokenCapabilitiesInput, ScopedTokenInput,
    ScopedTokenView, VaultSecretInput, VaultSecretView,
};
pub use vault_csv::{
    AutofillCsvImportResult, CsvDuplicateMode, VaultCsvImportBody, VaultCsvRowIssue,
    VaultSecretsCsvImportResult,
};
