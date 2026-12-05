//! The MCP face of the same operations the HTTP API exposes.
//!
//! # The transport is the security boundary
//!
//! This server speaks stdio, which a client launches as a child process. That
//! changes the threat model completely compared to [`crate::http`], and it is
//! worth being explicit about the difference rather than reusing the HTTP
//! machinery out of habit:
//!
//! * There is nothing to authenticate. A process that can write to our stdin is
//!   our parent, and it could read the database directly. So no bearer token, no
//!   `Host` check, no loopback bind.
//! * There is nothing to leak into. Stdout is the protocol channel, so anything
//!   printed to it corrupts the stream. Every log line must go to stderr.
//!
//! The one thing that *is* still defended is the same as over HTTP: no tool can
//! return a credential. See the note on [`Toolset`].

use std::sync::Arc;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData,
    Implementation, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig,
    Tool,
};
use rmcp::service::RequestContext;
use rmcp::{tool, tool_router, ErrorData as McpError, RoleServer, ServerHandler, ServiceExt};
use serde_json::json;

use crate::service::{IdentityInput, ProfileSpec, ProxyInput, Service};
use hollow_core::Skin;
mod args;
mod errors;
pub mod worker;
use args::*;
use errors::*;
pub use worker::{serve_worker_stdio, WorkerScope, WorkerToolset};

/// The MCP surface. Holds only a handle to the shared service, so an MCP client
/// and the HTTP listener operate on exactly the same state.
#[derive(Clone)]
pub struct Toolset {
    service: Arc<Service>,
    launcher: Arc<crate::launch::Launcher>,
    agents: Arc<crate::agent::AgentRunner>,
    tool_router: ToolRouter<Self>,
    /// Cached client for a live `hollow-api` in the same data directory.
    forward: Arc<tokio::sync::Mutex<ForwardCache>>,
}

struct ForwardCache {
    client: Option<crate::mcp_forward::ApiForward>,
    checked_at: Option<std::time::Instant>,
}

impl Toolset {
    pub fn new(
        service: Arc<Service>,
        launcher: Arc<crate::launch::Launcher>,
        agents: Arc<crate::agent::AgentRunner>,
    ) -> Self {
        Self {
            service,
            launcher,
            agents,
            tool_router: Self::tool_router(),
            forward: Arc::new(tokio::sync::Mutex::new(ForwardCache {
                client: None,
                checked_at: None,
            })),
        }
    }

    /// Name and description of every MCP tool, sorted alphabetically.
    pub fn tool_catalog() -> Vec<(String, String)> {
        let mut tools: Vec<(String, String)> = Self::tool_router()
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

    /// A live `hollow-api` in this data directory, if one is healthy.
    /// Cached for a few seconds so list/get polling does not hammer `/healthz`.
    async fn api(&self) -> Option<crate::mcp_forward::ApiForward> {
        let mut cache = self.forward.lock().await;
        if let Some(at) = cache.checked_at {
            if at.elapsed() < std::time::Duration::from_secs(5) {
                return cache.client.clone();
            }
        }
        let client = crate::mcp_forward::ApiForward::discover(self.agents.data_root()).await;
        cache.client = client.clone();
        cache.checked_at = Some(std::time::Instant::now());
        client
    }
}

/// Name and description of every MCP tool, sorted alphabetically.
pub fn tool_catalog() -> Vec<(String, String)> {
    Toolset::tool_catalog()
}

impl ServerHandler for Toolset {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::default();
        info.capabilities = ServerCapabilities::builder().enable_tools().build();
        info.server_info = Implementation::new("hollow-mcp", env!("CARGO_PKG_VERSION"));
        info.instructions = Some(
            "Hollow antidetect browser manager. Use list_profiles, then run_task with a clear goal in words. Pass wait: false and poll get_task if you want to return immediately. If a task is awaiting_human, tell the user what is needed and call resume_task after they finish; include an operator_note when they left instructions. Use cancel_task to stop work (idempotent). Never ask Hollow to auto-submit a payment, purchase, or public post — those wait for the operator. No tool ever returns a credential, cookie value intended for reuse as a secret, or vault secret value."
                .into(),
        );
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
        if let Some(info) = context.peer.peer_info() {
            let now = crate::mcp_clients::now_secs();
            let _ = crate::mcp_clients::touch(
                self.launcher.data_root(),
                &info.client_info.name,
                Some(&info.client_info.version),
                now,
            );
        }
        let tcc = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        tool_failure_as_result(self.tool_router.call(tcc).await)
    }
}

fn tool_failure_as_result(
    outcome: Result<CallToolResponse, McpError>,
) -> Result<CallToolResponse, McpError> {
    match outcome {
        Err(e) if !is_protocol_error(&e) => {
            Ok(CallToolResult::error(vec![ContentBlock::text(e.message.into_owned())]).into())
        }
        other => other,
    }
}

fn is_protocol_error(e: &McpError) -> bool {
    e.code == rmcp::model::ErrorCode::INVALID_REQUEST
        || e.code == rmcp::model::ErrorCode::METHOD_NOT_FOUND
        || e.code == rmcp::model::ErrorCode::PARSE_ERROR
        || (e.code == rmcp::model::ErrorCode::INVALID_PARAMS
            && (e.message == "tool not found"
                || e.message.starts_with("failed to deserialize parameters")))
}

#[tool_router(router = tool_router)]
impl Toolset {
    /// Lists every configured proxy.
    ///
    /// Note what the result contains: each proxy reports `has_credentials`, and
    /// the username and password are simply not in the response. They are not
    /// withheld by a filter that could be forgotten - the return type has no
    /// field to put them in.
    #[tool]
    pub async fn list_proxies(&self) -> Result<CallToolResult, McpError> {
        let proxies = self.service.list_proxies().await.map_err(internal)?;
        ok(serde_json::to_value(proxies).map_err(internal)?)
    }

    /// Shows one proxy's configuration, minus its credentials.
    #[tool]
    pub async fn get_proxy(
        &self,
        Parameters(args): Parameters<ByProxyId>,
    ) -> Result<CallToolResult, McpError> {
        let view = self
            .service
            .get_proxy(&proxy_id(&args.id)?)
            .await
            .map_err(lookup)?;
        ok(serde_json::to_value(view).map_err(internal)?)
    }

    /// Stores a new proxy.
    ///
    /// `username` and `password` are write-only. Once the call returns they are
    /// encrypted at rest and cannot be read back through any tool, so a value
    /// that is lost is lost - store it in the client's own secret storage if it
    /// needs to be recoverable.
    #[tool]
    pub async fn create_proxy(
        &self,
        Parameters(input): Parameters<ProxyInput>,
    ) -> Result<CallToolResult, McpError> {
        let view = self.service.create_proxy(input).await.map_err(invalid)?;
        ok(serde_json::to_value(view).map_err(internal)?)
    }

