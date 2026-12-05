//! Worker-scoped MCP server (`hollow-mcp --mode=worker`).
//!
//! Mounted inside Seatbelt-confined external agent harnesses (`grok agent stdio`,
//! `grok -p`, or external ACP CLIs). Unlike the 70-tool operator [`super::Toolset`]:
//!
//! 1. **Zero direct database or Keychain access:** forwards exclusively over loopback
//!    HTTP via [`crate::mcp_forward::ApiForward`] using a scoped bearer token and
//!    `X-Hollow-Lease-Id`, so `hollow.db` and `api.token` stay outside the worker's
//!    filesystem sandbox.
//! 2. **Strict single-profile pin:** every profile-scoped call is pinned to
//!    [`WorkerScope::profile_id`]; attempts to target another profile are rejected.
//! 3. **No recursive or destructive tools:** omits `run_task`, `start_batch`,
//!    `delete_profile`, `export_cookies`, `export_profile`, `promote_playbook_heals`,
//!    and vault mutation tools.

use hollow_core::ProfileId;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, Implementation, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{tool, tool_router, ErrorData as McpError, RoleServer, ServerHandler, ServiceExt};
use serde::Deserialize;
use serde_json::json;

use super::args::{
    BySessionId, SessionActArgs, SessionObserveArgs, SessionReadNetworkArgs,
    SessionWatchNetworkArgs,
};
use super::errors::{ok, ok_observation};
use super::tool_failure_as_result;
use crate::mcp_forward::ApiForward;

