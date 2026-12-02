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
use rmcp::model::{CallToolResult, ErrorData, ServerCapabilities, ServerInfo};
use rmcp::tool_handler;
use rmcp::{tool, tool_router, ErrorData as McpError, ServerHandler, ServiceExt};
use serde_json::json;

use crate::service::{IdentityInput, ProfileSpec, ProxyInput, Service};
use hollow_core::Skin;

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

/// Name and description of every MCP tool, in router order. The Mac app reads
/// this (through `GET /mcp/tools`) instead of keeping its own copy, so the
/// catalogue it shows can't drift from what `hollow-mcp` actually serves.
pub fn tool_catalog() -> Vec<(String, String)> {
    let mut tools: Vec<(String, String)> = Toolset::tool_router()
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

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Toolset {
    fn get_info(&self) -> ServerInfo {
        let mut info = ServerInfo::default();
        info.capabilities = ServerCapabilities::builder().enable_tools().build();
        info.server_info = rmcp::model::Implementation::new("hollow", env!("CARGO_PKG_VERSION"));
        info.instructions = Some(
            "Hollow drives a real browser under a named profile. Use list_profiles, then run_task with a clear goal in words. Pass wait: false and poll get_task if you want to return immediately. If a task is awaiting_human, tell the user what is needed and call resume_task after they finish; include an operator_note when they left instructions. Use cancel_task to stop work (idempotent). Never ask Hollow to auto-submit a payment, purchase, or public post — those wait for the operator. No tool ever returns a credential, cookie value intended for reuse as a secret, or vault secret value."
                .into(),
        );
        info
    }

    /// A tool that ran and failed answers with a tool result marked
    /// `isError`, so the calling model sees the message and can recover. Only
    /// protocol problems stay JSON-RPC errors: an unknown tool, or arguments
    /// that do not match the tool's schema.
    async fn call_tool(
        &self,
        request: rmcp::model::CallToolRequestParams,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let tcc = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        tool_failure_as_result(self.tool_router.call(tcc).await)
    }
}

/// See [`Toolset::call_tool`].
fn tool_failure_as_result(
    outcome: Result<CallToolResult, rmcp::ErrorData>,
) -> Result<CallToolResult, rmcp::ErrorData> {
    match outcome {
        Err(e) if !is_protocol_error(&e) => Ok(CallToolResult::error(vec![
            rmcp::model::ContentBlock::text(e.message.to_string()),
        ])),
        other => other,
    }
}

fn is_protocol_error(e: &rmcp::ErrorData) -> bool {
    e.code == rmcp::model::ErrorCode::METHOD_NOT_FOUND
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
    #[tool(annotations(read_only_hint = true))]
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

    /// Tests a saved proxy: TCP, credentials, the CONNECT/SOCKS5 tunnel, the
    /// live exit IP and any expected country/IP. Uses the stored credentials;
    /// the report never contains them.
    #[tool]
    pub async fn test_proxy(
        &self,
        Parameters(args): Parameters<ByProxyId>,
    ) -> Result<CallToolResult, McpError> {
        let report = self
            .service
            .test_proxy(&proxy_id(&args.id)?, None)
            .await
            .map_err(lookup)?;
        ok(json!(report))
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
    #[tool(annotations(read_only_hint = true))]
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
        self.launcher
            .stop(&id)
            .await
            .map_err(|e| internal(e.to_string()))?;
        self.service.delete_profile(&id).await.map_err(lookup)?;
        self.launcher.forget_branding(&id);
        self.launcher.forget_profile_data(&id);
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
                // The browser is up: drain staged cookie imports (an import
                // made while the profile was stopped) before navigating to the
                // homepage so overrides and cookies are active before the first
                // network request.
                crate::cookies::apply_staged(&self.service, &self.launcher, &id).await;
                self.launcher
                    .open_homepage(&id, profile.settings.homepage.as_deref())
                    .await;
                ok(json!(l))
            }
            // Surfaced as tool output rather than a protocol error: a missing
            // engine is a fact about the machine, and a model that receives it
            // as data can tell the user what to do about it.
            Err(e) => Err(McpError::invalid_params(
                crate::launch::Launcher::error_json(&e).to_string(),
                None,
            )),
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
        self.service.get_profile(&id).await.map_err(lookup)?;
        match crate::fingerprint::inspect(&self.launcher, &id).await {
            Ok(report) => ok(json!(report)),
            Err(e) => Err(McpError::invalid_params(e.to_string(), None)),
        }
    }

    /// Runs the profile's Checks: the 4-pillar, 10-gate coherence audit.
    ///
    /// Works on a stopped profile (offline settings and on-disk storage) and
    /// folds in live browser findings when it is running. Same report as
    /// `GET /profiles/{id}/coherence`. A diagnostic score, not a guarantee.
    #[tool]
    pub async fn coherence_profile(
        &self,
        Parameters(args): Parameters<ByProfileId>,
    ) -> Result<CallToolResult, McpError> {
        let id = profile_id(&args.id)?;
        let report = crate::fingerprint::audit_coherence(&self.service, &self.launcher, &id)
            .await
            .map_err(lookup)?;
        ok(json!(report))
    }

    /// Applies every auto-fixable Checks finding (Quick Fix) and returns the
    /// updated profile, what changed, and the before/after scores.
    ///
    /// This changes the profile's settings. Same as
    /// `POST /profiles/{id}/coherence/fix`.
    #[tool]
    pub async fn fix_coherence(
        &self,
        Parameters(args): Parameters<ByProfileId>,
    ) -> Result<CallToolResult, McpError> {
        let id = profile_id(&args.id)?;
        let result = crate::fingerprint::auto_fix_coherence(&self.service, &self.launcher, &id)
            .await
            .map_err(lookup)?;
        ok(json!(result))
    }

    /// Repairs one auto-fixable Checks finding by its id (from
    /// `coherence_profile`'s `audit_findings`) and leaves every other setting
    /// alone. A finding no longer in the report is refused; check again.
    #[tool]
    pub async fn fix_coherence_finding(
        &self,
        Parameters(args): Parameters<ByProfileFinding>,
    ) -> Result<CallToolResult, McpError> {
        let id = profile_id(&args.id)?;
        let result = crate::fingerprint::fix_coherence_finding(
            &self.service,
            &self.launcher,
            &id,
            &args.finding,
        )
        .await
        .map_err(lookup)?;
        ok(json!(result))
    }

    /// Deletes WAF clearance cookies (Cloudflare, Akamai, DataDome and the
    /// like) and keeps site login cookies. A running profile is purged in its
    /// live jar; a stopped one in its cookie database (`mode` says which).
    #[tool]
    pub async fn purge_waf_tokens(
        &self,
        Parameters(args): Parameters<ByProfileId>,
    ) -> Result<CallToolResult, McpError> {
        let id = profile_id(&args.id)?;
        self.service.get_profile(&id).await.map_err(lookup)?;
        match crate::cookies::purge_waf_tokens(&self.launcher, &id).await {
            Ok(result) => ok(json!(result)),
            Err(e) => Err(cookie_mcp_error(e)),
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
        if let Some(api) = self.api().await {
            let view: crate::agent::TaskView = api
                .post(&format!("/profiles/{id}/tasks"), Some(&args.spec))
                .await?;
            if args.wait.unwrap_or(true) {
                return ok(json!(wait_for_forwarded_task(&api, view).await));
            }
            return ok(json!(view));
        }
        let view = self
            .agents
            .start(id, args.spec)
            .await
            .map_err(agent_error)?;
        if args.wait.unwrap_or(true) {
            let view = wait_for_task(self.agents.clone(), view).await;
            return ok(json!(view));
        }
        ok(json!(view))
    }

    /// Lists every agent task, newest first.
    #[tool(annotations(read_only_hint = true))]
    pub async fn list_tasks(&self) -> Result<CallToolResult, McpError> {
        if let Some(api) = self.api().await {
            let tasks: serde_json::Value = api.get("/tasks").await?;
            return ok(tasks);
        }
        let tasks = self.agents.list().await;
        ok(serde_json::to_value(tasks).map_err(internal)?)
    }

    /// Reads a task's current state, step list and result.
    #[tool(annotations(read_only_hint = true))]
    pub async fn get_task(
        &self,
        Parameters(args): Parameters<ByTaskId>,
    ) -> Result<CallToolResult, McpError> {
        let id = task_id(&args.id)?;
        if let Some(api) = self.api().await {
            let view: serde_json::Value = api.get(&format!("/tasks/{id}")).await?;
            return ok(view);
        }
        let view = self.agents.get(&id).await.map_err(agent_error)?;
        ok(json!(view))
    }

    /// Cancels a task. Idempotent: a task already finished is returned with
    /// its final state rather than an error.
    #[tool(annotations(destructive_hint = true, idempotent_hint = true))]
    pub async fn cancel_task(
        &self,
        Parameters(args): Parameters<ByTaskId>,
    ) -> Result<CallToolResult, McpError> {
        let id = task_id(&args.id)?;
        if let Some(api) = self.api().await {
            let view: serde_json::Value = api
                .post(&format!("/tasks/{id}/cancel"), None::<&()>)
                .await?;
            return ok(view);
        }
        let view = self.agents.cancel(&id).await.map_err(agent_error)?;
        ok(json!(view))
    }

    /// Reads the agent's model configuration. The API key is reported as
    /// present-or-absent; its value never leaves the server.
    #[tool(annotations(read_only_hint = true))]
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
        let req = crate::agent::ResumeTaskRequest {
            operator_note: args.operator_note,
        };
        if let Some(api) = self.api().await {
            let view: serde_json::Value = api
                .post(&format!("/tasks/{id}/resume"), Some(&req))
                .await?;
            return ok(view);
        }
        let view = self.agents.resume(&id, req).await.map_err(agent_error)?;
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
        ok(json!(obs))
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
            .read_network(&args.session_id, args.clear)
            .await
            .map_err(session_mcp_error)?;
        ok(json!(entries))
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
            &self.agents,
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
            .start(self.agents.clone(), spec)
            .await
            .map_err(invalid)?;
        ok(json!(view))
    }

    /// Lists multi-profile fleet batches, newest first.
    #[tool(annotations(read_only_hint = true))]
    pub async fn list_batches(&self) -> Result<CallToolResult, McpError> {
        if let Some(api) = self.api().await {
            let list: serde_json::Value = api.get("/batches").await?;
            return ok(list);
        }
        let list = self.agents.batches().list().await.map_err(internal)?;
        ok(json!(list))
    }

    /// Reads one fleet batch's partition states and outputs.
    #[tool(annotations(read_only_hint = true))]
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
    #[tool(annotations(destructive_hint = true, idempotent_hint = true))]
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

#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ByStringId {
    pub id: String,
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

/// One Checks finding on one profile.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ByProfileFinding {
    /// The profile's id, as returned by `list_profiles`.
    pub id: String,
    /// The finding's `id` from `coherence_profile`'s `audit_findings`, e.g. `hide_automation_disabled`.
    pub finding: String,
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

fn ok(value: serde_json::Value) -> Result<CallToolResult, McpError> {
    Ok(CallToolResult::structured(value))
}

/// A store or service failure is the server's problem, not the caller's.
fn internal(e: impl std::fmt::Display) -> McpError {
    ErrorData::internal_error(format!("the store rejected this operation: {e}"), None)
}

/// Maps a client-supplied-value failure to invalid params, keeping the detail.
fn invalid(e: crate::service::ApiError) -> McpError {
    ErrorData::invalid_params(e.to_string(), None)
}

/// Maps a lookup failure, so a missing row is a params problem and a real
/// failure is not reported as "not found".
fn lookup(e: crate::service::ApiError) -> McpError {
    match e {
        crate::service::ApiError::NotFound(_) => ErrorData::invalid_params(e.to_string(), None),
        crate::service::ApiError::BadRequest(_) => ErrorData::invalid_params(e.to_string(), None),
        crate::service::ApiError::Conflict { .. } => ErrorData::invalid_params(e.to_string(), None),
        other => internal(other),
    }
}

/// Parses a proxy id, rejecting a typo here rather than letting it surface as a
/// database error. Profile and proxy ids are both UUIDs but are different types,
/// so each is parsed by its own function: a profile id passing as a proxy id
/// should be a lookup miss, never a silent cross-read.
fn proxy_id(id: &str) -> Result<hollow_core::ProxyId, McpError> {
    id.parse::<uuid::Uuid>()
        .map(hollow_core::ProxyId::from_uuid)
        .map_err(|_| bad_id(id))
}

fn identity_id(id: &str) -> Result<hollow_core::IdentityId, McpError> {
    id.parse::<uuid::Uuid>()
        .map(hollow_core::IdentityId::from_uuid)
        .map_err(|_| bad_id(id))
}

fn profile_id(id: &str) -> Result<hollow_core::ProfileId, McpError> {
    id.parse::<uuid::Uuid>()
        .map(hollow_core::ProfileId::from_uuid)
        .map_err(|_| bad_id(id))
}

fn task_id(id: &str) -> Result<crate::agent::TaskId, McpError> {
    id.parse::<uuid::Uuid>()
        .map(crate::agent::TaskId::from)
        .map_err(|_| bad_id(id))
}

/// Maps an agent failure, the same split as the HTTP status codes: a conflict
/// or a missing row is the caller's to fix, the rest is ours.
fn agent_error(e: crate::agent::AgentError) -> McpError {
    use crate::agent::AgentError as E;
    match e {
        E::BadRequest(_)
        | E::NoSuchProfile
        | E::NoSuchTask
        | E::TaskAlreadyRunning { .. }
        | E::NotAwaitingHuman(_)
        | E::NotPaused(_)
        | E::Busy(_)
        | E::ModelNotConfigured => ErrorData::invalid_params(e.to_string(), None),
        E::ConfigStore(_) => internal(e),
    }
}

fn archive_mcp_error(e: crate::archives::ArchiveOpError) -> McpError {
    use crate::archives::ArchiveOpError as E;
    match e {
        E::BadRequest(m) | E::NotFound(m) | E::Conflict(m) => ErrorData::invalid_params(m, None),
        other => internal(other),
    }
}

fn cookie_mcp_error(e: crate::cookies::CookieOpError) -> McpError {
    // NotRunning and BadRequest are the caller's to fix; attach/CDP failures
    // against a supposedly running browser, and staged writes (hollow's own
    // storage), are ours.
    use crate::cookies::CookieOpError as E;
    let message = e.to_string();
    match e {
        E::NotRunning | E::BadRequest(_) | E::TooLarge(_) => {
            ErrorData::invalid_params(message, None)
        }
        E::Staging(_) | E::Attach(_) | E::Cdp(_) => internal(message),
    }
}

fn bad_id(id: &str) -> McpError {
    ErrorData::invalid_params(format!("{id:?} is not an id"), None)
}

/// Serves the toolset over stdio until the client disconnects.
///
/// A disconnect is a normal end, not a failure, so [`QuitReason`] is not an
/// error here; the client closing the pipe is how this process is meant to stop.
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
    T: rmcp::transport::IntoTransport<rmcp::RoleServer, E, A>,
    E: std::error::Error + Send + Sync + 'static,
{
    let data_root = launcher.data_root().to_path_buf();
    let running = Toolset::new(service, launcher, agents)
        .serve(transport)
        .await
        .map_err(|e| ErrorData::internal_error(format!("handshake failed: {e}"), None))?;

    // Record which app connected (name and version from the handshake only)
    // and refresh it while connected, so the Mac app can show "Connected ·
    // last seen". A failure to write is logged and never ends the session.
    let client = running
        .peer()
        .peer_info()
        .map(|info| (info.client_info.name.clone(), info.client_info.version.clone()));
    let heartbeat = client.clone().map(|(name, version)| {
        let root = data_root.clone();
        tokio::spawn(async move {
            loop {
                let now = crate::mcp_clients::now_secs();
                if let Err(e) = crate::mcp_clients::touch(&root, &name, Some(&version), now) {
                    tracing::warn!(error = %e, "could not record the MCP client");
                }
                tokio::time::sleep(std::time::Duration::from_secs(
                    crate::mcp_clients::HEARTBEAT_SECS,
                ))
                .await;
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
mod tests {
    use super::*;

    #[test]
    fn tool_failures_become_is_error_results_and_protocol_errors_stay() {
        let failed =
            tool_failure_as_result(Err(ErrorData::invalid_params("no such profile 1234", None)))
                .unwrap();
        assert_eq!(failed.is_error, Some(true));
        assert!(serde_json::to_string(&failed)
            .unwrap()
            .contains("no such profile 1234"));
        let internal = tool_failure_as_result(Err(internal("disk full"))).unwrap();
        assert_eq!(internal.is_error, Some(true));

        for protocol in [
            ErrorData::invalid_params("tool not found", None),
            ErrorData::invalid_params("failed to deserialize parameters: missing field `id`", None),
            ErrorData::method_not_found::<rmcp::model::CallToolRequestMethod>(),
        ] {
            assert!(tool_failure_as_result(Err(protocol)).is_err());
        }
    }

    /// A launcher over a throwaway data root, for tests that never launch a
    /// real browser.
    pub(super) fn test_launcher() -> Arc<crate::launch::Launcher> {
        use std::sync::OnceLock;
        static ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
        let root = ROOT.get_or_init(|| {
            let d =
                std::env::temp_dir().join(format!("hollow-mcp-launcher-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            d
        });
        Arc::new(crate::launch::Launcher::new(root))
    }

    use hollow_core::{Accent, ProxyId, ProxyKind, Theme};
    use hollow_store::{MasterKey, SecretBox};

    /// An agent runner over the throwaway root, never reaching a browser in
    /// these tests: the tool tests that start tasks use profiles whose data
    /// directory is blocked, the same trick the HTTP route tests use.
    pub(super) fn test_runner(
        service: Arc<Service>,
        launcher: Arc<crate::launch::Launcher>,
    ) -> Arc<crate::agent::AgentRunner> {
        Arc::new(crate::agent::AgentRunner::new(
            launcher,
            service,
            "/tmp/hollow-mcp-agent",
        ))
    }

    pub(super) fn service() -> Arc<Service> {
        // In-memory, so these tests touch no files. The on-disk paths are
        // covered by the store's own tests and the HTTP suite.
        let secrets = Arc::new(SecretBox::new(&MasterKey::from_bytes([5u8; 32])));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        Arc::new(Service::new(
            conn,
            secrets,
            Arc::new(crate::appearance::Appearance::transient()),
        ))
    }

    /// A client that says hello over an in-memory pipe gets recorded with its
    /// name and version, and marked ended when it hangs up.
    #[tokio::test]
    async fn a_connecting_client_is_recorded_and_ended_on_disconnect() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let root = std::env::temp_dir().join(format!("hollow-mcp-seen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let launcher = Arc::new(crate::launch::Launcher::new(&root));
        let svc = service();
        let agents = test_runner(svc.clone(), launcher.clone());

        let (client_io, server_io) = tokio::io::duplex(64 * 1024);
        let (server_r, server_w) = tokio::io::split(server_io);
        let server = tokio::spawn(serve_on(svc, launcher, agents, (server_r, server_w)));

        let (client_r, mut client_w) = tokio::io::split(client_io);
        let init = serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": { "name": "claude-ai", "version": "0.14.0" }
            }
        });
        client_w.write_all(format!("{init}\n").as_bytes()).await.unwrap();
        let mut lines = BufReader::new(client_r).lines();
        let reply = lines.next_line().await.unwrap().unwrap();
        assert!(reply.contains("\"id\":1"), "{reply}");
        let done = serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        client_w.write_all(format!("{done}\n").as_bytes()).await.unwrap();

        let mut seen = Vec::new();
        for _ in 0..50 {
            seen = crate::mcp_clients::list(&root, crate::mcp_clients::now_secs());
            if !seen.is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].name, "claude-ai");
        assert_eq!(seen[0].version.as_deref(), Some("0.14.0"));
        assert!(seen[0].connected);

        drop(client_w);
        drop(lines);
        let _ = tokio::time::timeout(std::time::Duration::from_secs(5), server).await;
        let after = crate::mcp_clients::list(&root, crate::mcp_clients::now_secs());
        assert!(!after[0].connected, "a clean disconnect ends the record");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn profile_tools_accept_tags_and_folder_without_adding_tools() {
        let tools = Toolset::tool_router().list_all();
        assert_eq!(tools.len(), 68);
        for name in ["create_profile", "update_profile"] {
            let t = tools.iter().find(|t| t.name == name).unwrap();
            let schema = serde_json::to_string(&t.input_schema).unwrap();
            assert!(schema.contains("\"tags\"") && schema.contains("\"folder\""), "{name}: {schema}");
        }
    }

    fn input() -> ProxyInput {
        ProxyInput {
            name: "residential".into(),
            kind: ProxyKind::Socks5,
            host: "proxy.example".into(),
            port: 1080,
            username: Some("alice".into()),
            password: Some("hunter2".into()),
            socks_remote_dns: Some(true),
            expected_country: Some("PT".into()),
            expected_ip: None,
            preserve_credentials: false,
        }
    }

    /// A proxy with credentials, created through the tool.
    async fn with_proxy(t: &Toolset) -> String {
        let out = t.create_proxy(Parameters(input())).await.unwrap();
        out.structured_content.unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    pub(super) fn text(r: &CallToolResult) -> String {
        r.content[0].as_text().unwrap().text.clone()
    }

    /// The redaction guarantee, from the tool side. Nothing this crate returns
    /// has a field a password could go in, and this is the test that would fail
    /// first if someone started returning a stored config directly.
    #[tokio::test]
    async fn no_tool_returns_a_credential() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let created = with_proxy(&t).await;

        let results = [
            text(&t.list_proxies().await.unwrap()),
            text(
                &t.get_proxy(Parameters(ByProxyId { id: created }))
                    .await
                    .unwrap(),
            ),
        ];
        for body in &results {
            assert!(!body.contains("hunter2"), "leaked: {body}");
            assert!(!body.contains("alice"), "leaked: {body}");
            assert!(body.contains("has_credentials"), "not flagged: {body}");
        }
    }

    /// The credentials must actually have been stored, or the tests above would
    /// pass on an API that quietly threw the secrets away.
    #[tokio::test]
    async fn credentials_really_are_stored() {
        let svc = service();
        let t = Toolset::new(
            svc.clone(),
            test_launcher(),
            test_runner(svc.clone(), test_launcher()),
        );
        let id = with_proxy(&t).await;

        let opened = svc.get_proxy(&proxy_id(&id).unwrap()).await.unwrap();
        assert!(opened.has_credentials);
    }

    /// The tool list is the model's first impression of the API.
    #[tokio::test]
    async fn the_tool_list_is_complete_and_advertises_no_output_secret() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let tools = t.tool_router.list_all();

        let names: Vec<_> = tools.iter().map(|t| t.name.as_ref()).collect();
        for expected in [
            "list_proxies",
            "get_proxy",
            "create_proxy",
            "update_proxy",
            "delete_proxy",
            "list_identities",
            "get_identity",
            "create_identity",
            "update_identity",
            "delete_identity",
            "list_profiles",
            "get_profile",
            "create_profile",
            "update_profile",
            "delete_profile",
            "get_appearance",
            "set_appearance",
            "launch_profile",
            "stop_profile",
            "list_running",
            "fingerprint_profile",
            "list_cookies",
            "import_cookies",
            "delete_cookie",
            "clear_cookies",
            "export_cookies",
            "export_profile",
            "inspect_archive",
            "import_archive",
            "run_task",
            "list_tasks",
            "get_task",
            "cancel_task",
            "get_agent_config",
            "set_agent_config",
            "test_proxy",
            "coherence_profile",
            "fix_coherence",
            "fix_coherence_finding",
            "purge_waf_tokens",
        ] {
            assert!(
                names.contains(&expected),
                "{expected} is missing from {names:?}"
            );
        }

        let create = tools.iter().find(|t| t.name == "create_proxy").unwrap();
        let schema = serde_json::to_value(&create.input_schema).unwrap();
        assert!(
            schema["properties"]["password"].is_object(),
            "create_proxy does not accept a password: {schema}"
        );

        // `password` is an input only. An output schema that mentioned it would
        // be a promise the code does not keep, and a model would act on it.
        for tool in &tools {
            let Some(out) = &tool.output_schema else {
                continue;
            };
            let rendered = serde_json::to_string(out).unwrap();
            assert!(
                !rendered.contains("password"),
                "{} advertises a password in its output schema",
                tool.name
            );
        }
    }

    /// A bad id is the caller's mistake, not a store failure.
    #[tokio::test]
    async fn a_malformed_id_is_invalid_params() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let err = t
            .get_proxy(Parameters(ByProxyId { id: "nope".into() }))
            .await
            .unwrap_err();
        assert_eq!(err.code.0, -32602, "got {err}");
    }

    /// ...and a well-formed id that does not exist is also the caller's
    /// mistake, rather than an internal error.
    #[tokio::test]
    async fn a_missing_id_is_not_an_internal_error() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let missing = "00000000-0000-4000-8000-000000000000".to_string();
        let err = t
            .get_proxy(Parameters(ByProxyId { id: missing }))
            .await
            .unwrap_err();
        assert_eq!(err.code.0, -32602, "got {err}");
        assert!(err.message.contains("not found"), "got {}", err.message);
    }

    #[tokio::test]
    async fn proxies_round_trip() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let id = with_proxy(&t).await;

        let updated = t
            .update_proxy(Parameters(ReplaceProxy {
                id: id.clone(),
                proxy: ProxyInput {
                    name: "renamed".into(),
                    kind: ProxyKind::Http,
                    host: "h2".into(),
                    port: 8081,
                    // Carried over from the socks5 original; a plain HTTP proxy
                    // has no remote-DNS option, and the store says so.
                    socks_remote_dns: Some(false),
                    ..input()
                },
            }))
            .await
            .unwrap();
        let v = updated.structured_content.unwrap();
        assert_eq!(v["name"], "renamed");
        assert_eq!(v["kind"], "http");
        assert_eq!(v["port"], 8081);
        // These credentials were restated, so a replacement keeps them.
        assert_eq!(v["has_credentials"], true);

        // A replacement that *omits* the credentials drops them. This is the
        // half that is easy to get wrong: a patch-style update would silently
        // keep them, and the proxy would then fail to authenticate.
        let stripped = t
            .update_proxy(Parameters(ReplaceProxy {
                id: id.clone(),
                proxy: ProxyInput {
                    username: None,
                    password: None,
                    ..input()
                },
            }))
            .await
            .unwrap();
        assert_eq!(
            stripped.structured_content.unwrap()["has_credentials"],
            false,
            "credentials survived an update that omitted them"
        );

        t.delete_proxy(Parameters(ByProxyId { id: id.clone() }))
            .await
            .unwrap();

        // A second delete is a miss, not a crash.
        let err = t
            .delete_proxy(Parameters(ByProxyId { id }))
            .await
            .unwrap_err();
        assert_eq!(err.code.0, -32602);
    }

    /// Invalid input is rejected before it reaches the store.
    #[tokio::test]
    async fn an_invalid_proxy_is_rejected() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let err = t
            .create_proxy(Parameters(ProxyInput {
                name: "bad".into(),
                kind: ProxyKind::Http,
                host: "   ".into(),
                ..input()
            }))
            .await
            .unwrap_err();
        assert_eq!(err.code.0, -32602, "got {err}");
    }

    /// A username without a password is the sort of thing a model produces when
    /// it is guessing, and silently storing a half-configured proxy just moves
    /// the failure to the first request through it.
    #[tokio::test]
    async fn a_username_without_a_password_is_rejected() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let err = t
            .create_proxy(Parameters(ProxyInput {
                name: "half".into(),
                password: None,
                ..input()
            }))
            .await
            .unwrap_err();
        assert_eq!(err.code.0, -32602, "got {err}");
    }

    #[tokio::test]
    async fn profiles_round_trip() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let p = t
            .create_profile(Parameters(ProfileSpec {
                name: "alpha".into(),
                ..Default::default()
            }))
            .await
            .unwrap();
        let id = p.structured_content.unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let got = t
            .get_profile(Parameters(ByProfileId { id: id.clone() }))
            .await
            .unwrap();
        assert_eq!(got.structured_content.unwrap()["name"], "alpha");

        let listed = t.list_profiles().await.unwrap();
        assert!(text(&listed).contains("alpha"));

        t.delete_profile(Parameters(ByProfileId { id }))
            .await
            .unwrap();
        let listed = t.list_profiles().await.unwrap();
        assert!(!text(&listed).contains("alpha"));
    }

    /// An agent has to be able to configure a profile, not just create one.
    /// Without this the settings work would be reachable only from the panel.
    #[tokio::test]
    async fn settings_can_be_set_and_changed_through_mcp() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let created = t
            .create_profile(Parameters(ProfileSpec {
                name: "configurable".into(),
                settings: Some(hollow_core::BrowserSettings {
                    headless: true,
                    user_agent: Some("Hollow/1.0".into()),
                    ..Default::default()
                }),
                ..Default::default()
            }))
            .await
            .unwrap();
        let content = created.structured_content.unwrap();
        assert_eq!(content["settings"]["headless"], true);
        let id = content["id"].as_str().unwrap().to_string();

        let updated = t
            .update_profile(Parameters(UpdateProfile {
                id: id.clone(),
                spec: ProfileSpec {
                    name: "renamed".into(),
                    settings: Some(hollow_core::BrowserSettings {
                        hide_automation: true,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            }))
            .await
            .unwrap();
        let after = updated.structured_content.unwrap();
        assert_eq!(after["name"], "renamed");
        // `settings` is atomic, so headless went back to its default. Asserted
        // so the rule is visible to whoever changes it later.
        assert_eq!(after["settings"]["headless"], false);
        assert_eq!(after["settings"]["hide_automation"], true);
        assert_eq!(after["id"], id.as_str());
    }

    /// A reserved flag has to be refused here too. If the MCP path skipped
    /// validation, an agent could configure a profile that later launches with
    /// a shared data directory.
    #[tokio::test]
    async fn a_reserved_argument_is_refused_through_mcp() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let err = t
            .create_profile(Parameters(ProfileSpec {
                name: "escapee".into(),
                settings: Some(hollow_core::BrowserSettings {
                    extra_args: vec!["--remote-debugging-port=1".into()],
                    ..Default::default()
                }),
                ..Default::default()
            }))
            .await
            .unwrap_err();
        assert_eq!(err.code.0, -32602, "got {err}");
    }

    #[tokio::test]
    async fn updating_a_profile_that_does_not_exist_reports_not_found() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let err = t
            .update_profile(Parameters(UpdateProfile {
                id: uuid::Uuid::new_v4().to_string(),
                spec: ProfileSpec {
                    name: "ghost".into(),
                    ..Default::default()
                },
            }))
            .await
            .unwrap_err();
        assert_eq!(err.code.0, -32602, "got {err}");
    }

    /// The two front ends must not drift: this runs the same operation the
    /// HTTP handler runs, through the shared service.
    #[tokio::test]
    async fn the_shared_service_is_the_one_underneath() {
        let svc = service();
        let t = Toolset::new(
            svc.clone(),
            test_launcher(),
            test_runner(svc.clone(), test_launcher()),
        );
        let id = with_proxy(&t).await;

        // Read it back through the service the HTTP handlers use.
        let view = svc.get_proxy(&proxy_id(&id).unwrap()).await.unwrap();
        assert_eq!(view.name, "residential");
        assert!(view.has_credentials);
        assert!(!format!("{view:?}").contains("hunter2"));
    }

    /// A skin set over MCP is the skin the HTTP panel renders. Two front ends
    /// holding their own copy is how a preference set one way silently does
    /// nothing in the other.
    #[tokio::test]
    async fn a_skin_set_over_mcp_is_the_one_the_http_side_serves() {
        let svc = service();
        let t = Toolset::new(
            svc.clone(),
            test_launcher(),
            test_runner(svc.clone(), test_launcher()),
        );

        let set = t
            .set_appearance(Parameters(Skin {
                accent: Accent::Moss,
                theme: Theme::Dark,
                ..Default::default()
            }))
            .await
            .unwrap();

        let out = text(&set);
        // Field order is serde's, not the declaration order, so this also
        // pins the wire shape a model will read.
        assert_eq!(
            out,
            r#"{"accent":"moss","density":"comfortable","radius":"rounded","theme":"dark"}"#
        );

        // The same value, read back through the service the HTTP handlers use.
        assert_eq!(svc.get_skin().await.accent, Accent::Moss);
        assert!(text(&t.get_appearance().await.unwrap()).contains("moss"));
    }

    /// An id that parses but belongs to no row, and an id of the wrong type
    /// entirely, both have to fail cleanly.
    #[tokio::test]
    async fn ids_do_not_cross_over() {
        let svc = service();
        let t = Toolset::new(
            svc.clone(),
            test_launcher(),
            test_runner(svc.clone(), test_launcher()),
        );
        let proxy = with_proxy(&t).await;

        let profile = t
            .create_profile(Parameters(ProfileSpec {
                name: "p".into(),
                ..Default::default()
            }))
            .await
            .unwrap();
        let prof = profile.structured_content.unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        // A profile id is a valid UUID, so it parses; it just is not a proxy.
        let err = t
            .get_proxy(Parameters(ByProxyId { id: prof.clone() }))
            .await
            .unwrap_err();
        assert_eq!(err.code.0, -32602, "got {err}");
        assert!(svc.get_proxy(&proxy_id(&proxy).unwrap()).await.is_ok());
        assert!(ProxyId::new() != proxy_id(&proxy).unwrap());
        // ...and the same value is a perfectly good profile id, so crossing the
        // types is a miss rather than a type error.
        assert!(svc
            .delete_profile(&profile_id(&prof).unwrap())
            .await
            .is_ok());
    }
}