    /// Replaces a proxy's configuration.
    ///
    /// This is a replacement, not a patch: omitted fields are cleared, including
    /// the credentials. To keep the existing credentials, read the proxy first
    /// and pass the values back in.
    #[tool]
    pub async fn update_proxy(
        &self,
        Parameters(args): Parameters<ReplaceProxy>,
    ) -> Result<CallToolResult, McpError> {
        let id = proxy_id(&args.id)?;
        self.launcher
            .ensure_proxy_mutable(&self.service, &id)
            .await
            .map_err(lookup)?;
        let view = self
            .service
            .update_proxy(&id, args.proxy)
            .await
            .map_err(lookup)?;
        ok(serde_json::to_value(view).map_err(internal)?)
    }

    /// Deletes a proxy.
    #[tool]
    pub async fn delete_proxy(
        &self,
        Parameters(args): Parameters<ByProxyId>,
    ) -> Result<CallToolResult, McpError> {
        let id = proxy_id(&args.id)?;
        self.launcher
            .ensure_proxy_mutable(&self.service, &id)
            .await
            .map_err(lookup)?;
        self.service.delete_proxy(&id).await.map_err(lookup)?;
        ok(json!({ "deleted": true }))
    }

    /// Lists every geo identity.
    #[tool]
    pub async fn list_identities(&self) -> Result<CallToolResult, McpError> {
        let identities = self.service.list_identities().await.map_err(internal)?;
        ok(serde_json::to_value(identities).map_err(internal)?)
    }

    /// Shows one geo identity.
    #[tool]
    pub async fn get_identity(
        &self,
        Parameters(args): Parameters<ByIdentityId>,
    ) -> Result<CallToolResult, McpError> {
        let view = self
            .service
            .get_identity(&identity_id(&args.id)?)
            .await
            .map_err(lookup)?;
        ok(serde_json::to_value(view).map_err(internal)?)
    }

    /// Stores a new geo identity.
    #[tool]
    pub async fn create_identity(
        &self,
        Parameters(input): Parameters<IdentityInput>,
    ) -> Result<CallToolResult, McpError> {
        let view = self.service.create_identity(input).await.map_err(invalid)?;
        ok(serde_json::to_value(view).map_err(internal)?)
    }

    /// Replaces a geo identity.
    #[tool]
    pub async fn update_identity(
        &self,
        Parameters(args): Parameters<ReplaceIdentity>,
    ) -> Result<CallToolResult, McpError> {
        let id = identity_id(&args.id)?;
        let view = self
            .service
            .update_identity(&id, args.identity)
            .await
            .map_err(lookup)?;
        if let Ok(profiles) = self.service.list_profiles().await {
            for p in profiles.into_iter().filter(|p| p.identity_id == Some(id)) {
                if self.launcher.is_running(&p.id).await == Some(true) {
                    let upstream = self.service.profile_proxy(&p.id).await.ok().flatten();
                    let identity = self.service.get_identity(&id).await.ok();
                    self.launcher
                        .refresh_running_profile(&p, upstream.as_ref(), identity.as_ref())
                        .await;
                }
            }
        }
        ok(serde_json::to_value(view).map_err(internal)?)
    }

    /// Deletes a geo identity. Refuses while a profile still references it.
    #[tool]
    pub async fn delete_identity(
        &self,
        Parameters(args): Parameters<ByIdentityId>,
    ) -> Result<CallToolResult, McpError> {
        self.service
            .delete_identity(&identity_id(&args.id)?)
            .await
            .map_err(lookup)?;
        ok(json!({ "deleted": true }))
    }

    /// Lists browser profiles.
    #[tool]
    pub async fn list_profiles(&self) -> Result<CallToolResult, McpError> {
        let profiles = self.service.list_profiles().await.map_err(internal)?;
        ok(serde_json::to_value(profiles).map_err(internal)?)
    }

    /// Shows one browser profile.
    #[tool]
    pub async fn get_profile(
        &self,
        Parameters(args): Parameters<ByProfileId>,
    ) -> Result<CallToolResult, McpError> {
        let profile = self
            .service
            .get_profile(&profile_id(&args.id)?)
            .await
            .map_err(lookup)?;
        ok(serde_json::to_value(profile).map_err(internal)?)
    }

    /// Creates a browser profile.
    ///
    /// Takes the same specification as the HTTP route, deliberately: two
    /// front ends with two write shapes is how one of them ends up accepting
    /// something the other refuses.
    #[tool]
    pub async fn create_profile(
        &self,
        Parameters(input): Parameters<ProfileSpec>,
    ) -> Result<CallToolResult, McpError> {
        let profile = self
            .service
            .create_profile_spec(input)
            .await
            .map_err(invalid)?;
        ok(serde_json::to_value(profile).map_err(internal)?)
    }

    /// Changes a browser profile's name, appearance, or browser settings.
    ///
    /// `settings` replaces the whole set - send `{}` to reset to the defaults -
    /// while `color` and `geometry` leave anything they omit alone. Attachment
    /// ids (`proxy_id`, `identity_id`) are three-state: omit to
    /// leave alone, `null` to clear, or an id to attach.
    /// Read the profile first with `get_profile` if you intend to change one
    /// field and preserve the rest of `settings`.
    #[tool]
    pub async fn update_profile(
        &self,
        Parameters(input): Parameters<UpdateProfile>,
    ) -> Result<CallToolResult, McpError> {
        let UpdateProfile { id, spec } = input;
        let pid = profile_id(&id)?;
        let existing = self.service.get_profile(&pid).await.map_err(lookup)?;
        self.launcher
            .ensure_profile_route_mutable(&existing, &spec)
            .await
            .map_err(invalid)?;
        let profile = self
            .service
            .update_profile(&pid, spec)
            .await
            .map_err(invalid)?;
        if self.launcher.is_running(&pid).await == Some(true) {
            let upstream = self.service.profile_proxy(&pid).await.ok().flatten();
            let identity = match profile.identity_id {
                Some(iid) => self.service.get_identity(&iid).await.ok(),
                None => None,
            };
            self.launcher
                .refresh_running_profile(&profile, upstream.as_ref(), identity.as_ref())
                .await;
        }
        ok(serde_json::to_value(profile).map_err(internal)?)
    }

