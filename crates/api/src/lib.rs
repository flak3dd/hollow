//! Local HTTP API and MCP server for Hollow.
//!
//! See [`auth`] for the security model and [`service`] for the operations. This
//! module only assembles the two front ends onto that shared layer.

pub mod agent;
pub mod api_port;
pub mod appearance;
pub mod archives;
pub mod auth;
pub mod batches;
pub mod cookies;
pub mod fingerprint;
pub mod http;
pub mod launch;
pub mod mcp;
pub mod mcp_clients;
pub mod mcp_forward;
pub mod panel;
pub mod playbooks;
pub mod proofs;
pub mod redact;
pub mod schedule;
pub mod service;
pub mod sessions;
pub mod theme_extension;
pub mod vault;
pub mod workflow;

pub use agent::{
    AgentConfig, AgentConfigHealth, AgentConfigInput, AgentConfigView, AgentError, AgentRunner,
    LocalEndpoint, LocalEndpointInput, LocalEndpointView, ResumeTaskRequest, SiteCredential,
    TaskEvent, TaskId, TaskSpec, TaskState, TaskView,
};
pub use archives::{ArchiveExport, ArchiveInspectView, ArchiveOpError, ArchivePathBody};
pub use batches::{
    BatchCoordinator, BatchEvent, BatchPartitionView, BatchSpec, BatchView, BatchWorkload,
    PartitionState,
};
pub use cookies::{CookieImportResult, CookieOpError};
pub use fingerprint::{FingerprintError, FingerprintReport};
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
pub use vault::{
    MintedScopedToken, NavigationPolicy, ScopedTokenCapabilitiesInput, ScopedTokenInput,
    ScopedTokenView, VaultSecretInput, VaultSecretView,
};

pub use http::{serve, ServerHandle};
pub use schedule::ScheduleCoordinator;
pub use service::{ApiError, IdentityInput, ProxyInput, ProxyView, Service};