/// Capability boundary binding a worker MCP server to a single profile and session lease.
#[derive(Debug, Clone)]
pub struct WorkerScope {
    pub profile_id: ProfileId,
    pub default_session_id: Option<String>,
    pub lease_id: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
pub struct WorkerOpenSessionArgs {
    /// Optional profile id; if supplied, must match the worker's assigned profile.
    #[serde(default)]
    pub profile_id: Option<String>,
    #[serde(default)]
    pub spec: Option<crate::sessions::SessionOpenSpec>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct WorkerReplayTraceArgs {
    /// Playbook id to execute deterministically (`0` tokens).
    pub playbook_id: String,
    #[serde(default)]
    pub request: Option<crate::playbooks::RunPlaybookRequest>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct WorkerProposeHealArgs {
    pub playbook_id: String,
    pub step_index: usize,
    pub original_locator: String,
    pub proposed_locator: String,
    #[serde(default)]
    pub matched_role: String,
    #[serde(default)]
    pub matched_name: String,
    #[serde(default)]
    pub observed_url: String,
}

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
pub struct WorkerCoherenceArgs {
    #[serde(default)]
    pub include_amiunique: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct WorkerRequestHumanArgs {
    /// Gate kind: `"captcha"`, `"three_ds"`, `"two_factor"`, or `"human_verification"`.
    #[serde(default)]
    pub kind: Option<String>,
    /// Clear instruction telling the operator what to complete in the open browser window before clicking Resume.
    pub reason: String,
}

#[derive(Debug, Clone, Deserialize, serde::Serialize, schemars::JsonSchema)]
pub struct WorkerAutofillField {
    pub selector: String,
    pub label: String,
    pub preset_key: String,
    #[serde(default)]
    pub frame_origin: Option<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct WorkerAutofillRequestArgs {
    pub preset_alias: String,
    pub origin: String,
    #[serde(default)]
    pub form_action: Option<String>,
    #[serde(default)]
    pub frame_origin: Option<String>,
    #[serde(default)]
    pub visible_total: Option<String>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub fields: Vec<WorkerAutofillField>,
}

#[derive(Clone)]
pub struct WorkerToolset {
    scope: WorkerScope,
    api: ApiForward,
    tool_router: ToolRouter<Self>,
}

impl WorkerToolset {
    pub fn new(scope: WorkerScope, api: ApiForward) -> Self {
        Self {
            scope,
            api,
            tool_router: Self::worker_router(),
        }
    }

    /// Sorted `(name, description)` list of the 12 worker-allowed MCP tools.
    pub fn worker_tool_catalog() -> Vec<(String, String)> {
        let mut tools: Vec<(String, String)> = Self::worker_router()
            .list_all()
            .into_iter()
            .map(|t| {
                (
                    t.name.to_string(),
                    t.description.map(|d| d.to_string()).unwrap_or_default(),
                )
            })
            .collect();
        tools.sort_by(|a, b| a.0.cmp(&b.0));
        tools
    }

    fn verify_session_allowed(&self, session_id: &str) -> Result<(), McpError> {
        if let Some(ref pinned_sid) = self.scope.default_session_id {
            if session_id.trim() != pinned_sid {
                return Err(McpError::invalid_params(
                    format!(
                        "worker is pinned to session {pinned_sid}; refusing access to {session_id}"
                    ),
                    None,
                ));
            }
        }
        Ok(())
    }
}

impl ServerHandler for WorkerToolset {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::default();
        info.capabilities = ServerCapabilities::builder().enable_tools().build();
        info.server_info = Implementation::new("hollow-mcp-worker", env!("CARGO_PKG_VERSION"));
        let session_hint = self
            .scope
            .default_session_id
            .as_deref()
            .map(|s| format!(" Active session_id: {s}."))
            .unwrap_or_else(|| " Call open_session first to acquire a session_id.".into());
        info.instructions = Some(format!(
            "Hollow browser worker scoped exclusively to profile {}.{} Use session_observe (compact_delta=true after the first step) and session_act to drive the browser. Use list_vault_secrets to discover opaque {{{{secret:alias.field}}}} handles — plaintext secrets are never exposed. Never submit payments, transfers, or destructive actions without operator confirmation.",
            self.scope.profile_id, session_hint
        ));
        info
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult {
            tools: self.tool_router.list_all(),
            ..Default::default()
        })
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.tool_router.get(name).cloned()
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let tcc = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        tool_failure_as_result(self.tool_router.call(tcc).await)
    }
}

#[tool_router(router = worker_router)]
impl WorkerToolset {
    /// Opens or attaches to the worker's assigned profile browser session.
    #[tool]
    pub async fn open_session(
        &self,
        Parameters(args): Parameters<WorkerOpenSessionArgs>,
    ) -> Result<CallToolResult, McpError> {
        if let Some(ref raw_pid) = args.profile_id {
            let trimmed = raw_pid.trim();
            if !trimmed.is_empty() && trimmed != self.scope.profile_id.to_string() {
                return Err(McpError::invalid_params(
                    format!(
                        "worker is locked to profile {}; cross-profile open_session refused",
                        self.scope.profile_id
                    ),
                    None,
                ));
            }
        }
        if let Some(ref sid) = self.scope.default_session_id {
            let view: serde_json::Value = self.api.get(&format!("/sessions/{sid}")).await?;
            return ok(view);
        }
        let path = format!("/profiles/{}/sessions", self.scope.profile_id);
        let view: serde_json::Value = self.api.post(&path, args.spec.as_ref()).await?;
        ok(view)
    }

    /// Reads the status, current URL, and remaining action budget of the active session.
    #[tool]
    pub async fn get_session(
        &self,
        Parameters(args): Parameters<BySessionId>,
    ) -> Result<CallToolResult, McpError> {
        self.verify_session_allowed(&args.session_id)?;
        let view: serde_json::Value = self
            .api
            .get(&format!("/sessions/{}", args.session_id))
            .await?;
        ok(view)
    }

    /// Observes the active browser tab, returning interactive `Ref` handles and an epoch `snapshot_id`.
    #[tool]
    pub async fn session_observe(
        &self,
        Parameters(args): Parameters<SessionObserveArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.verify_session_allowed(&args.session_id)?;
        let obs: serde_json::Value = self
            .api
            .post(
                &format!("/sessions/{}/observe", args.session_id),
                args.options.as_ref(),
            )
            .await?;
        ok_observation(obs)
    }

    /// Executes one typed browser action (`navigate`, `click`, `fill`, `press`, `select`, `toggle`, `hover`, `scroll`, `wait`, `switch_tab`, `new_tab`, `close_tab`, `upload_file`, `handle_dialog`, `extract`, `screenshot`).
    #[tool]
    pub async fn session_act(
        &self,
        Parameters(args): Parameters<SessionActArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.verify_session_allowed(&args.session_id)?;
        let res: serde_json::Value = self
            .api
            .post(
                &format!("/sessions/{}/act", args.session_id),
                Some(&args.action),
            )
            .await?;
        ok(res)
    }

    /// Lists open tabs in the worker's browser session.
    #[tool]
    pub async fn session_tabs(
        &self,
        Parameters(args): Parameters<BySessionId>,
    ) -> Result<CallToolResult, McpError> {
        self.verify_session_allowed(&args.session_id)?;
        let tabs: serde_json::Value = self
            .api
            .get(&format!("/sessions/{}/tabs", args.session_id))
            .await?;
        ok(tabs)
    }

    /// Configures filtered HTTP/JSON network capture and URL blocking on the session.
    #[tool]
    pub async fn session_watch_network(
        &self,
        Parameters(args): Parameters<SessionWatchNetworkArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.verify_session_allowed(&args.session_id)?;
        let view: serde_json::Value = self
            .api
            .post(
                &format!("/sessions/{}/network/watch", args.session_id),
                Some(&args.config),
            )
            .await?;
        ok(view)
    }

    /// Reads captured (secret-scrubbed) network entries from the session tap.
    #[tool]
    pub async fn session_read_network(
        &self,
        Parameters(args): Parameters<SessionReadNetworkArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.verify_session_allowed(&args.session_id)?;
        let mut path = format!(
            "/sessions/{}/network/entries?clear={}&json_only={}",
            args.session_id, args.clear, args.json_only
        );
        if let Some(sub) = args
            .url_contains
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let encoded: String = sub
                .bytes()
                .flat_map(|b| {
                    if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/') {
                        vec![b as char]
                    } else {
                        format!("%{b:02X}").chars().collect()
                    }
                })
                .collect();
            path.push_str(&format!("&url_contains={encoded}"));
        }
        let entries: serde_json::Value = self.api.get(&path).await?;
        ok(entries)
    }