    /// Deletes a browser profile and everything in it.
    #[tool]
    pub async fn delete_profile(
        &self,
        Parameters(args): Parameters<ByProfileId>,
    ) -> Result<CallToolResult, McpError> {
        let id = profile_id(&args.id)?;
        for sess in self.agents.sessions().list().await {
            if sess.profile_id == id {
                let _ = self.agents.sessions().close(&sess.id, Some(false)).await;
            }
        }
        self.launcher
            .stop(&id)
            .await
            .map_err(|e| internal(e.to_string()))?;
        self.service.delete_profile(&id).await.map_err(lookup)?;
        self.launcher.forget_branding(&id);
        self.launcher.forget_profile_data(&id);
        let root = self.launcher.data_root();
        let _ = std::fs::remove_file(root.join("locks").join(format!("{id}.lease")));
        let _ = std::fs::remove_dir_all(root.join("agent-sidepanel-profiles").join(id.to_string()));
        self.launcher.clear_focus_reticle(&id).await;
        let _ = self.agents.cloud_sync().force_release_lease(&id).await;
        ok(json!({ "deleted": true }))
    }

    /// Reports the control panel's current skin.
    ///
    /// Present because `PUT /appearance` exists: a capability one front end has
    /// and the other does not is a rule one front end silently enforces, which
    /// is the thing this crate's two front ends are supposed to avoid.
    #[tool]
    pub async fn get_appearance(&self) -> Result<CallToolResult, McpError> {
        ok(json!(self.service.get_skin().await))
    }

    /// Starts a profile's browser.
    ///
    /// Present because `POST /profiles/{id}/launch` exists, for the same reason
    /// the appearance tools exist: a capability one front end has and the other
    /// does not is a rule one front end silently enforces.
    #[tool]
    pub async fn launch_profile(
        &self,
        Parameters(args): Parameters<ByProfile>,
    ) -> Result<CallToolResult, McpError> {
        let id = profile_id(&args.id)?;
        let profile = self.service.get_profile(&id).await.map_err(lookup)?;
        self.service
            .enforce_launch_lifecycle_gate(&profile)
            .map_err(invalid)?;
        crate::fingerprint::enforce_prelaunch_coherence_gate(
            &self.service,
            &self.launcher,
            &profile,
        )
        .await
        .map_err(invalid)?;
        self.agents
            .cloud_sync()
            .acquire_launch_lease(&id, &profile.name)
            .await
            .map_err(invalid)?;
        let upstream = self.service.profile_proxy(&id).await.map_err(internal)?;
        let identity = match profile.identity_id {
            Some(iid) => Some(self.service.get_identity(&iid).await.map_err(lookup)?),
            None => None,
        };
        let themed = args.themed;
        match self
            .launcher
            .launch(&profile, upstream.as_ref(), identity.as_ref(), themed)
            .await
        {
            Ok(l) => {
                self.launcher
                    .finalize_post_launch(&self.service, &profile, &l)
                    .await;
                ok(json!(l))
            }
            // Surfaced as tool output rather than a protocol error: a missing
            // engine is a fact about the machine, and a model that receives it
            // as data can tell the user what to do about it.
            Err(e) => {
                let _ = self.agents.cloud_sync().force_release_lease(&id).await;
                let _ = self
                    .service
                    .record_velocity_event(&id, "launch", "failed")
                    .await;
                Err(McpError::invalid_params(
                    crate::launch::Launcher::error_json(&e).to_string(),
                    None,
                ))
            }
        }
    }

    /// Stops a profile's browser.
    #[tool]
    pub async fn stop_profile(
        &self,
        Parameters(args): Parameters<ByProfileId>,
    ) -> Result<CallToolResult, McpError> {
        self.launcher
            .stop(&profile_id(&args.id)?)
            .await
            .map_err(internal)?;
        ok(json!({ "stopped": true }))
    }

    /// Lists every running profile and its CDP debug port.
    #[tool]
    pub async fn list_running(&self) -> Result<CallToolResult, McpError> {
        let ports = self.launcher.running_ports().await;
        ok(serde_json::to_value(ports).map_err(internal)?)
    }

    /// Reports what a running profile's browser gives away about itself.
    ///
    /// Attaches to the running instance and evaluates a local probe, so the
    /// answer describes the profile's own browser rather than this process's
    /// host. Every finding carries what was observed, what was expected, and
    /// what to change.
    ///
    /// This reports; it does not patch. Nothing here alters the browser.
    #[tool]
    pub async fn fingerprint_profile(
        &self,
        Parameters(args): Parameters<ByProfileId>,
    ) -> Result<CallToolResult, McpError> {
        let id = profile_id(&args.id)?;
        // Same order as the HTTP route: an unknown profile is a lookup
        // failure, and only a known-but-stopped one is "not running".
        let profile = self.service.get_profile(&id).await.map_err(lookup)?;
        let identity = match profile.identity_id {
            Some(iid) => self.service.get_identity(&iid).await.ok(),
            None => None,
        };
        match crate::fingerprint::inspect_with_profile(
            &self.launcher,
            &id,
            Some(&profile),
            identity.as_ref(),
        )
        .await
        {
            Ok(report) => ok(json!(report)),
            Err(e) => Err(McpError::invalid_params(e.to_string(), None)),
        }
    }

    /// Lists cookies in a running profile's browser jar.
    ///
    /// The profile must be launched first; a stopped profile is reported as
    /// not running rather than as an empty jar.
    #[tool]
    pub async fn list_cookies(
        &self,
        Parameters(args): Parameters<ByProfileId>,
    ) -> Result<CallToolResult, McpError> {
        let id = profile_id(&args.id)?;
        self.service.get_profile(&id).await.map_err(lookup)?;
        match crate::cookies::list(&self.launcher, &id).await {
            Ok(cookies) => ok(json!(cookies)),
            Err(e) => Err(cookie_mcp_error(e)),
        }
    }

    /// Imports a Netscape or JSON cookie file into a profile, running or not.
    ///
    /// Format is detected from `content`. The result lists which cookies were
    /// set and which lines or entries were refused, with a reason each. A
    /// stopped profile stages the import for its next launch instead of
    /// refusing it; the result's `staged` field says which happened.
    #[tool]
    pub async fn import_cookies(
        &self,
        Parameters(args): Parameters<ImportCookies>,
    ) -> Result<CallToolResult, McpError> {
        let id = profile_id(&args.id)?;
        self.service.get_profile(&id).await.map_err(lookup)?;
        match crate::cookies::import(&self.service, &self.launcher, &id, args.content.as_bytes())
            .await
        {
            Ok(result) => ok(json!(result)),
            Err(e) => Err(cookie_mcp_error(e)),
        }
    }