#[cfg(test)]
mod launch_tool_tests {
    use super::tests::test_launcher;
    use super::tests::*;
    use super::*;
    use hollow_core::ProxyKind;

    /// The launch tool has to be discoverable. A capability that exists but is
    /// not advertised is a capability no agent will ever use.
    #[tokio::test]
    async fn the_launch_tools_are_advertised() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let names: Vec<_> = t
            .tool_router
            .list_all()
            .iter()
            .map(|x| x.name.to_string())
            .collect();
        for expected in ["launch_profile", "stop_profile"] {
            assert!(names.contains(&expected.to_string()), "{expected} missing");
        }
    }

    /// `themed` must be optional with a false default, so a caller that knows
    /// nothing about theming can still launch.
    #[tokio::test]
    async fn themed_is_optional_and_defaults_to_false() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let launch = t
            .tool_router
            .list_all()
            .into_iter()
            .find(|x| x.name == "launch_profile")
            .unwrap();
        let schema = serde_json::to_value(&launch.input_schema).unwrap();
        let required = schema.get("required").and_then(|r| r.as_array());
        assert!(
            !required.is_some_and(|r| r.contains(&serde_json::json!("themed"))),
            "themed must be optional: {schema}"
        );
        assert!(schema["properties"]["themed"].is_object(), "{schema}");
    }

    /// Cookie reads against a stopped profile must refuse rather than claim an
    /// empty jar — same contract as fingerprint.
    #[tokio::test]
    async fn listing_cookies_of_a_stopped_profile_says_it_is_not_running() {
        let svc = service();
        let t = Toolset::new(
            svc.clone(),
            test_launcher(),
            test_runner(svc.clone(), test_launcher()),
        );
        let profile = svc.create_profile("mcp-cookies".into()).await.unwrap();
        let err = t
            .list_cookies(Parameters(ByProfileId {
                id: profile.id.to_string(),
            }))
            .await
            .unwrap_err();
        assert_eq!(err.code.0, -32602, "got {err}");
        assert!(
            err.message.contains("not running"),
            "message should say not running: {err}"
        );
    }

    /// An import into a stopped profile stages rather than refuses: the tool
    /// answer says so, and the import is actually parked in the store for the
    /// next launch to drain.
    #[tokio::test]
    async fn importing_cookies_into_a_stopped_profile_stages_them() {
        let svc = service();
        let t = Toolset::new(
            svc.clone(),
            test_launcher(),
            test_runner(svc.clone(), test_launcher()),
        );
        let profile = svc.create_profile("mcp-stage".into()).await.unwrap();
        let out = t
            .import_cookies(Parameters(ImportCookies {
                id: profile.id.to_string(),
                content: "example.com\tFALSE\t/\tFALSE\t0\tsid\tsecret\n".into(),
            }))
            .await
            .unwrap();
        let v = out.structured_content.unwrap();
        assert_eq!(v["staged"], true, "{v}");
        assert_eq!(
            v["cookies"].as_array().map(|a| a.len()),
            Some(0),
            "nothing is set in a browser that is not up: {v}"
        );
        let staged = svc.staged_cookie_import_count(&profile.id).await.unwrap();
        assert_eq!(staged, 1, "import was not staged: {v}");
    }

    /// An unreadable body is refused even on a stopped profile: staging only
    /// parks imports worth a launch, never garbage.
    #[tokio::test]
    async fn importing_an_unreadable_body_infos_the_caller() {
        let svc = service();
        let t = Toolset::new(
            svc.clone(),
            test_launcher(),
            test_runner(svc.clone(), test_launcher()),
        );
        let profile = svc.create_profile("mcp-garbage".into()).await.unwrap();
        let err = t
            .import_cookies(Parameters(ImportCookies {
                id: profile.id.to_string(),
                content: "this is not a cookie file at all\n".into(),
            }))
            .await
            .unwrap_err();
        assert_eq!(err.code.0, -32602, "got {err}");
        let staged = svc.staged_cookie_import_count(&profile.id).await.unwrap();
        assert_eq!(staged, 0, "garbage must not be staged");
    }

    /// A fingerprint request for a profile that was never launched must say so
    /// in terms a model can relay, rather than reporting a clean bill of health
    /// for a browser that was never inspected.
    #[tokio::test]
    async fn a_fingerprint_of_a_stopped_profile_says_it_was_not_inspected() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let svc = t.service.clone();
        let profile = svc.create_profile("mcp-fingerprint".into()).await.unwrap();

        let err = t
            .fingerprint_profile(Parameters(ByProfileId {
                id: profile.id.to_string(),
            }))
            .await
            .unwrap_err();
        let text = err.message.to_string();
        assert!(text.contains("not running"), "{text}");
        assert!(text.contains("launch"), "{text}");
    }

    /// Checks and its fixes are reachable over MCP, not only HTTP (audit P2-1).
    #[tokio::test]
    async fn checks_can_be_run_and_fixed_over_mcp() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let profile = t.service.create_profile("mcp-checks".into()).await.unwrap();
        let id = profile.id.to_string();

        let report = t
            .coherence_profile(Parameters(ByProfileId { id: id.clone() }))
            .await
            .unwrap()
            .structured_content
            .unwrap();
        assert!(report["score"].is_number(), "{report}");
        let findings: Vec<String> = report["audit_findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["id"].as_str().unwrap().to_string())
            .collect();
        let target = findings
            .iter()
            .find(|f| *f == "entropy_defenses_incomplete" || *f == "invalid_hardware_specs")
            .cloned()
            .expect("a fresh profile has a fixable finding");

        let fixed = t
            .fix_coherence_finding(Parameters(ByProfileFinding {
                id: id.clone(),
                finding: target.clone(),
            }))
            .await
            .unwrap()
            .structured_content
            .unwrap();
        assert!(
            !fixed["applied_fixes"].as_array().unwrap().is_empty(),
            "{fixed}"
        );
        assert!(!fixed["report"]["audit_findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["id"] == target.as_str()));

        let err = t
            .fix_coherence_finding(Parameters(ByProfileFinding {
                id: id.clone(),
                finding: "nope".into(),
            }))
            .await
            .unwrap_err();
        assert!(err.message.contains("nope"), "{}", err.message);

        let all = t
            .fix_coherence(Parameters(ByProfileId { id: id.clone() }))
            .await
            .unwrap()
            .structured_content
            .unwrap();
        assert!(all["after_score"].is_number(), "{all}");

        // A stopped profile is purged in its cookie database.
        let purged = t
            .purge_waf_tokens(Parameters(ByProfileId { id }))
            .await
            .unwrap()
            .structured_content
            .unwrap();
        assert_eq!(purged["mode"], "offline_db", "{purged}");
        assert_eq!(purged["purged"].as_array().map(Vec::len), Some(0));
    }

    /// An unknown profile is a lookup failure, not "not running". The two have
    /// different remedies and collapsing them sends the user looking in the
    /// wrong place.
    #[tokio::test]
    async fn a_fingerprint_of_an_unknown_profile_is_a_lookup_failure() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let err = t
            .fingerprint_profile(Parameters(ByProfileId {
                id: uuid::Uuid::new_v4().to_string(),
            }))
            .await
            .unwrap_err();
        let text = err.message.to_string();
        assert!(!text.contains("not running"), "{text}");
    }

    /// A themed launch with no vendored engine must explain itself. A model that
    /// only sees a failure string has nothing to tell the user.
    #[tokio::test]
    async fn a_themed_launch_without_an_engine_explains_why() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let svc = t.service.clone();
        let profile = svc.create_profile("mcp-themed".into()).await.unwrap();

        let err = t
            .launch_profile(Parameters(ByProfile {
                id: profile.id.to_string(),
                themed: true,
            }))
            .await
            .unwrap_err();
        let text = err.message.to_string();
        assert!(text.contains("no_vendored_engine"), "{text}");
        assert!(text.contains("137"), "{text}");
    }

    /// The tool must never return anything that could carry a proxy password.
    /// The launch path resolves a profile's proxy internally, so this is the
    /// place a credential could most plausibly escape.
    #[tokio::test]
    async fn a_launch_never_returns_a_credential() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let svc = t.service.clone();
        let proxy = svc
            .create_proxy(ProxyInput {
                name: "secret".into(),
                kind: ProxyKind::Socks5,
                host: "p.example".into(),
                port: 1080,
                username: Some("alice".into()),
                password: Some("hunter2".into()),
                socks_remote_dns: Some(true),
                expected_country: None,
                expected_ip: None,
                preserve_credentials: false,
            })
            .await
            .unwrap();
        let profile = svc.create_profile("with-proxy".into()).await.unwrap();
        svc.update_profile(
            &profile.id,
            ProfileSpec {
                name: profile.name.clone(),
                proxy_id: Some(Some(proxy.id)),
                ..Default::default()
            },
        )
        .await
        .unwrap();

        let res = t
            .launch_profile(Parameters(ByProfile {
                id: profile.id.to_string(),
                themed: false,
            }))
            .await;
        let body = match res {
            Ok(r) => text(&r),
            // A launch that failed must not have leaked the secret in the error.
            Err(e) => e.message.to_string(),
        };
        assert!(!body.contains("hunter2"), "leaked: {body}");
        assert!(!body.contains("alice"), "leaked: {body}");
    }

    // ---- agent tasks ----

    /// A profile whose data directory is blocked, so a task on it fails at
    /// launch: the tools are exercised end to end without a browser.
    async fn blocked_profile(t: &Toolset) -> String {
        let profile = t.service.create_profile("blocked".into()).await.unwrap();
        let root = test_launcher().data_root().to_path_buf();
        std::fs::create_dir_all(root.join("profiles")).unwrap();
        std::fs::write(root.join("profiles").join(profile.id.to_string()), "x").unwrap();
        profile.id.to_string()
    }

    fn run_args(id: &str, wait: bool) -> RunTask {
        RunTask {
            id: id.into(),
            spec: crate::agent::TaskSpec {
                task: "summarise the page".into(),
                url: None,
                max_steps: Some(2),
                credentials: vec![],
                ..Default::default()
            },
            wait: Some(wait),
        }
    }

    fn text_of(r: CallToolResult) -> String {
        text(&r)
    }

    #[tokio::test]
    async fn a_task_started_without_waiting_can_be_polled_and_cancelled() {
        let svc = service();
        let t = Toolset::new(
            svc.clone(),
            test_launcher(),
            test_runner(svc.clone(), test_launcher()),
        );
        let id = blocked_profile(&t).await;

        let out = t.run_task(Parameters(run_args(&id, false))).await.unwrap();
        let body = text_of(out);
        let view: crate::agent::TaskView = serde_json::from_str(&body)
            .unwrap_or_else(|_| panic!("run_task did not return a task view: {body}"));
        assert_eq!(view.state, crate::agent::TaskState::Queued);
        let task_id = view.id.to_string();

        let listed = text_of(t.list_tasks().await.unwrap());
        assert!(
            listed.contains(&task_id),
            "list_tasks missed {task_id}: {listed}"
        );

        // The task fails on its own, having never reached a browser.
        let mut final_state = String::new();
        for _ in 0..100 {
            let out = t
                .get_task(Parameters(ByTaskId {
                    id: task_id.clone(),
                }))
                .await
                .unwrap();
            let body = text_of(out);
            let view: crate::agent::TaskView =
                serde_json::from_str(&body).unwrap_or_else(|_| panic!("not a view: {body}"));
            if !view.state.is_live() {
                final_state = format!("{:?}", view.state);
                assert!(view.error.unwrap().contains("could not start"), "{body}");
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(!final_state.is_empty(), "the task never settled");
    }

    #[tokio::test]
    async fn a_task_on_an_unknown_profile_is_invalid_params() {
        let svc = service();
        let t = Toolset::new(
            svc.clone(),
            test_launcher(),
            test_runner(svc.clone(), test_launcher()),
        );
        let err = t
            .run_task(Parameters(run_args(
                &uuid::Uuid::new_v4().to_string(),
                false,
            )))
            .await
            .unwrap_err();
        assert!(err.message.contains("no such profile"), "{}", err.message);
    }

    #[tokio::test]
    async fn the_agent_config_tools_round_trip_without_echoing_the_key() {
        let svc = service();
        let t = Toolset::new(
            svc.clone(),
            test_launcher(),
            test_runner(svc.clone(), test_launcher()),
        );

        let out = t
            .set_agent_config(Parameters(crate::agent::AgentConfigInput {
                base_url: Some("http://127.0.0.1:9/v1".into()),
                model: Some("m".into()),
                api_key: Some("sk-mcp-test".into()),
                endpoints: None,
                active_endpoint_id: None,
            }))
            .await
            .unwrap();
        let body = text_of(out);
        assert!(body.contains("\"has_api_key\":true"), "{body}");
        assert!(!body.contains("sk-mcp-test"), "the key leaked: {body}");

        let out = t.get_agent_config().await.unwrap();
        let body = text_of(out);
        assert!(!body.contains("sk-mcp-test"), "{body}");
    }
}