    /// Lists completed browser downloads in the profile's `task-downloads/` directory with byte sizes and SHA-256 checksums.
    #[tool]
    pub async fn session_downloads(
        &self,
        Parameters(args): Parameters<BySessionId>,
    ) -> Result<CallToolResult, McpError> {
        self.verify_session_allowed(&args.session_id)?;
        let entries: serde_json::Value = self
            .api
            .get(&format!("/sessions/{}/downloads", args.session_id))
            .await?;
        ok(entries)
    }

    /// Lists available vault secret aliases and opaque `{{secret:alias.field}}` handles (never plaintext values).
    #[tool]
    pub async fn list_vault_secrets(&self) -> Result<CallToolResult, McpError> {
        let list: serde_json::Value = self.api.get("/vault/secrets").await?;
        ok(list)
    }

    /// Requests operator approval to autofill an OOPIF payment/identity/login preset on the current page.
    #[tool]
    pub async fn request_autofill(
        &self,
        Parameters(args): Parameters<WorkerAutofillRequestArgs>,
    ) -> Result<CallToolResult, McpError> {
        let payload = json!({
            "preset_alias": args.preset_alias,
            "origin": args.origin,
            "profile_id": self.scope.profile_id,
            "form_action": args.form_action,
            "frame_origin": args.frame_origin,
            "visible_total": args.visible_total,
            "currency": args.currency,
            "fields": args.fields,
        });
        let approval: serde_json::Value = self
            .api
            .post("/autofill/approvals/request", Some(&payload))
            .await?;
        ok(approval)
    }