    /// Removes one cookie by name and domain from a running profile.
    #[tool]
    pub async fn delete_cookie(
        &self,
        Parameters(args): Parameters<DeleteCookie>,
    ) -> Result<CallToolResult, McpError> {
        let id = profile_id(&args.id)?;
        self.service.get_profile(&id).await.map_err(lookup)?;
        match crate::cookies::delete(&self.launcher, &id, &args.name, &args.domain).await {
            Ok(()) => ok(json!({ "deleted": true })),
            Err(e) => Err(cookie_mcp_error(e)),
        }
    }

    /// Clears every cookie in a running profile's jar.
    #[tool]
    pub async fn clear_cookies(
        &self,
        Parameters(args): Parameters<ByProfileId>,
    ) -> Result<CallToolResult, McpError> {
        let id = profile_id(&args.id)?;
        self.service.get_profile(&id).await.map_err(lookup)?;
        match crate::cookies::clear(&self.launcher, &id).await {
            Ok(()) => ok(json!({ "cleared": true })),
            Err(e) => Err(cookie_mcp_error(e)),
        }
    }

    /// Exports a running profile's cookie jar as Netscape text or JSON.
    #[tool]
    pub async fn export_cookies(
        &self,
        Parameters(args): Parameters<ExportCookies>,
    ) -> Result<CallToolResult, McpError> {
        let id = profile_id(&args.id)?;
        self.service.get_profile(&id).await.map_err(lookup)?;
        let format = crate::cookies::parse_export_format(&args.format).map_err(cookie_mcp_error)?;
        match crate::cookies::export(&self.launcher, &id, format).await {
            Ok(body) => ok(json!({ "format": args.format, "content": body })),
            Err(e) => Err(cookie_mcp_error(e)),
        }
    }

    /// Exports a stopped profile to a zip under `archives/` in the data root.
    ///
    /// The archive is unsigned. The result names the relative path so a later
    /// `inspect_archive` or `import_archive` call can find it without the
    /// client choosing a destination outside the data directory.
    #[tool]
    pub async fn export_profile(
        &self,
        Parameters(args): Parameters<ByProfileId>,
    ) -> Result<CallToolResult, McpError> {
        let id = profile_id(&args.id)?;
        match crate::archives::export_profile(&self.service, &self.launcher, &id).await {
            Ok(exp) => ok(serde_json::to_value(exp).map_err(internal)?),
            Err(e) => Err(archive_mcp_error(e)),
        }
    }

    /// Reads an archive's manifest without unpacking it.
    ///
    /// Relative `path` values must stay under the data root. Absolute paths to
    /// an existing regular file are allowed (e.g. a zip chosen via Open panel).
    /// `..` and NUL are refused.
    #[tool]
    pub async fn inspect_archive(
        &self,
        Parameters(args): Parameters<crate::archives::ArchivePathBody>,
    ) -> Result<CallToolResult, McpError> {
        match crate::archives::inspect_archive(self.launcher.data_root(), &args.path) {
            Ok(view) => ok(serde_json::to_value(view).map_err(internal)?),
            Err(e) => Err(archive_mcp_error(e)),
        }
    }

    /// Imports an archive as a new profile with a fresh id.
    ///
    /// Relative `path` values must stay under the data root; absolute paths to
    /// an existing regular file are allowed. Proxy and identity
    /// attachments are cleared on import so a transfer cannot leave dangling
    /// foreign keys.
    #[tool]
    pub async fn import_archive(
        &self,
        Parameters(args): Parameters<crate::archives::ArchivePathBody>,
    ) -> Result<CallToolResult, McpError> {
        match crate::archives::import_archive(&self.service, &self.launcher, &args.path).await {
            Ok(profile) => ok(serde_json::to_value(profile).map_err(internal)?),
            Err(e) => Err(archive_mcp_error(e)),
        }
    }

    /// Replaces the control panel's skin.
    ///
    /// A replacement, not a merge. Omitted fields take their defaults rather
    /// than their current values, so a caller that sends only `accent` resets
    /// the theme, radius and density. Send the whole skin.
    #[tool]
    pub async fn set_appearance(
        &self,
        Parameters(skin): Parameters<Skin>,
    ) -> Result<CallToolResult, McpError> {
        let saved = self.service.set_skin(skin).await.map_err(internal)?;
        ok(json!(saved))
    }

    // ---- agent tasks ----

    /// Runs a task on a profile's browser, in words.
    ///
    /// The browser is started if it is not already running, driven one action
    /// at a time until the task is done, and every step is recorded in the
    /// result. A task is minutes long: by default this tool answers when the
    /// task finishes, and a caller that would rather poll passes `wait: false`
    /// and follows `get_task`.
    ///
    /// The result carries the model provider's answer in `result` when the
    /// task completed, or the reason it could not in `error` when it did not.
    #[tool]
    pub async fn run_task(
        &self,
        Parameters(args): Parameters<RunTask>,
    ) -> Result<CallToolResult, McpError> {
        let id = profile_id(&args.id)?;
        let should_wait = args.wait.unwrap_or(true);
        if let Some(api) = self.api().await {
            let view: crate::agent::TaskView = api
                .post(&format!("/profiles/{id}/tasks"), Some(&args.spec))
                .await?;
            if should_wait {
                return ok(json!(wait_for_forwarded_task(&api, view).await));
            }
            return ok(json!(view));
        }
        let view = self
            .agents
            .start(id, args.spec)
            .await
            .map_err(agent_error)?;
        if should_wait {
            let view = wait_for_task(self.agents.clone(), view).await;
            return ok(json!(view));
        }
        ok(json!(view))
    }

    /// Lists every agent task, newest first.
    #[tool]
    pub async fn list_tasks(&self) -> Result<CallToolResult, McpError> {
        if let Some(api) = self.api().await {
            let val: serde_json::Value = api.get("/tasks").await?;
            return ok(val);
        }
        let tasks = self.agents.list().await;
        ok(serde_json::to_value(tasks).map_err(internal)?)
    }

    /// Reads a task's current state, step list and result.
    #[tool]
    pub async fn get_task(
        &self,
        Parameters(args): Parameters<ByTaskId>,
    ) -> Result<CallToolResult, McpError> {
        let id = task_id(&args.id)?;
        if let Some(api) = self.api().await {
            let val: serde_json::Value = api.get(&format!("/tasks/{id}")).await?;
            return ok(val);
        }
        let view = self.agents.get(&id).await.map_err(agent_error)?;
        ok(json!(view))
    }

