//! MCP tool argument and helper types.

use super::*;

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ByStringId {
    pub id: String,
}

#[derive(Debug, Clone, Default, serde::Deserialize, schemars::JsonSchema)]
pub struct TestProxyArgs {
    /// Saved proxy UUID to probe (optional when `proxy` draft is supplied).
    #[serde(default)]
    pub id: Option<String>,
    /// Optional draft configuration to probe (or override on a saved proxy).
    #[serde(default)]
    pub proxy: Option<ProxyInput>,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct CoherenceAuditArgs {
    /// The profile's id, as returned by `list_profiles`.
    pub id: String,
    /// Include `https://amiunique.org/fingerprint` verification in the audit (default: true).
    #[serde(default)]
    pub include_amiunique: Option<bool>,
    /// Optional payment card preset ID or alias to evaluate against this profile (`G8`–`G10` + `CardTerm`).
    #[serde(default)]
    pub card_id: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Deserialize, schemars::JsonSchema)]
pub struct ListCardTransactionsArgs {
    /// Optional profile ID filter.
    #[serde(default)]
    pub profile_id: Option<String>,
    /// Optional card preset ID or alias filter.
    #[serde(default)]
    pub card_id: Option<String>,
    /// Maximum number of rows to return (`1..=200`, default `50`).
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ResetCardCooldownArgs {
    /// Card preset UUID or alias (`@vault:card:<alias>` or `<alias>`).
    pub card_id: String,
    /// Optional profile ID associated with the cooldown reset.
    #[serde(default)]
    pub profile_id: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct CompileTaskPlaybookArgs {
    /// Task UUID to compile into a deterministic `Tier 3` Playbook.
    pub task_id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ProfileAgentNotesArgs {
    pub profile_id: String,
    /// When supplied, replaces the profile's `GROK.md` site notes; omit to read current notes.
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct CoherenceHistoryArgs {
    /// The profile's id, as returned by `list_profiles`.
    pub id: String,
    /// Maximum number of runs to return (1..=100, default 20).
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct InspectCookiesArgs {
    /// Raw Netscape `cookies.txt` or JSON cookie array text.
    pub content: String,
    /// When true, includes `sanitizedNetscape` with expired and WAF cookies removed.
    #[serde(default)]
    pub strip_waf: bool,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct SetProfileLifecycleArgs {
    /// The profile's id, as returned by `list_profiles`.
    pub id: String,
    /// Target lifecycle state (`quarantined`, `warming`, `ready`, `cooldown`, `burned`).
    pub state: hollow_core::ProfileLifecycleState,
    /// Cooldown duration in minutes when `state` is `cooldown` (default 30).
    #[serde(default)]
    pub cooldown_minutes: Option<u64>,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct BySessionId {
    pub session_id: String,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ResumeTaskArgs {
    pub id: String,
    #[serde(default)]
    pub operator_note: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct UpdateVaultSecretArgs {
    pub id: String,
    #[serde(flatten)]
    pub secret: crate::vault::VaultSecretInput,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct OpenSessionArgs {
    pub profile_id: String,
    #[serde(default)]
    pub spec: Option<crate::sessions::SessionOpenSpec>,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct CloseSessionArgs {
    pub session_id: String,
    #[serde(default)]
    pub stop_browser: Option<bool>,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct SessionObserveArgs {
    pub session_id: String,
    #[serde(default)]
    pub options: Option<crate::sessions::SessionObserveRequest>,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct SessionActArgs {
    pub session_id: String,
    pub action: crate::sessions::SessionAction,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct SessionWatchNetworkArgs {
    pub session_id: String,
    #[serde(flatten)]
    pub config: crate::sessions::SessionNetworkConfigRequest,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct SessionReadNetworkArgs {
    pub session_id: String,
    #[serde(default)]
    pub clear: bool,
    /// Optional case-insensitive URL substring filter (e.g. `"/api/orders"` or `"graphql"`).
    #[serde(default)]
    pub url_contains: Option<String>,
    /// When `true`, returns only JSON/GraphQL XHR & fetch responses.
    #[serde(default)]
    pub json_only: bool,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct SessionStopRecordingArgs {
    pub session_id: String,
    #[serde(flatten)]
    pub request: crate::sessions::StopRecordingRequest,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct UpdatePlaybookArgs {
    pub id: String,
    #[serde(flatten)]
    pub playbook: crate::playbooks::PlaybookInput,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct RunPlaybookArgs {
    pub profile_id: String,
    pub playbook_id: String,
    #[serde(default)]
    pub request: Option<crate::playbooks::RunPlaybookRequest>,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct PromotePlaybookHealsArgs {
    pub id: String,
    #[serde(default)]
    pub heal_ids: Vec<String>,
}

/// Cookie file content to import into a profile.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ImportCookies {
    /// The profile's id, as returned by `list_profiles`.
    pub id: String,
    /// Raw Netscape `cookies.txt` or JSON cookie-array text.
    pub content: String,
}

/// One cookie to remove, identified by name and domain.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct DeleteCookie {
    /// The profile's id, as returned by `list_profiles`.
    pub id: String,
    /// Cookie name.
    pub name: String,
    /// Cookie host, without a leading dot.
    pub domain: String,
}

/// Export a profile's cookie jar.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ExportCookies {
    /// The profile's id, as returned by `list_profiles`.
    pub id: String,
    /// `netscape` or `json`.
    #[serde(default = "default_cookie_export_format")]
    pub format: String,
}

fn default_cookie_export_format() -> String {
    "json".into()
}

/// Arguments naming a proxy. A struct rather than a bare `String` so the schema
/// has a description for the id, which is the one field a model will otherwise
/// fill with a proxy's *name*.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ByProxyId {
    /// The proxy's id, as returned by `list_proxies`.
    pub id: String,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ByIdentityId {
    /// The identity's id, as returned by `list_identities`.
    pub id: String,
}

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ReplaceIdentity {
    /// The identity to replace.
    pub id: String,
    #[serde(flatten)]
    pub identity: IdentityInput,
}

/// Arguments naming a profile and choosing how it starts.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ByProfile {
    /// The profile's id, as returned by `list_profiles`.
    pub id: String,
    /// Load the generated theme extension. Requires a vendored engine, and
    /// fails with an explanation rather than launching unthemed when there is
    /// not one.
    #[serde(default)]
    pub themed: bool,
}

/// Arguments naming a profile.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ByProfileId {
    /// The profile's id, as returned by `list_profiles`.
    pub id: String,
}

/// A task to run on a profile.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct RunTask {
    /// The profile's id, as returned by `list_profiles`.
    pub id: String,
    #[serde(flatten)]
    pub spec: crate::agent::TaskSpec,
    /// Wait for the task to finish before answering. Defaults to true; pass
    /// false to start it and poll `get_task` instead.
    #[serde(default)]
    pub wait: Option<bool>,
}

/// Arguments naming a task.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ByTaskId {
    /// The task's id, as returned by `run_task`.
    pub id: String,
}

/// A full replacement configuration, keyed by id.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ReplaceProxy {
    /// The proxy to replace.
    pub id: String,
    #[serde(flatten)]
    pub proxy: ProxyInput,
}

/// A profile to change, identified by id.
///
/// Flattened rather than nested, to match `ReplaceProxy`: a model reading the
/// schema sees `name` and `settings` as fields of the tool's arguments, not as
/// a field of a sub-object it has to know to unwrap first.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct UpdateProfile {
    /// The profile to change, as returned by `list_profiles`.
    pub id: String,
    #[serde(flatten)]
    pub spec: ProfileSpec,
}