    /// Replays a saved compiled Playbook trace deterministically (`0` LLM tokens) on the assigned profile.
    #[tool]
    pub async fn replay_trace(
        &self,
        Parameters(args): Parameters<WorkerReplayTraceArgs>,
    ) -> Result<CallToolResult, McpError> {
        let path = format!(
            "/profiles/{}/playbooks/{}/run",
            self.scope.profile_id, args.playbook_id
        );
        let res: serde_json::Value = self.api.post_long(&path, args.request.as_ref()).await?;
        ok(res)
    }

    /// Submits a candidate selector repair into `pending_heals` quarantine for operator promotion (never mutates saved steps).
    #[tool]
    pub async fn propose_playbook_heal(
        &self,
        Parameters(args): Parameters<WorkerProposeHealArgs>,
    ) -> Result<CallToolResult, McpError> {
        let path = format!("/playbooks/{}/propose-heal", args.playbook_id);
        let body = json!({
            "step_index": args.step_index,
            "original_locator": args.original_locator,
            "proposed_locator": args.proposed_locator,
            "matched_role": args.matched_role,
            "matched_name": args.matched_name,
            "observed_url": args.observed_url,
        });
        let res: serde_json::Value = self.api.post(&path, Some(&body)).await?;
        ok(res)
    }

    /// Runs the 38-check, 10-gate coherence audit on the worker's assigned profile.
    #[tool]
    pub async fn profile_coherence_audit(
        &self,
        Parameters(args): Parameters<WorkerCoherenceArgs>,
    ) -> Result<CallToolResult, McpError> {
        let include = args.include_amiunique.unwrap_or(false);
        let path = format!(
            "/profiles/{}/coherence?include_amiunique={include}",
            self.scope.profile_id
        );
        let res: serde_json::Value = self.api.post(&path, None::<&()>).await?;
        ok(res)
    }

    /// Pauses automation in `Needs You` mode (`TaskState::AwaitingHuman`) while keeping the browser open so the human operator can complete a CAPTCHA, Cloudflare Turnstile, 3D Secure step-up, or email/SMS OTP verification and click Resume.
    #[tool]
    pub async fn request_human(
        &self,
        Parameters(args): Parameters<WorkerRequestHumanArgs>,
    ) -> Result<CallToolResult, McpError> {
        let kind = args
            .kind
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("human_verification");
        ok(json!({
            "status": "awaiting_human",
            "kind": kind,
            "reason": args.reason,
            "message": "Paused for human operator verification. The operator will complete the step in the open browser window and click Resume."
        }))
    }
}

pub async fn serve_worker_stdio(scope: WorkerScope, api: ApiForward) -> Result<(), McpError> {
    let running = WorkerToolset::new(scope, api)
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|e| McpError::internal_error(format!("worker mcp handshake failed: {e}"), None))?;
    running
        .waiting()
        .await
        .map(|_| ())
        .map_err(|e| McpError::internal_error(format!("worker mcp transport ended: {e}"), None))
}

#[cfg(test)]
mod worker_tests {
    use super::*;

    #[test]
    fn worker_catalog_exposes_only_safe_substrate_tools() {
        let catalog = WorkerToolset::worker_tool_catalog();
        let names: Vec<&str> = catalog.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names.len(), 14, "unexpected worker catalog: {names:?}");
        assert!(names.contains(&"session_downloads"));
        assert!(names.contains(&"request_human"));
        for forbidden in [
            "run_task",
            "start_batch",
            "delete_profile",
            "export_cookies",
            "export_profile",
            "create_vault_secret",
            "delete_vault_secret",
            "promote_playbook_heals",
            "create_proxy",
            "delete_proxy",
        ] {
            assert!(
                !names.contains(&forbidden),
                "worker MCP must never expose {forbidden}"
            );
        }
    }
}