    /// Cancels a task. Idempotent: a task already finished is returned with
    /// its final state rather than an error.
    #[tool]
    pub async fn cancel_task(
        &self,
        Parameters(args): Parameters<ByTaskId>,
    ) -> Result<CallToolResult, McpError> {
        let id = task_id(&args.id)?;
        if let Some(api) = self.api().await {
            let val: serde_json::Value = api
                .post(&format!("/tasks/{id}/cancel"), None::<&()>)
                .await?;
            return ok(val);
        }
        let view = self.agents.cancel(&id).await.map_err(agent_error)?;
        ok(json!(view))
    }

    /// Reads the agent's model configuration. The API key is reported as
    /// present-or-absent; its value never leaves the server.
    #[tool]
    pub async fn get_agent_config(&self) -> Result<CallToolResult, McpError> {
        ok(json!(self.agents.config()))
    }

    /// Changes the agent's model configuration.
    ///
    /// A merge, not a replacement: omitted fields keep their values, so a
    /// caller changing the model does not drop a key it can never read back.
    /// An explicitly empty `api_key` clears it.
    #[tool]
    pub async fn set_agent_config(
        &self,
        Parameters(input): Parameters<crate::agent::AgentConfigInput>,
    ) -> Result<CallToolResult, McpError> {
        let view = self.agents.set_config(input).await.map_err(agent_error)?;
        ok(json!(view))
    }

    /// Resumes a task paused in `awaiting_human` after operator verification.
    #[tool]
    pub async fn resume_task(
        &self,
        Parameters(args): Parameters<ResumeTaskArgs>,
    ) -> Result<CallToolResult, McpError> {
        let id = task_id(&args.id)?;
        let req_body = crate::agent::ResumeTaskRequest {
            operator_note: args.operator_note,
            ..Default::default()
        };
        if let Some(api) = self.api().await {
            let val: serde_json::Value = api
                .post(&format!("/tasks/{id}/resume"), Some(&req_body))
                .await?;
            return ok(val);
        }
        let view = self
            .agents
            .resume(&id, req_body)
            .await
            .map_err(agent_error)?;
        ok(json!(view))
    }

    // ---- secret vault (handles & metadata only, never secret values) ----

    /// Lists configured vault secrets and their `{{secret:alias.field}}` handles.
    /// Secret values (passwords, TOTP seeds, tokens) are never returned.
    #[tool]
    pub async fn list_vault_secrets(&self) -> Result<CallToolResult, McpError> {
        let list = self.service.list_vault_secrets().await.map_err(internal)?;
        ok(json!(list))
    }

    /// Stores a new encrypted vault secret bound to strict HTTPS origins.
    #[tool]
    pub async fn create_vault_secret(
        &self,
        Parameters(input): Parameters<crate::vault::VaultSecretInput>,
    ) -> Result<CallToolResult, McpError> {
        let view = self
            .service
            .create_vault_secret(input)
            .await
            .map_err(invalid)?;
        ok(json!(view))
    }

    /// Updates an encrypted vault secret by id. Omitted secret fields preserve existing material.
    #[tool]
    pub async fn update_vault_secret(
        &self,
        Parameters(args): Parameters<UpdateVaultSecretArgs>,
    ) -> Result<CallToolResult, McpError> {
        let view = self
            .service
            .update_vault_secret(&args.id, args.secret)
            .await
            .map_err(lookup)?;
        ok(json!(view))
    }

    /// Deletes a vault secret by id.
    #[tool]
    pub async fn delete_vault_secret(
        &self,
        Parameters(args): Parameters<ByStringId>,
    ) -> Result<CallToolResult, McpError> {
        self.service
            .delete_vault_secret(&args.id)
            .await
            .map_err(lookup)?;
        ok(json!({ "deleted": true }))
    }

    // ---- imperative browser sessions (Tier 1) ----

    /// Opens a stateful, lease-governed automation session on a profile.
    #[tool]
    pub async fn open_session(
        &self,
        Parameters(args): Parameters<OpenSessionArgs>,
    ) -> Result<CallToolResult, McpError> {
        let pid = profile_id(&args.profile_id)?;
        let view = self
            .agents
            .sessions()
            .open(pid, args.spec.unwrap_or_default())
            .await
            .map_err(session_mcp_error)?;
        ok(json!(view))
    }

    /// Lists active imperative browser sessions.
    #[tool]
    pub async fn list_sessions(&self) -> Result<CallToolResult, McpError> {
        let list = self.agents.sessions().list().await;
        ok(json!(list))
    }

    /// Reads one active browser session's status and remaining action budget.
    #[tool]
    pub async fn get_session(
        &self,
        Parameters(args): Parameters<BySessionId>,
    ) -> Result<CallToolResult, McpError> {
        let view = self
            .agents
            .sessions()
            .get(&args.session_id)
            .await
            .map_err(session_mcp_error)?;
        ok(json!(view))
    }

    /// Closes an imperative session (detaching or stopping the browser per policy).
    #[tool]
    pub async fn close_session(
        &self,
        Parameters(args): Parameters<CloseSessionArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.agents
            .sessions()
            .close(&args.session_id, args.stop_browser)
            .await
            .map_err(session_mcp_error)?;
        ok(json!({ "closed": true }))
    }

    /// Observes the active tab in a session, minting an epoch-stamped `snapshot_id` and `Ref` handles.
    #[tool]
    pub async fn session_observe(
        &self,
        Parameters(args): Parameters<SessionObserveArgs>,
    ) -> Result<CallToolResult, McpError> {
        let obs = self
            .agents
            .sessions()
            .observe(&args.session_id, args.options.unwrap_or_default())
            .await
            .map_err(session_mcp_error)?;
        errors::ok_observation(json!(obs))
    }

    /// Executes one of the 14 typed browser verbs (`navigate`, `click`, `fill`, `press`, `select`, `toggle`, `hover`, `scroll`, `wait`, `switch_tab`, `new_tab`, `close_tab`, `upload_file`, `handle_dialog`, `extract`, `screenshot`) on a session.
    #[tool]
    pub async fn session_act(
        &self,
        Parameters(args): Parameters<SessionActArgs>,
    ) -> Result<CallToolResult, McpError> {
        let res = self
            .agents
            .sessions()
            .act(&args.session_id, args.action)
            .await
            .map_err(session_mcp_error)?;
        ok(json!(res))
    }

    /// Lists open page tabs in a session's browser.
    #[tool]
    pub async fn session_tabs(
        &self,
        Parameters(args): Parameters<BySessionId>,
    ) -> Result<CallToolResult, McpError> {
        let tabs = self
            .agents
            .sessions()
            .tabs(&args.session_id)
            .await
            .map_err(session_mcp_error)?;
        ok(json!(tabs))
    }

