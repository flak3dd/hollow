//! Local HTTP API and MCP server for Hollow.
//!
//! See [`auth`] for the security model and [`service`] for the operations. This
//! module only assembles the two front ends onto that shared layer.

pub mod agent;
pub mod appearance;
pub mod archives;
pub mod auth;
pub mod cookies;
pub mod fingerprint;
pub mod http;
pub mod launch;
pub mod mcp;
pub mod panel;
pub mod service;
pub mod theme_extension;

pub use agent::{
    AgentConfig, AgentConfigInput, AgentConfigView, AgentError, AgentRunner, LocalEndpoint,
    LocalEndpointInput, LocalEndpointView, SiteCredential, TaskId, TaskSpec, TaskState, TaskView,
};
pub use archives::{ArchiveExport, ArchiveInspectView, ArchiveOpError, ArchivePathBody};
pub use cookies::{CookieImportResult, CookieOpError};
pub use fingerprint::{FingerprintError, FingerprintReport};

pub use http::{serve, ServerHandle};
pub use service::{ApiError, IdentityInput, PersonaInput, ProxyInput, ProxyView, Service};