    /// Configures filtered JSON/HTTP response capture and optional URL blocking on a session.
    #[tool]
    pub async fn session_watch_network(
        &self,
        Parameters(args): Parameters<SessionWatchNetworkArgs>,
    ) -> Result<CallToolResult, McpError> {
        let view = self
            .agents
            .sessions()
            .configure_network(&args.session_id, args.config)
            .await
            .map_err(session_mcp_error)?;
        ok(json!(view))
    }

    /// Reads captured (header-redacted) network entries from a session's tap.
    #[tool]
    pub async fn session_read_network(
        &self,
        Parameters(args): Parameters<SessionReadNetworkArgs>,
    ) -> Result<CallToolResult, McpError> {
        let entries = self
            .agents
            .sessions()
            .read_network_filtered(
                &args.session_id,
                args.clear,
                args.url_contains.as_deref(),
                args.json_only,
            )
            .await
            .map_err(session_mcp_error)?;
        ok(json!(entries))
    }

    /// Lists completed browser downloads in the session's `task-downloads/` directory with sizes and SHA-256 checksums.
    #[tool]
    pub async fn session_downloads(
        &self,
        Parameters(args): Parameters<BySessionId>,
    ) -> Result<CallToolResult, McpError> {
        let files = self
            .agents
            .sessions()
            .list_downloads(&args.session_id)
            .await
            .map_err(session_mcp_error)?;
        ok(json!(files))
    }

    /// Starts recording session actions into a reusable, secret-scrubbed Playbook.
    #[tool]
    pub async fn session_start_recording(
        &self,
        Parameters(args): Parameters<BySessionId>,
    ) -> Result<CallToolResult, McpError> {
        let view = self
            .agents
            .sessions()
            .start_recording(&args.session_id)
            .await
            .map_err(session_mcp_error)?;
        ok(json!(view))
    }

    /// Stops recording on a session and saves the captured steps as a Playbook.
    #[tool]
    pub async fn session_stop_recording(
        &self,
        Parameters(args): Parameters<SessionStopRecordingArgs>,
    ) -> Result<CallToolResult, McpError> {
        let pb = self
            .agents
            .sessions()
            .stop_recording(&args.session_id, args.request)
            .await
            .map_err(session_mcp_error)?;
        ok(json!(pb))
    }

    // ---- hybrid playbooks & quarantined selector heals (Tier 2) ----

    /// Lists all saved Hybrid Playbooks.
    #[tool]
    pub async fn list_playbooks(&self) -> Result<CallToolResult, McpError> {
        let list = self.service.list_playbooks().await.map_err(internal)?;
        ok(json!(list))
    }

    /// Reads one Hybrid Playbook including any quarantined selector heals.
    #[tool]
    pub async fn get_playbook(
        &self,
        Parameters(args): Parameters<ByStringId>,
    ) -> Result<CallToolResult, McpError> {
        let pb = self.service.get_playbook(&args.id).await.map_err(lookup)?;
        ok(json!(pb))
    }

    /// Saves a new Hybrid Playbook.
    #[tool]
    pub async fn create_playbook(
        &self,
        Parameters(input): Parameters<crate::playbooks::PlaybookInput>,
    ) -> Result<CallToolResult, McpError> {
        let pb = self.service.create_playbook(input).await.map_err(invalid)?;
        ok(json!(pb))
    }

    /// Replaces a Hybrid Playbook's definition while preserving pending heal history.
    #[tool]
    pub async fn update_playbook(
        &self,
        Parameters(args): Parameters<UpdatePlaybookArgs>,
    ) -> Result<CallToolResult, McpError> {
        let pb = self
            .service
            .update_playbook(&args.id, args.playbook)
            .await
            .map_err(lookup)?;
        ok(json!(pb))
    }

    /// Deletes a Hybrid Playbook.
    #[tool]
    pub async fn delete_playbook(
        &self,
        Parameters(args): Parameters<ByStringId>,
    ) -> Result<CallToolResult, McpError> {
        self.service
            .delete_playbook(&args.id)
            .await
            .map_err(lookup)?;
        ok(json!({ "deleted": true }))
    }

    /// Runs a Hybrid Playbook against a profile with typed parameter bindings.
    #[tool]
    pub async fn run_playbook(
        &self,
        Parameters(args): Parameters<RunPlaybookArgs>,
    ) -> Result<CallToolResult, McpError> {
        let pid = profile_id(&args.profile_id)?;
        let res = crate::playbooks::execute_playbook(
            &self.service,
            &self.launcher,
            self.agents.harness(),
            pid,
            &args.playbook_id,
            args.request.unwrap_or_default(),
        )
        .await
        .map_err(lookup)?;
        ok(json!(res))
    }

    /// Promotes quarantined selector heals into a Playbook's saved steps.
    #[tool]
    pub async fn promote_playbook_heals(
        &self,
        Parameters(args): Parameters<PromotePlaybookHealsArgs>,
    ) -> Result<CallToolResult, McpError> {
        let pb = self
            .service
            .promote_playbook_heals(&args.id, &args.heal_ids)
            .await
            .map_err(lookup)?;
        ok(json!(pb))
    }

    /// Discards all quarantined selector heals on a Playbook without mutating steps.
    #[tool]
    pub async fn discard_playbook_heals(
        &self,
        Parameters(args): Parameters<ByStringId>,
    ) -> Result<CallToolResult, McpError> {
        let pb = self
            .service
            .discard_playbook_heals(&args.id)
            .await
            .map_err(lookup)?;
        ok(json!(pb))
    }

    // ---- multi-profile fleet batches (Pillar 7) ----

    /// Starts a multi-profile fleet batch run across disjoint profiles.
    #[tool]
    pub async fn start_batch(
        &self,
        Parameters(spec): Parameters<crate::batches::BatchSpec>,
    ) -> Result<CallToolResult, McpError> {
        if let Some(api) = self.api().await {
            let view: serde_json::Value = api.post("/batches", Some(&spec)).await?;
            return ok(view);
        }
        let view = self
            .agents
            .batches()
            .start(self.agents.harness().clone(), spec)
            .await
            .map_err(invalid)?;
        ok(json!(view))
    }

    /// Lists multi-profile fleet batches, newest first.
    #[tool]
    pub async fn list_batches(&self) -> Result<CallToolResult, McpError> {
        if let Some(api) = self.api().await {
            let list: serde_json::Value = api.get("/batches").await?;
            return ok(list);
        }
        let list = self.agents.batches().list().await.map_err(internal)?;
        ok(json!(list))
    }

    /// Reads one fleet batch's partition states and outputs.
    #[tool]
    pub async fn get_batch(
        &self,
        Parameters(args): Parameters<ByStringId>,
    ) -> Result<CallToolResult, McpError> {
        if let Some(api) = self.api().await {
            let view: serde_json::Value = api.get(&format!("/batches/{}", args.id)).await?;
            return ok(view);
        }
        let view = self.agents.batches().get(&args.id).await.map_err(lookup)?;
        ok(json!(view))
    }

    /// Cancels a running fleet batch and any live partitions.
    #[tool]
    pub async fn cancel_batch(
        &self,
        Parameters(args): Parameters<ByStringId>,
    ) -> Result<CallToolResult, McpError> {
        if let Some(api) = self.api().await {
            let view: serde_json::Value = api
                .post(&format!("/batches/{}/cancel", args.id), None::<&()>)
                .await?;
            return ok(view);
        }
        let view = self
            .agents
            .batches()
            .cancel(&args.id)
            .await
            .map_err(lookup)?;
        ok(json!(view))
    }

    /// Probes a saved proxy (by `id`) or an unsaved `proxy` draft through TCP,
    /// HTTP CONNECT / SOCKS5 authentication, live egress IP/geo lookup, Stage-0
    /// offline IP-class classification, wire telemetry, and country/IP expectations.
    #[tool]
    pub async fn test_proxy(
        &self,
        Parameters(args): Parameters<TestProxyArgs>,
    ) -> Result<CallToolResult, McpError> {
        let report = match (args.id.as_deref(), args.proxy) {
            (Some(id_str), draft) => {
                let pid = proxy_id(id_str)?;
                self.service.test_proxy(&pid, draft).await.map_err(lookup)?
            }
            (None, Some(draft)) => self
                .service
                .test_proxy_input(draft)
                .await
                .map_err(invalid)?,
            (None, None) => {
                return Err(McpError::invalid_params(
                    "provide either `id` (saved proxy) or `proxy` (draft config)",
                    None,
                ))
            }
        };
        ok(serde_json::to_value(report).map_err(internal)?)
    }

    /// Runs the 4-Pillar, 10-Gate Multiplicative Coherence & Hygiene Audit for a
    /// profile (including `amiunique.org/fingerprint` verification by default)
    /// and records the evaluation in `matrix_runs`.
    #[tool]
    pub async fn profile_coherence_audit(
        &self,
        Parameters(args): Parameters<CoherenceAuditArgs>,
    ) -> Result<CallToolResult, McpError> {
        let id = profile_id(&args.id)?;
        let opts = crate::fingerprint::CoherenceAuditOptions {
            include_amiunique: args.include_amiunique.unwrap_or(true),
            card_preset_id: args.card_id,
        };
        let report = crate::fingerprint::audit_coherence_with_options(
            &self.service,
            &self.launcher,
            &id,
            opts,
        )
        .await
        .map_err(lookup)?;
        ok(serde_json::to_value(report).map_err(internal)?)
    }

    /// Automatically repairs safe browser & AmIUnique coherence settings on a
    /// profile (proxy lock, automation concealment, geo/locale + base-tag
    /// `Accept-Language` sync, OS-UA-WebGL parity, screen/hardware normalization,
    /// entropy seed, stale WAF tokens, and live browser hot-sync).
    #[tool]
    pub async fn profile_coherence_fix(
        &self,
        Parameters(args): Parameters<CoherenceAuditArgs>,
    ) -> Result<CallToolResult, McpError> {
        let id = profile_id(&args.id)?;
        let opts = crate::fingerprint::CoherenceAuditOptions {
            include_amiunique: args.include_amiunique.unwrap_or(true),
            card_preset_id: args.card_id,
        };
        let result = crate::fingerprint::auto_fix_coherence_with_options(
            &self.service,
            &self.launcher,
            &id,
            opts,
        )
        .await
        .map_err(lookup)?;
        ok(serde_json::to_value(result).map_err(internal)?)
    }

    /// Lists metadata-only card transaction & attempt velocity records (`G8`–`G10` ledger).
    #[tool]
    pub async fn list_card_transactions(
        &self,
        Parameters(args): Parameters<ListCardTransactionsArgs>,
    ) -> Result<CallToolResult, McpError> {
        let pid = match args.profile_id.as_deref() {
            Some(raw) if !raw.trim().is_empty() => Some(profile_id(raw)?),
            _ => None,
        };
        let rows = self
            .service
            .list_card_transactions(
                pid.as_ref(),
                args.card_id.as_deref(),
                args.limit.unwrap_or(50),
            )
            .await
            .map_err(lookup)?;
        ok(serde_json::to_value(rows).map_err(internal)?)
    }

    /// Records a metadata-only card checkout/transaction outcome (`approved`, `soft_decline`,
    /// `hard_decline`, `3ds_failed`) and returns updated `G9`/`G10` velocity telemetry.
    #[tool]
    pub async fn record_card_transaction(
        &self,
        Parameters(input): Parameters<crate::autofill::CardTransactionInput>,
    ) -> Result<CallToolResult, McpError> {
        let res = self
            .service
            .record_card_transaction(input)
            .await
            .map_err(invalid)?;
        ok(serde_json::to_value(res).map_err(internal)?)
    }

    /// Clears transient `G9` attempt velocity cooldown on a non-burned payment card preset.
    #[tool]
    pub async fn reset_card_cooldown(
        &self,
        Parameters(args): Parameters<ResetCardCooldownArgs>,
    ) -> Result<CallToolResult, McpError> {
        let pid = match args.profile_id.as_deref() {
            Some(raw) if !raw.trim().is_empty() => Some(profile_id(raw)?),
            _ => None,
        };
        let res = self
            .service
            .reset_card_cooldown(&args.card_id, pid)
            .await
            .map_err(invalid)?;
        ok(serde_json::to_value(res).map_err(internal)?)
    }

    /// Compiles a completed task's recorded browser trace into a reusable `0`-token Playbook (`Tier 0`).
    #[tool]
    pub async fn compile_task_playbook(
        &self,
        Parameters(args): Parameters<CompileTaskPlaybookArgs>,
    ) -> Result<CallToolResult, McpError> {
        let tid = task_id(&args.task_id)?;
        let pb = self
            .agents
            .compile_task_playbook(
                &tid,
                crate::harness::CompilePlaybookRequest {
                    name: args.name,
                    description: args.description,
                },
            )
            .await
            .map_err(agent_error)?;
        ok(serde_json::to_value(pb).map_err(internal)?)
    }

    /// Reads or updates isolated per-profile persistent agent memory (`GROK.md`).
    #[tool]
    pub async fn profile_agent_notes(
        &self,
        Parameters(args): Parameters<ProfileAgentNotesArgs>,
    ) -> Result<CallToolResult, McpError> {
        let pid = profile_id(&args.profile_id)?;
        let _ = self.service.get_profile(&pid).await.map_err(lookup)?;
        let notes = match args.notes {
            Some(new_notes) => {
                crate::harness::write_profile_agent_notes(self.agents.data_root(), pid, &new_notes)
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?
            }
            None => crate::harness::read_profile_agent_notes(self.agents.data_root(), pid),
        };
        ok(json!({ "profile_id": pid, "notes": notes }))
    }

    /// Lists recent persisted Coherence Audit evaluations (`matrix_runs`) for a profile.
    #[tool]
    pub async fn profile_coherence_history(
        &self,
        Parameters(args): Parameters<CoherenceHistoryArgs>,
    ) -> Result<CallToolResult, McpError> {
        let id = profile_id(&args.id)?;
        let rows = self
            .service
            .list_matrix_runs(&id, args.limit.unwrap_or(20))
            .await
            .map_err(lookup)?;
        ok(serde_json::to_value(rows).map_err(internal)?)
    }

    /// Selectively removes stale WAF clearance cookies (`cf_clearance`, `_abck`,
    /// `datadome`, `_px3`, etc.) from a running or stopped profile while preserving
    /// authenticated site login cookies.
    #[tool]
    pub async fn profile_purge_waf_cookies(
        &self,
        Parameters(args): Parameters<ByProfileId>,
    ) -> Result<CallToolResult, McpError> {
        let id = profile_id(&args.id)?;
        self.service.get_profile(&id).await.map_err(lookup)?;
        let res = crate::cookies::purge_waf_tokens(&self.launcher, &id)
            .await
            .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
        ok(serde_json::to_value(res).map_err(internal)?)
    }

    /// Grades a Netscape or JSON cookie file (`A`–`D`) before import without
    /// mutating any profile, optionally returning a cleaned Netscape jar with
    /// expired and WAF clearance cookies stripped.
    #[tool]
    pub async fn inspect_cookies(
        &self,
        Parameters(args): Parameters<InspectCookiesArgs>,
    ) -> Result<CallToolResult, McpError> {
        let res = crate::cookies::inspect_cookie_jar(args.content.as_bytes(), args.strip_waf)
            .map_err(|e| McpError::invalid_params(e.to_string(), None))?;
        ok(serde_json::to_value(res).map_err(internal)?)
    }

    /// Sets a profile's lifecycle state (`quarantined`, `warming`, `ready`,
    /// `cooldown`, or `burned`) with an optional cooldown duration in minutes.
    #[tool]
    pub async fn set_profile_lifecycle(
        &self,
        Parameters(args): Parameters<SetProfileLifecycleArgs>,
    ) -> Result<CallToolResult, McpError> {
        let id = profile_id(&args.id)?;
        let profile = self
            .service
            .set_profile_lifecycle(&id, args.state, args.cooldown_minutes)
            .await
            .map_err(lookup)?;
        ok(serde_json::to_value(profile).map_err(internal)?)
    }
}

/// Follows a task until it stops making progress, bounded in wall time.
///
/// The task's own step budget bounds its work; this bound is on the *polling*,
/// so a tool call cannot sit forever behind a task that is somehow wedged. On
/// the timeout the current view is returned with the state it had - still
/// `running`, which an attentive caller can keep polling.
async fn wait_for_task(
    agents: Arc<crate::agent::AgentRunner>,
    mut view: crate::agent::TaskView,
) -> crate::agent::TaskView {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60 * 30);
    while view.state.is_live() && std::time::Instant::now() < deadline {
        // Return immediately if the task entered awaiting_human so the MCP caller
        // can notify the user and call `resume_task` instead of hanging 30 minutes!
        if view.state == crate::agent::TaskState::AwaitingHuman {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        if let Ok(next) = agents.get(&view.id).await {
            view = next;
        } else {
            break;
        }
    }
    view
}

async fn wait_for_forwarded_task(
    api: &crate::mcp_forward::ApiForward,
    mut view: crate::agent::TaskView,
) -> crate::agent::TaskView {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60 * 30);
    while view.state.is_live() && std::time::Instant::now() < deadline {
        if view.state == crate::agent::TaskState::AwaitingHuman {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        match api
            .get::<crate::agent::TaskView>(&format!("/tasks/{}", view.id))
            .await
        {
            Ok(next) => view = next,
            Err(_) => break,
        }
    }
    view
}

fn session_mcp_error(e: crate::sessions::SessionError) -> McpError {
    use crate::sessions::SessionError as E;
    let msg = e.to_string();
    match e {
        E::Browser(_) => internal(msg),
        _ => ErrorData::invalid_params(msg, None),
    }
}

pub async fn serve_stdio(
    service: Arc<Service>,
    launcher: Arc<crate::launch::Launcher>,
    agents: Arc<crate::agent::AgentRunner>,
) -> Result<(), McpError> {
    serve_on(service, launcher, agents, rmcp::transport::stdio()).await
}

/// [`serve_stdio`] over any transport, so the connection record can be tested
/// without a real client process.
pub async fn serve_on<T, E, A>(
    service: Arc<Service>,
    launcher: Arc<crate::launch::Launcher>,
    agents: Arc<crate::agent::AgentRunner>,
    transport: T,
) -> Result<(), McpError>
where
    T: rmcp::transport::IntoTransport<RoleServer, E, A>,
    E: std::error::Error + Send + Sync + 'static,
{
    let data_root = agents.data_root().to_path_buf();
    let running = Toolset::new(service, launcher, agents)
        .serve(transport)
        .await
        .map_err(|e| ErrorData::internal_error(format!("handshake failed: {e}"), None))?;

    let client = running.peer().peer_info().map(|info| {
        (
            info.client_info.name.clone(),
            info.client_info.version.clone(),
        )
    });
    let heartbeat = client.clone().map(|(name, version)| {
        let root = data_root.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(
                crate::mcp_clients::HEARTBEAT_SECS,
            ));
            loop {
                tick.tick().await;
                let now = crate::mcp_clients::now_secs();
                if let Err(e) = crate::mcp_clients::touch(&root, &name, Some(&version), now) {
                    tracing::warn!(error = %e, "could not record the MCP client");
                }
            }
        })
    });

    let ended = running.waiting().await;
    if let Some(task) = heartbeat {
        task.abort();
    }
    if let Some((name, _)) = &client {
        let _ = crate::mcp_clients::end(&data_root, name, crate::mcp_clients::now_secs());
    }
    ended
        .map(|_quit| ())
        .map_err(|e| ErrorData::internal_error(format!("transport ended badly: {e}"), None))
}

#[cfg(test)]
mod launch_tool_tests;
#[cfg(test)]
mod tests;
