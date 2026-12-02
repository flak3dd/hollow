//! The HTTP front end.
//!
//! # Two admission layers, and why
//!
//! There are two routers, and the split between them is the whole security
//! design of this file:
//!
//! * [`api`] is admitted by [`admit`], which requires the `Host` check *and* the
//!   bearer token (either `<data_root>/api.token` or a live ephemeral panel
//!   session token). Every route that reads or mutates state is in it.
//! * [`panel`] is admitted by [`admit_host_only`], which requires the `Host`
//!   check alone. `GET /` serves only the static panel shell — never `api.token`
//!   — and `POST /panel/exchange` redeems a single-use 30-second bootstrap nonce
//!   (requiring same-origin `Origin` and `X-Hollow-Bootstrap: 1`) for an
//!   ephemeral in-memory session token.
//!
//! The `Host` check is not relaxed for the panel. It is the check that rejects a
//! rebound `evil.com`, so a page that cannot pass it never reaches the document
//! that carries the token. `panicking` in the sense that matters: the exemption
//! is one route, visible in the router below, not a flag someone can set.
//!
//! The MCP server has no equivalent exemption, because it has no equivalent
//! problem - see `mcp.rs`.

use crate::agent::{
    AgentConfigInput, AgentError, AgentRunner, ResumeTaskRequest, TaskId, TaskSpec,
};
use crate::auth::{Auth, AuthError};
use crate::batches::BatchSpec;
use crate::launch::{LaunchError, Launcher};
use crate::playbooks::{PlaybookInput, PromoteHealsRequest, RunPlaybookRequest};
use crate::schedule::{OverlayRunBody, OverlayRunResult, ScheduleSpec};
use crate::service::{ApiError, IdentityInput, ProfileSpec, ProxyInput, Service};
use crate::sessions::{
    SessionAction, SessionError, SessionNetworkConfigRequest, SessionObserveRequest,
    SessionOpenSpec, StopRecordingRequest,
};
use crate::vault::{ScopedTokenInput, VaultSecretInput};
use serde::Deserialize;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use hollow_core::cookie::MAX_COOKIE_FILE_BYTES;
use hollow_core::{IdentityId, ProfileId, ProxyId, Skin};
use std::collections::HashMap;
use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone)]
struct AppState {
    service: Arc<Service>,
    auth: Arc<Auth>,
    /// The launcher. Present on the router rather than inside [`Service`] so
    /// that a launch, which starts a process, is separable from the store
    /// operations that only read and write rows.
    launcher: Arc<Launcher>,
    /// The agent task runner, shared with the MCP front end so a task started
    /// from either is visible to both.
    agents: Arc<AgentRunner>,
    /// Per-minute sliding rate-limit counters keyed by `ScopedTokenRecord.id`.
    rate_windows: Arc<std::sync::Mutex<HashMap<String, (Instant, u32)>>>,
    /// The schedule CRUD/firing coordinator, wired once at startup.
    schedule_coordinator: Arc<crate::schedule::ScheduleCoordinator>,
}

pub fn router(
    service: Arc<Service>,
    auth: Arc<Auth>,
    launcher: Arc<Launcher>,
    agents: Arc<AgentRunner>,
) -> Router {
    let schedules = Arc::new(crate::schedule::ScheduleCoordinator::new(
        service.clone(),
        agents.clone(),
    ));
    router_with_schedules(service, auth, launcher, agents, schedules)
}

fn router_with_schedules(
    service: Arc<Service>,
    auth: Arc<Auth>,
    launcher: Arc<Launcher>,
    agents: Arc<AgentRunner>,
    schedule_coordinator: Arc<crate::schedule::ScheduleCoordinator>,
) -> Router {
    let state = AppState {
        rate_windows: Arc::new(std::sync::Mutex::new(HashMap::new())),
        service,
        auth,
        launcher,
        agents,
        schedule_coordinator,
    };
    // Annotated so the middleware layer can see which state it will extract
    // from; inference cannot work backwards through `with_state`.
    let api = Router::<AppState>::new()
        .route("/healthz", get(healthz))
        .route("/panel/bootstrap", post(panel_bootstrap))
        .route(
            "/auth/tokens",
            get(list_scoped_tokens).post(mint_scoped_token),
        )
        .route("/auth/tokens/{id}", delete(revoke_scoped_token))
        .route(
            "/vault/secrets",
            get(list_vault_secrets).post(create_vault_secret),
        )
        .route(
            "/vault/secrets/{id}",
            get(get_vault_secret)
                .put(update_vault_secret)
                .delete(delete_vault_secret),
        )
        .route("/proxies", get(list_proxies).post(create_proxy))
        .route("/proxies/test", post(test_proxy_draft))
        .route(
            "/proxies/{id}",
            get(get_proxy).put(update_proxy).delete(delete_proxy),
        )
        .route("/proxies/{id}/test", post(test_proxy_saved))
        .route("/identities", get(list_identities).post(create_identity))
        .route(
            "/identities/{id}",
            get(get_identity)
                .put(update_identity)
                .delete(delete_identity),
        )
        .route("/profiles", get(list_profiles).post(create_profile))
        .route(
            "/profiles/{id}",
            get(get_profile)
                .patch(update_profile)
                .delete(delete_profile),
        )
        .route("/profiles/{id}/route", get(get_profile_route))
        .route("/appearance", get(get_appearance).put(put_appearance))
        .route("/running", get(list_running))
        .route("/mcp/tools", get(list_mcp_tools))
        .route("/mcp/clients", get(list_mcp_clients))
        .route("/profiles/{id}/launch", post(launch_profile))
        .route("/profiles/{id}/stop", post(stop_profile))
        .route("/profiles/{id}/fingerprint", post(fingerprint_profile))
        .route(
            "/profiles/{id}/coherence",
            get(coherence_profile).post(coherence_profile),
        )
        .route("/profiles/{id}/coherence/fix", post(fix_coherence_profile))
        .route(
            "/profiles/{id}/coherence/fix/{finding}",
            post(fix_coherence_finding),
        )
        .route(
            "/profiles/{id}/cookies",
            get(list_cookies).delete(clear_cookies),
        )
        .route("/profiles/{id}/cookies/import", post(import_cookies))
        .route("/profiles/{id}/cookies/delete", post(delete_cookie))
        .route("/profiles/{id}/cookies/purge-waf", post(purge_waf_cookies))
        .route("/profiles/{id}/cookies/export", get(export_cookies))
        .route("/profiles/{id}/export", post(export_profile_archive))
        .route("/archives/inspect", post(inspect_archive))
        .route("/archives/import", post(import_archive))
        // Tier 1: Stateful imperative browser sessions
        .route("/profiles/{id}/sessions", post(open_session))
        .route("/sessions", get(list_sessions))
        .route("/sessions/{sid}", get(get_session).delete(close_session))
        .route("/sessions/{sid}/observe", post(session_observe))
        .route("/sessions/{sid}/act", post(session_act))
        .route("/sessions/{sid}/tabs", get(session_tabs))
        .route("/sessions/{sid}/network/watch", post(session_watch_network))
        .route("/sessions/{sid}/network/entries", get(session_read_network))
        .route("/sessions/{sid}/record/start", post(session_record_start))
        .route("/sessions/{sid}/record/stop", post(session_record_stop))
        // Tier 2: Hybrid Playbooks & Quarantined Selector Self-Healing
        .route("/playbooks", get(list_playbooks).post(create_playbook))
        .route(
            "/playbooks/{id}",
            get(get_playbook)
                .put(update_playbook)
                .delete(delete_playbook),
        )
        .route(
            "/playbooks/{id}/promote-heals",
            post(promote_playbook_heals),
        )
        .route("/playbooks/{id}/heals", delete(discard_playbook_heals))
        .route(
            "/profiles/{id}/playbooks/{pid}/run",
            post(run_playbook_http),
        )
        // Tier 3: Durable autonomous sagas + SSE + Human Gate + Fleet Batches
        .route("/profiles/{id}/task", post(start_task))
        .route("/profiles/{id}/tasks", post(start_task))
        .route("/tasks", get(list_tasks))
        .route("/tasks/{id}", get(get_task))
        .route("/tasks/{id}/cancel", post(cancel_task))
        .route("/tasks/{id}/resume", post(resume_task))
        .route("/tasks/{id}/events", get(stream_task_events))
        .route("/tasks/{id}/pause", post(pause_task))
        .route("/tasks/{id}/takeover", post(takeover_task))
        .route("/tasks/{id}/handback", post(handback_task))
        .route("/tasks/{id}/message", post(message_task))
        .route("/tasks/{id}/extend", post(extend_task))
        .route("/tasks/{id}/approve", post(approve_task))
        .route("/tasks/{id}/skip", post(skip_task))
        .route("/tasks/{id}/continue", post(continue_task_run))
        .route("/tasks/{id}/prompt", get(task_prompt))
        .route("/tasks/{id}/artifacts/{name}", get(task_artifact))
        .route("/profiles/{id}/open-window", post(open_profile_window))
        .route("/agent/recipes", get(list_recipes).post(upsert_recipe))
        .route("/agent/recipes/{id}", get(get_recipe).delete(delete_recipe))
        .route("/agent/activity", get(list_activity))
        .route("/agent/models", get(list_provider_models))
        .route("/agent/providers/detect", get(detect_providers))
        .route("/batches", get(list_batches).post(start_batch))
        .route("/batches/{id}", get(get_batch))
        .route("/batches/{id}/cancel", post(cancel_batch))
        .route("/batches/{id}/events", get(stream_batch_events))
        .route("/agent/config", get(get_agent_config).put(put_agent_config))
        .route("/agent/config/health", get(get_agent_config_health))
        .route("/agent/schedules", get(list_schedules))
        .route("/agent/schedules", post(upsert_schedule))
        .route("/agent/schedules/{id}", get(get_schedule))
        .route("/agent/schedules/{id}/active", put(set_schedule_active))
        .route("/agent/schedules/{id}/runs", get(list_schedule_runs))
        .route("/agent/schedules/{id}", delete(delete_schedule))
        .route("/agent/budget", get(budget_snapshot))
        .route("/agent/overlay-run", post(overlay_run))
        // `from_fn` cannot extract `State`; `from_fn_with_state` is the variant
        // that can. The layer is the only place a request is admitted, so this
        // is also the only place a future route could bypass it.
        .layer(axum::middleware::from_fn_with_state(state.clone(), admit));

    // Host-gated panel shell (never carries `api.token`) + single-use nonce
    // exchange for native `HollowApp` panel launches.
    let panel = Router::<AppState>::new()
        .route("/", get(panel_document))
        // Browsers ask for this on every panel load; answer "no icon" rather
        // than a 404 in the console.
        .route("/favicon.ico", get(|| async { StatusCode::NO_CONTENT }))
        .route("/panel/exchange", post(panel_exchange))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            admit_host_only,
        ));

    api.merge(panel)
        .with_state(state)
        .layer(axum::middleware::map_response(json_error_bodies))
}

/// The largest error body [`json_error_bodies`] will rewrite. Error bodies that
/// are not JSON are axum's own one-line rejections; anything bigger is left
/// alone rather than buffered.
const MAX_REWRITTEN_ERROR_BODY: usize = 16 * 1024;

/// A machine-readable code for an HTTP error status, used when a body has none.
fn code_for_status(status: StatusCode) -> &'static str {
    match status {
        StatusCode::BAD_REQUEST => "bad_request",
        StatusCode::UNAUTHORIZED => "unauthorized",
        StatusCode::FORBIDDEN => "forbidden",
        StatusCode::NOT_FOUND => "not_found",
        StatusCode::METHOD_NOT_ALLOWED => "method_not_allowed",
        StatusCode::CONFLICT => "conflict",
        StatusCode::PAYLOAD_TOO_LARGE => "payload_too_large",
        StatusCode::UNSUPPORTED_MEDIA_TYPE => "unsupported_media_type",
        StatusCode::UNPROCESSABLE_ENTITY => "invalid_body",
        StatusCode::TOO_MANY_REQUESTS => "rate_limited",
        StatusCode::BAD_GATEWAY => "bad_gateway",
        s if s.is_server_error() => "internal",
        _ => "error",
    }
}

/// Turns axum's plain-text rejection messages into a sentence a person can act on.
fn plain_error_message(status: StatusCode, text: &str) -> String {
    let text = text.trim();
    for (prefix, lead) in [
        (
            "Failed to deserialize the JSON body into the target type: ",
            "The request body is missing or has a wrong field: ",
        ),
        (
            "Failed to parse the request body as JSON: ",
            "The request body isn't valid JSON: ",
        ),
    ] {
        if let Some(rest) = text.strip_prefix(prefix) {
            return format!("{lead}{rest}");
        }
    }
    if text.starts_with("Expected request with `Content-Type: application/json`") {
        return "Send the request body as JSON with `Content-Type: application/json`.".into();
    }
    if !text.is_empty() && text != "forbidden" {
        return text.to_string();
    }
    match status {
        StatusCode::NOT_FOUND => "There is no API route at this path.".into(),
        StatusCode::METHOD_NOT_ALLOWED => "This route doesn't accept that HTTP method.".into(),
        StatusCode::FORBIDDEN => "This request isn't allowed.".into(),
        StatusCode::UNAUTHORIZED => "An API token is required.".into(),
        s => s.canonical_reason().unwrap_or("Request failed").to_string(),
    }
}

/// Gives every error response the same JSON shape: `{"error": <sentence>,
/// "code": <machine code>}`.
///
/// Handlers already answer with JSON; this catches what they can't, such as
/// axum's own rejections (a malformed body used to come back as `422` plain
/// text), unknown routes and methods, and the auth layer's refusals. JSON
/// bodies and streams are passed through untouched.
async fn json_error_bodies(res: Response) -> Response {
    let status = res.status();
    if !(status.is_client_error() || status.is_server_error()) {
        return res;
    }
    let is_json = res
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| {
            ct.starts_with("application/json") || ct.starts_with("text/event-stream")
        });
    if is_json {
        return res;
    }
    let (mut parts, body) = res.into_parts();
    // axum answers a body that parses but doesn't fit the type (a missing
    // `name`) with 422, while the handlers' own checks (an unknown key)
    // answer 400. One status for "your body is wrong" keeps clients simple;
    // `code: invalid_body` still tells the two apart.
    if status == StatusCode::UNPROCESSABLE_ENTITY {
        parts.status = StatusCode::BAD_REQUEST;
    }
    let text = match axum::body::to_bytes(body, MAX_REWRITTEN_ERROR_BODY).await {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => String::new(),
    };
    let payload = serde_json::json!({
        "error": plain_error_message(status, &text),
        "code": code_for_status(status),
    });
    parts.headers.remove(axum::http::header::CONTENT_LENGTH);
    parts.headers.insert(
        axum::http::header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static("application/json"),
    );
    Response::from_parts(parts, axum::body::Body::from(payload.to_string()))
}

/// A refusal from the auth layer. A missing or wrong token is `401` with a
/// `WWW-Authenticate: Bearer` challenge, because presenting a valid token
/// fixes it; a bad `Host` or duplicated headers stay `403`, because no token
/// will.
fn auth_refusal(e: &AuthError) -> Response {
    match e {
        AuthError::Missing | AuthError::Invalid => (
            StatusCode::UNAUTHORIZED,
            [(axum::http::header::WWW_AUTHENTICATE, "Bearer")],
            Json(serde_json::json!({
                "error": "A valid API token is required. Send it as `Authorization: Bearer <token>`.",
                "code": "unauthorized",
            })),
        )
            .into_response(),
        AuthError::BadHost(_) | AuthError::Ambiguous => forbidden_json("This request isn't allowed."),
    }
}

fn forbidden_json(message: &str) -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(serde_json::json!({ "error": message, "code": "forbidden" })),
    )
        .into_response()
}

/// Rejects anything that is not a loopback request carrying the root token,
/// a panel session token, or an authorized `hlw_tok_...` scoped token.
async fn admit(
    State(state): State<AppState>,
    headers: HeaderMap,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    match state.auth.authorize_headers(&headers) {
        Ok(()) => next.run(req).await,
        Err(e) => {
            if let Ok(Some(scoped_raw)) = state.auth.presented_scoped_bearer(&headers) {
                if let Ok(Some(rec)) = state.service.verify_scoped_token(scoped_raw).await {
                    if !check_rate_limit(&state.rate_windows, &rec.id, rec.rate_limit_per_min) {
                        return (
                            StatusCode::TOO_MANY_REQUESTS,
                            Json(serde_json::json!({
                                "error": "scoped token rate limit exceeded",
                                "code": "rate_limited",
                            })),
                        )
                            .into_response();
                    }
                    if authorize_scoped_request(&rec, req.method(), req.uri().path(), &state.agents)
                        .await
                    {
                        return next.run(req).await;
                    }
                    tracing::warn!(
                        token_id = %rec.id,
                        method = %req.method(),
                        path = %req.uri().path(),
                        "scoped token lacked capability or profile ACL for request"
                    );
                    return forbidden_json("This token isn't allowed to make this request.");
                }
            }
            tracing::warn!(error = %e, "rejected an API request");
            auth_refusal(&e)
        }
    }
}

fn check_rate_limit(
    windows: &std::sync::Mutex<HashMap<String, (Instant, u32)>>,
    token_id: &str,
    limit_per_min: u32,
) -> bool {
    let mut guard = windows.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let entry = guard.entry(token_id.to_string()).or_insert((now, 0));
    if entry.0.elapsed() >= Duration::from_secs(60) {
        *entry = (now, 1);
        true
    } else if entry.1 < limit_per_min {
        entry.1 += 1;
        true
    } else {
        false
    }
}

async fn authorize_scoped_request(
    rec: &hollow_store::ScopedTokenRecord,
    method: &Method,
    path: &str,
    agents: &AgentRunner,
) -> bool {
    let caps = &rec.capabilities;
    let is_read = matches!(*method, Method::GET | Method::HEAD);

    // Scoped tokens can NEVER mint/revoke tokens or unlock panel bootstrap.
    if path.starts_with("/auth/") || path.starts_with("/panel/") {
        return false;
    }
    if path == "/healthz" {
        return true;
    }

    let restricted = !rec.allowed_profiles.is_empty();
    let profile_allowed = |pid: ProfileId| -> bool {
        rec.allowed_profiles.is_empty() || rec.allowed_profiles.contains(&pid)
    };

    let segs: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match segs.as_slice() {
        ["vault", ..] => {
            if restricted {
                return false;
            }
            if is_read {
                caps.observe || caps.manage_vault
            } else {
                caps.manage_vault
            }
        }
        ["proxies", ..] => {
            if restricted {
                return false;
            }
            if is_read {
                caps.observe || caps.manage_proxies
            } else {
                caps.manage_proxies
            }
        }
        ["identities", ..] => {
            if restricted {
                return false;
            }
            if is_read {
                caps.observe || caps.manage_profiles
            } else {
                caps.manage_profiles
            }
        }
        ["appearance"] => {
            if restricted {
                return false;
            }
            if is_read {
                caps.observe || caps.appearance
            } else {
                caps.appearance
            }
        }
        ["running"] => !restricted && caps.observe,
        ["profiles"] => {
            if restricted {
                return false;
            }
            if is_read {
                caps.observe
            } else {
                caps.manage_profiles
            }
        }
        ["profiles", id_str, rest @ ..] => {
            let Ok(uid) = uuid::Uuid::parse_str(id_str) else {
                return false;
            };
            if !profile_allowed(ProfileId::from_uuid(uid)) {
                return false;
            }
            match rest {
                [] => match *method {
                    Method::GET => caps.observe,
                    Method::DELETE => caps.delete_profiles,
                    _ => caps.manage_profiles,
                },
                ["route"] => caps.observe,
                ["launch"] | ["stop"] => caps.session_act || caps.run_tasks || caps.run_playbooks,
                ["fingerprint"] => caps.fingerprint,
                ["coherence"] => caps.fingerprint || caps.observe,
                ["coherence", "fix"] | ["coherence", "fix", _] => {
                    caps.manage_profiles || caps.fingerprint
                }
                ["cookies", ..] => caps.manage_cookies,
                ["export"] => caps.manage_profiles,
                ["sessions"] => caps.observe || caps.session_act,
                ["task"] | ["tasks"] => caps.run_tasks,
                ["playbooks", _, "run"] => caps.run_playbooks,
                _ => false,
            }
        }
        ["sessions"] => !restricted && caps.observe,
        ["sessions", sid, rest @ ..] => {
            if restricted {
                let Ok(pid) = agents.sessions().profile_of(sid).await else {
                    return false;
                };
                if !profile_allowed(pid) {
                    return false;
                }
            }
            match rest {
                [] => {
                    if is_read {
                        caps.observe
                    } else {
                        caps.session_act
                    }
                }
                ["observe"] | ["tabs"] => caps.observe,
                ["network", "entries"] => caps.observe,
                _ => caps.session_act,
            }
        }
        ["playbooks", ..] => {
            if is_read {
                caps.observe || caps.run_playbooks
            } else {
                !restricted && caps.run_playbooks
            }
        }
        ["tasks"] => !restricted && is_read && (caps.observe || caps.run_tasks),
        ["tasks", tid, ..] => {
            if restricted {
                let Ok(uid) = uuid::Uuid::parse_str(tid) else {
                    return false;
                };
                let Ok(task) = agents.get(&TaskId::from(uid)).await else {
                    return false;
                };
                if !profile_allowed(task.profile_id) {
                    return false;
                }
            }
            if is_read {
                caps.observe || caps.run_tasks
            } else {
                caps.run_tasks
            }
        }
        ["batches", ..] => {
            if restricted {
                return false;
            }
            if is_read {
                caps.observe || caps.run_batches
            } else {
                caps.run_batches
            }
        }
        ["agent", "config"] | ["agent", "config", "health"] => {
            !restricted && is_read && caps.observe
        }
        ["agent", "schedules"] => {
            if is_read {
                !restricted && (caps.observe || caps.manage_profiles)
            } else {
                !restricted && caps.manage_profiles
            }
        }
        ["agent", "schedules", id_str, "active"] => {
            if !is_valid_schedule_id(id_str) {
                return false;
            }
            !restricted && caps.manage_profiles
        }
        ["agent", "schedules", id_str, "runs"] => {
            if !is_valid_schedule_id(id_str) {
                return false;
            }
            !restricted && is_read && (caps.observe || caps.manage_profiles)
        }
        ["agent", "schedules", id_str] => {
            if !is_valid_schedule_id(id_str) {
                return false;
            }
            if is_read {
                !restricted && (caps.observe || caps.manage_profiles)
            } else {
                !restricted && caps.manage_profiles
            }
        }
        ["agent", "budget"] => !restricted && is_read && caps.observe,
        ["agent", "overlay-run"] => {
            if restricted {
                return false;
            }
            caps.run_tasks || caps.run_playbooks || caps.session_act
        }
        ["archives", ..] => !restricted && caps.manage_profiles,
        _ => false,
    }
}

/// Rejects anything that is not a loopback request. See [`admit`].
async fn admit_host_only(
    State(state): State<AppState>,
    headers: HeaderMap,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    if let Err(e) = state.auth.authorize_host_headers(&headers) {
        tracing::warn!(error = %e, "rejected a panel request");
        return (StatusCode::FORBIDDEN, "forbidden").into_response();
    }
    next.run(req).await
}

/// Serves the control panel shell without embedding `api.token`.
async fn panel_document(State(state): State<AppState>) -> Response {
    let skin = state.service.get_skin().await;
    match crate::panel::render(&skin) {
        Some(body) => crate::panel::into_response(body),
        None => crate::panel::error_response(),
    }
}

#[derive(Debug, serde::Deserialize)]
struct PanelExchangeBody {
    nonce: String,
}

/// Mints a single-use, 30-second bootstrap nonce so an authenticated native
/// client (`HollowApp`) can open the web panel without placing `api.token` in
/// any HTTP response or URL history.
async fn panel_bootstrap(State(state): State<AppState>) -> Response {
    let nonce = state.auth.issue_bootstrap_nonce();
    (
        StatusCode::OK,
        [(axum::http::header::CACHE_CONTROL, "no-store")],
        Json(serde_json::json!({ "nonce": nonce })),
    )
        .into_response()
}

/// Redeems a single-use bootstrap nonce for an ephemeral in-memory panel
/// session token (`!= api.token`).
async fn panel_exchange(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PanelExchangeBody>,
) -> Response {
    if let Err(e) = state.auth.authorize_panel_exchange_headers(&headers) {
        tracing::warn!(error = %e, "rejected panel bootstrap exchange headers");
        return (StatusCode::FORBIDDEN, "forbidden").into_response();
    }
    match state.auth.exchange_bootstrap_nonce(&body.nonce) {
        Ok(session_token) => (
            StatusCode::OK,
            [(axum::http::header::CACHE_CONTROL, "no-store")],
            Json(serde_json::json!({ "session_token": session_token })),
        )
            .into_response(),
        Err(e) => {
            tracing::warn!(error = %e, "rejected panel bootstrap nonce");
            (StatusCode::FORBIDDEN, "forbidden").into_response()
        }
    }
}

async fn get_appearance(State(state): State<AppState>) -> Response {
    Json(state.service.get_skin().await).into_response()
}

/// Replaces the skin. A replacement, not a merge; see
/// [`Service::set_skin`].
async fn put_appearance(State(state): State<AppState>, Json(skin): Json<Skin>) -> Response {
    match state.service.set_skin(skin).await {
        Ok(s) => Json(s).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn healthz() -> Response {
    (StatusCode::OK, "ok").into_response()
}

/// The MCP tool catalogue: `{ "count": n, "tools": [{ "name", "description" }] }`.
/// Read-only and static; added so clients stop hard-coding the list.
async fn list_mcp_tools() -> Response {
    let tools: Vec<serde_json::Value> = crate::mcp::tool_catalog()
        .into_iter()
        .map(|(name, description)| serde_json::json!({ "name": name, "description": description }))
        .collect();
    Json(serde_json::json!({ "count": tools.len(), "tools": tools })).into_response()
}

/// AI apps that have connected to `hollow-mcp`:
/// `{ "clients": [{ "name", "version"?, "first_seen", "last_seen", "connected" }] }`,
/// times in Unix seconds, most recent first. Names and times only.
async fn list_mcp_clients(State(s): State<AppState>) -> Response {
    let clients = crate::mcp_clients::list(s.launcher.data_root(), crate::mcp_clients::now_secs());
    Json(serde_json::json!({ "clients": clients })).into_response()
}

/// Every live browser profile and its CDP debug port (`{ "<profile_id>": port }`).
async fn list_running(State(s): State<AppState>) -> Response {
    Json(s.launcher.running_ports().await).into_response()
}

async fn list_proxies(State(s): State<AppState>) -> Response {
    match s.service.list_proxies().await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn get_proxy(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match parse_proxy_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.service.get_proxy(&id).await {
            Ok(v) => Json(v).into_response(),
            Err(e) => e.into_response(),
        },
    }
}

async fn create_proxy(State(s): State<AppState>, Json(input): Json<ProxyInput>) -> Response {
    match s.service.create_proxy(input).await {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn update_proxy(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<ProxyInput>,
) -> Response {
    let id = match parse_proxy_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    if let Err(e) = s.launcher.ensure_proxy_mutable(&s.service, &id).await {
        return e.into_response();
    }
    match s.service.update_proxy(&id, input).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn delete_proxy(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let id = match parse_proxy_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    if let Err(e) = s.launcher.ensure_proxy_mutable(&s.service, &id).await {
        return e.into_response();
    }
    match s.service.delete_proxy(&id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

async fn test_proxy_saved(
    State(s): State<AppState>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    let id = match parse_proxy_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    let draft = if body.iter().all(|b| b.is_ascii_whitespace()) {
        None
    } else {
        match serde_json::from_slice::<ProxyInput>(&body) {
            Ok(input) => Some(input),
            Err(e) => {
                return ApiError::BadRequest(format!("invalid proxy test body: {e}"))
                    .into_response()
            }
        }
    };
    match s.service.test_proxy(&id, draft).await {
        Ok(report) => Json(report).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn test_proxy_draft(State(s): State<AppState>, Json(input): Json<ProxyInput>) -> Response {
    match s.service.test_proxy_input(input).await {
        Ok(report) => Json(report).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn list_identities(State(s): State<AppState>) -> Response {
    match s.service.list_identities().await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn get_identity(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match parse_identity_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.service.get_identity(&id).await {
            Ok(v) => Json(v).into_response(),
            Err(e) => e.into_response(),
        },
    }
}

async fn create_identity(State(s): State<AppState>, Json(input): Json<IdentityInput>) -> Response {
    match s.service.create_identity(input).await {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn update_identity(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<IdentityInput>,
) -> Response {
    match parse_identity_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.service.update_identity(&id, input).await {
            Ok(v) => {
                if let Ok(profiles) = s.service.list_profiles().await {
                    for p in profiles.into_iter().filter(|p| p.identity_id == Some(id)) {
                        if s.launcher.is_running(&p.id).await == Some(true) {
                            let upstream = s.service.profile_proxy(&p.id).await.ok().flatten();
                            let identity = s.service.get_identity(&id).await.ok();
                            s.launcher
                                .refresh_running_profile(&p, upstream.as_ref(), identity.as_ref())
                                .await;
                        }
                    }
                }
                Json(v).into_response()
            }
            Err(e) => e.into_response(),
        },
    }
}

async fn delete_identity(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match parse_identity_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.service.delete_identity(&id).await {
            Ok(()) => StatusCode::NO_CONTENT.into_response(),
            Err(e) => e.into_response(),
        },
    }
}

async fn list_profiles(State(s): State<AppState>) -> Response {
    match s.service.list_profiles().await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn get_profile(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match parse_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.service.get_profile(&id).await {
            Ok(v) => Json(v).into_response(),
            Err(e) => e.into_response(),
        },
    }
}

async fn create_profile(State(s): State<AppState>, Json(spec): Json<ProfileSpec>) -> Response {
    match s.service.create_profile_spec(spec).await {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err(e) => e.into_response(),
    }
}

/// The top-level keys `PATCH /profiles/{id}` understands.
const PROFILE_PATCH_KEYS: &[&str] = &[
    "name",
    "color",
    "geometry",
    "settings",
    "proxy_id",
    "identity_id",
    "proxy_required",
    "tags",
    "folder",
];

/// Turns a `PATCH /profiles/{id}` body into a full [`ProfileSpec`].
///
/// Every key is optional: an omitted `name` keeps the current one. Unknown
/// keys are refused by name rather than silently dropped, so a typo such as
/// `proxyId` can't look like it worked.
fn profile_patch_spec(
    existing_name: &str,
    body: serde_json::Value,
) -> Result<ProfileSpec, ApiError> {
    let serde_json::Value::Object(mut map) = body else {
        return Err(ApiError::BadRequest(
            "The request body must be a JSON object.".into(),
        ));
    };
    let mut unknown: Vec<&str> = map
        .keys()
        .map(String::as_str)
        .filter(|k| !PROFILE_PATCH_KEYS.contains(k))
        .collect();
    if !unknown.is_empty() {
        unknown.sort_unstable();
        return Err(ApiError::BadRequest(format!(
            "Unknown field(s): {}. Allowed: {}.",
            unknown.join(", "),
            PROFILE_PATCH_KEYS.join(", ")
        )));
    }
    if !map.contains_key("name") {
        map.insert(
            "name".into(),
            serde_json::Value::String(existing_name.to_string()),
        );
    }
    serde_json::from_value(serde_json::Value::Object(map))
        .map_err(|e| ApiError::BadRequest(format!("The request body has a wrong field: {e}")))
}

/// Applies a partial update to an existing profile.
///
/// Every key is optional (`name` included: omit it to keep the current name);
/// unknown keys are refused. `settings` is atomic - send it to replace, send
/// `{}` to reset to the defaults. `color` and `geometry` are merged (omit =
/// leave). Attachment ids use three-state merge: omit = leave, `null` = clear,
/// id = attach. See [`Service::update_profile`].
async fn update_profile(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    let existing = match s.service.get_profile(&id).await {
        Ok(p) => p,
        Err(e) => return e.into_response(),
    };
    let spec = match profile_patch_spec(&existing.name, body) {
        Ok(spec) => spec,
        Err(e) => return e.into_response(),
    };
    if let Err(e) = s
        .launcher
        .ensure_profile_route_mutable(&existing, &spec)
        .await
    {
        return e.into_response();
    }
    match s.service.update_profile(&id, spec).await {
        Ok(v) => {
            if s.launcher.is_running(&id).await == Some(true) {
                let upstream = s.service.profile_proxy(&id).await.ok().flatten();
                let identity = match v.identity_id {
                    Some(iid) => s.service.get_identity(&iid).await.ok(),
                    None => None,
                };
                s.launcher
                    .refresh_running_profile(&v, upstream.as_ref(), identity.as_ref())
                    .await;
            }
            Json(v).into_response()
        }
        Err(e) => e.into_response(),
    }
}

/// Reports configured vs applied proxy routing and `proxy_required` launch
/// posture for a profile.
async fn get_profile_route(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    let profile = match s.service.get_profile(&id).await {
        Ok(p) => p,
        Err(e) => return e.into_response(),
    };
    let running = s.launcher.is_running(&id).await == Some(true);
    let local_applied = if running {
        s.launcher.applied_proxy_id(&id).await
    } else {
        None
    };
    let (applied_proxy_id, state) = if !running {
        let st = if profile.proxy_required && profile.proxy_id.is_none() {
            "blocked_proxy_required"
        } else {
            "stopped"
        };
        (None, st)
    } else {
        match local_applied {
            Some(applied) if applied == profile.proxy_id => (applied, "applied"),
            Some(applied) => (applied, "pending_relaunch"),
            None => (None, "running_external"),
        }
    };
    Json(serde_json::json!({
        "profile_id": profile.id,
        "running": running,
        "configured_proxy_id": profile.proxy_id,
        "applied_proxy_id": applied_proxy_id,
        "proxy_required": profile.proxy_required,
        "state": state,
    }))
    .into_response()
}

/// Deletes a profile, stopping its browser and proxy endpoint first.
///
/// The stop is not a courtesy to the client, it is an invariant the server
/// owns. A deleted profile whose browser is still running is an orphan in the
/// most literal sense: the row that named it is gone, so nothing can ever stop
/// it again, and it keeps writing to a data directory nothing owns - while its
/// local proxy endpoint stays in the launcher's registry, holding a port and an
/// open connection to the upstream.
///
/// The paths that ran before this fix did stop the profile first, but from the
/// client side (`AppModel` stops, then deletes). A crash or a second API client
/// between those two calls left the orphan behind. Doing it here means the
/// ordering holds for every caller, including a bare `curl`.
///
/// A failure to stop is reported rather than ignored, and the row is kept: a
/// 500 says "this profile still has a browser, try again", whereas deleting
/// anyway reports success for a delete that left a process running.
async fn delete_profile(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    // Best effort is not enough here: `stop` is a no-op for a profile that is
    // not running, so an error is a real failure to terminate.
    if let Err(e) = s.launcher.stop(&id).await {
        tracing::warn!(profile = %id, %e, "could not stop a profile before deleting it");
        return launch_error_response(&e);
    }
    match s.service.delete_profile(&id).await {
        Ok(()) => {
            // The profile's own directory went with the row; the branded copy
            // of the browser lives outside it and has to go too, or it is a
            // couple of gigabytes named after a profile nobody can open.
            s.launcher.forget_branding(&id);
            s.launcher.forget_profile_data(&id);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => e.into_response(),
    }
}

/// Starts a profile's browser.
///
/// `themed` defaults to false in the body, so a caller that does not know about
/// theming gets an ordinary launch rather than an error about a missing engine.
async fn launch_profile(
    State(s): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<LaunchRequest>>,
) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    let req = body.map(|Json(b)| b).unwrap_or_default();
    let profile = match s.service.get_profile(&id).await {
        Ok(p) => p,
        Err(e) => return e.into_response(),
    };
    // A profile's proxy is resolved here rather than passed in, so a caller
    // cannot launch a profile onto a different proxy than the one it has
    // configured. A missing proxy is not an error: the profile browses directly.
    let upstream = match s.service.profile_proxy(&id).await {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    // Same for the geo identity: resolved from the profile's attachment, never
    // from the request body, so a launch cannot claim a different locale than
    // the one the profile stores.
    let identity = match profile.identity_id {
        Some(iid) => match s.service.get_identity(&iid).await {
            Ok(i) => Some(i),
            Err(e) => return e.into_response(),
        },
        None => None,
    };
    match s
        .launcher
        .launch(&profile, upstream.as_ref(), identity.as_ref(), req.themed)
        .await
    {
        Ok(l) => {
            // Persist the verified proxy egress IP (or clear it on direct launch)
            // so the UI and Coherence Auditor see the live exit address.
            let _ = s
                .service
                .record_observed_egress_ip(&id, l.egress_ip.clone())
                .await;
            // The browser is up: drain staged cookie imports (an import made
            // while the profile was stopped) before responding, so the jar is
            // ready when the caller gets its launch answer.
            crate::cookies::apply_staged(&s.service, &s.launcher, &id).await;
            s.launcher
                .open_homepage(&id, profile.settings.homepage.as_deref())
                .await;
            (StatusCode::OK, Json(l)).into_response()
        }
        Err(e) => {
            if let (LaunchError::Proxy(msg), Some(up)) = (&e, upstream.as_ref()) {
                if crate::launch::is_proxy_auth_failure(msg) {
                    let mut body = Launcher::error_json(&e);
                    body["code"] = serde_json::json!(crate::service::PROXY_CREDENTIAL_UNLOCK);
                    body["subject_id"] = serde_json::json!(up.id.to_string());
                    body["subject_name"] = serde_json::json!(up.name);
                    return (StatusCode::INTERNAL_SERVER_ERROR, Json(body)).into_response();
                }
            }
            launch_error_response(&e)
        }
    }
}

async fn stop_profile(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match parse_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.launcher.stop(&id).await {
            Ok(()) => StatusCode::NO_CONTENT.into_response(),
            Err(e) => launch_error_response(&e),
        },
    }
}

/// Reports what a running profile's browser gives away about itself.
///
/// POST rather than GET, and the distinction is worth stating: this is not a
/// read of Hollow's own state. It attaches to the browser and evaluates a
/// probe in the page, which is a side effect on the target, and `GET` is
/// defined to be safe and free of side effects. A front end that retried this
/// as a `GET` would be re-probing the page on every prefetch.
async fn fingerprint_profile(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    // Checked first so an unknown profile is a 404 rather than a 409. The two
    // are different mistakes and the difference is the whole of the remedy:
    // one means fix the id, the other means launch the profile.
    if let Err(e) = s.service.get_profile(&id).await {
        return e.into_response();
    }
    match crate::fingerprint::inspect(&s.launcher, &id).await {
        Ok(report) => (StatusCode::OK, Json(report)).into_response(),
        Err(crate::fingerprint::FingerprintError::NotRunning) => (
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "error": "this profile is not running; launch it first"
            })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

/// Runs the 4-Pillar, 7-Gate Multiplicative Coherence & Hygiene Audit.
///
/// Works offline (pre-launch) without requiring the browser to be running, and
/// incorporates live CDP findings when the profile is running.
async fn coherence_profile(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    match crate::fingerprint::audit_coherence(&s.service, &s.launcher, &id).await {
        Ok(report) => (StatusCode::OK, Json(report)).into_response(),
        Err(e) => e.into_response(),
    }
}

/// Automatically repairs auto-fixable browser coherence & hygiene settings
/// (proxy leak lock, automation concealment, geo/locale alignment, OS-GPU
/// parity, hardware/screen normalization, entropy noise seeds, and stale WAF
/// clearance tokens) and returns the updated profile plus refreshed report.
async fn fix_coherence_profile(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    match crate::fingerprint::auto_fix_coherence(&s.service, &s.launcher, &id).await {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(e) => e.into_response(),
    }
}

/// Repairs one auto-fixable finding by its stable id (for example
/// `hide_automation_disabled`), leaving the profile's other settings alone.
/// 400 for an id Quick Fix can't repair, 409 when the finding isn't in the
/// profile's current report.
async fn fix_coherence_finding(
    State(s): State<AppState>,
    Path((id, finding)): Path<(String, String)>,
) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    match crate::fingerprint::fix_coherence_finding(&s.service, &s.launcher, &id, &finding).await {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(e) => e.into_response(),
    }
}

/// Selectively purges stale WAF clearance tokens (`cf_clearance`, `_abck`,
/// `datadome`, `_px3`, `reese84`, `aws-waf-token`) without touching login cookies.
async fn purge_waf_cookies(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    if let Err(e) = s.service.get_profile(&id).await {
        return e.into_response();
    }
    match crate::cookies::purge_waf_tokens(&s.launcher, &id).await {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(e) => cookie_error_response(e),
    }
}

/// Lists cookies in a running profile's browser jar.
async fn list_cookies(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    if let Err(e) = s.service.get_profile(&id).await {
        return e.into_response();
    }
    match crate::cookies::list(&s.launcher, &id).await {
        Ok(cookies) => (StatusCode::OK, Json(cookies)).into_response(),
        Err(e) => cookie_error_response(e),
    }
}

/// Imports a Netscape or JSON cookie file into a profile.
///
/// The body is raw text; format is detected from content. Content-Type is
/// ignored so a client that always sends `application/json` (HollowApp) still
/// works for a `cookies.txt` upload. A stopped profile stages the import for
/// its next launch instead of refusing it; the result's `staged` flag says
/// which happened.
///
/// The body is buffered here, rather than extracted as `String`: axum's default
/// body limit is 2 MB — far under the documented cookie cap — and its own
/// rejection is plain text, which no client here can decode into a message.
/// Reading here makes the cap the documented one and the rejection one of ours.
async fn import_cookies(
    State(s): State<AppState>,
    Path(id): Path<String>,
    req: axum::extract::Request,
) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    if let Err(e) = s.service.get_profile(&id).await {
        return e.into_response();
    }
    // Twice the cap, so a plausible oversize upload is *consumed* before the
    // refusal. Answering 413 with the rest of the body unread makes the close
    // a reset, and a reset can swallow the response the caller needs to see —
    // so the budget buys a deliverable error. Past that budget the read stops
    // mid-body; the caller sent something absurd and a reset is its answer.
    let body = match axum::body::to_bytes(req.into_body(), MAX_COOKIE_FILE_BYTES * 2).await {
        Ok(body) => body,
        Err(e) => {
            return cookie_error_response(crate::cookies::CookieOpError::TooLarge(format!(
                "cookie file is larger than the {MAX_COOKIE_FILE_BYTES} byte limit ({e})"
            )))
        }
    };
    if body.len() > MAX_COOKIE_FILE_BYTES {
        return cookie_error_response(crate::cookies::CookieOpError::TooLarge(format!(
            "cookie file is {} bytes, past the {MAX_COOKIE_FILE_BYTES} byte limit",
            body.len()
        )));
    }
    match crate::cookies::import(&s.service, &s.launcher, &id, &body).await {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(e) => cookie_error_response(e),
    }
}

#[derive(Debug, serde::Deserialize)]
struct DeleteCookieBody {
    name: String,
    domain: String,
}

/// Removes one cookie by name and domain from a running profile.
async fn delete_cookie(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<DeleteCookieBody>,
) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    if let Err(e) = s.service.get_profile(&id).await {
        return e.into_response();
    }
    match crate::cookies::delete(&s.launcher, &id, &body.name, &body.domain).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => cookie_error_response(e),
    }
}

/// Clears every cookie in a running profile's jar.
async fn clear_cookies(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    if let Err(e) = s.service.get_profile(&id).await {
        return e.into_response();
    }
    match crate::cookies::clear(&s.launcher, &id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => cookie_error_response(e),
    }
}

#[derive(Debug, serde::Deserialize)]
struct ExportCookiesQuery {
    /// `netscape` or `json`. Defaults to `json`.
    #[serde(default = "default_export_format")]
    format: String,
}

fn default_export_format() -> String {
    "json".into()
}

/// Exports the jar as Netscape text or a JSON array.
async fn export_cookies(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<ExportCookiesQuery>,
) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    if let Err(e) = s.service.get_profile(&id).await {
        return e.into_response();
    }
    let format = match crate::cookies::parse_export_format(&q.format) {
        Ok(f) => f,
        Err(e) => return cookie_error_response(e),
    };
    match crate::cookies::export(&s.launcher, &id, format).await {
        Ok(body) => {
            let content_type = match format {
                hollow_core::cookie::CookieFormat::Netscape => "text/plain; charset=utf-8",
                hollow_core::cookie::CookieFormat::Json => "application/json",
            };
            (
                StatusCode::OK,
                [(axum::http::header::CONTENT_TYPE, content_type)],
                body,
            )
                .into_response()
        }
        Err(e) => cookie_error_response(e),
    }
}

/// Maps a cookie operation failure onto a status code.
///
/// Same split as fingerprint: 409 for not-running, 400 for bad input, 502 for
/// attach/CDP failures against a supposedly running browser.
fn cookie_error_response(e: crate::cookies::CookieOpError) -> Response {
    use crate::cookies::CookieOpError as E;
    let status = match &e {
        E::NotRunning => StatusCode::CONFLICT,
        E::BadRequest(_) => StatusCode::BAD_REQUEST,
        E::TooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
        // A staged write is hollow's own storage, not the browser upstream,
        // so it is an internal fault rather than a bad gateway.
        E::Staging(_) => StatusCode::INTERNAL_SERVER_ERROR,
        E::Attach(_) | E::Cdp(_) => StatusCode::BAD_GATEWAY,
    };
    (
        status,
        Json(serde_json::json!({ "error": e.to_string(), "code": e.code() })),
    )
        .into_response()
}

/// Maps a launch failure onto a status code.
///
/// The distinction that matters is 409 for "already running" and 501 for "no
/// vendored engine": one is a conflict the caller resolves by stopping the
/// browser, the other is a setup step only the operator can do, and reporting
/// both as 500 would send the caller looking at logs.
fn launch_error_response(e: &LaunchError) -> Response {
    let status = match e {
        LaunchError::AlreadyRunning | LaunchError::ProxyRequired | LaunchError::ForeignLease(_) => {
            StatusCode::CONFLICT
        }
        LaunchError::NoSuchProfile => StatusCode::NOT_FOUND,
        LaunchError::NoVendoredEngine => StatusCode::NOT_IMPLEMENTED,
        // An unreachable or broken upstream proxy is a configuration problem
        // on the far side, not a fault in this server.
        LaunchError::Proxy(_) => StatusCode::BAD_GATEWAY,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, Json(Launcher::error_json(e))).into_response()
}

// ---- profile archives ----

/// Exports a stopped profile to a zip under `archives/` in the data root.
///
/// The response names the relative path so a client (or MCP tool) can inspect
/// or re-import it without the API ever accepting a caller-chosen destination
/// outside the data root.
async fn export_profile_archive(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    match crate::archives::export_profile(&s.service, &s.launcher, &id).await {
        Ok(exp) => (StatusCode::OK, Json(exp)).into_response(),
        Err(e) => archive_error_response(e),
    }
}

/// Reads an archive's manifest without unpacking it.
async fn inspect_archive(
    State(s): State<AppState>,
    Json(body): Json<crate::archives::ArchivePathBody>,
) -> Response {
    match crate::archives::inspect_archive(s.launcher.data_root(), &body.path) {
        Ok(view) => (StatusCode::OK, Json(view)).into_response(),
        Err(e) => archive_error_response(e),
    }
}

/// Imports an archive as a new profile (fresh id).
async fn import_archive(
    State(s): State<AppState>,
    Json(body): Json<crate::archives::ArchivePathBody>,
) -> Response {
    match crate::archives::import_archive(&s.service, &s.launcher, &body.path).await {
        Ok(profile) => (StatusCode::CREATED, Json(profile)).into_response(),
        Err(e) => archive_error_response(e),
    }
}

fn archive_error_response(e: crate::archives::ArchiveOpError) -> Response {
    use crate::archives::ArchiveOpError as E;
    let status = match &e {
        E::BadRequest(_) => StatusCode::BAD_REQUEST,
        E::NotFound(_) => StatusCode::NOT_FOUND,
        E::Conflict(_) => StatusCode::CONFLICT,
        E::Archive(_) | E::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    if status.is_server_error() {
        tracing::error!(error = %e, "archive request failed");
    }
    let message = match &e {
        E::Internal(_) => "internal error".to_string(),
        other => other.to_string(),
    };
    (status, Json(serde_json::json!({ "error": message }))).into_response()
}

// ---- agent tasks ----

/// Starts an agent task on a profile.
///
/// The task runs in the background and this returns at once with its initial
/// state, because a task is minutes long and holding the request open for it
/// would make every proxy and timeout in between the API's problem. A caller
/// follows progress on `GET /tasks/{id}`.
async fn start_task(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(spec): Json<TaskSpec>,
) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    match s.agents.start(id, spec).await {
        Ok(view) => (StatusCode::CREATED, Json(view)).into_response(),
        Err(e) => agent_error_response(&e),
    }
}

async fn list_tasks(State(s): State<AppState>) -> Response {
    Json(s.agents.list().await).into_response()
}

async fn get_task(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match parse_task_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.agents.get(&id).await {
            Ok(view) => Json(view).into_response(),
            Err(e) => agent_error_response(&e),
        },
    }
}

/// Cancels a task. Idempotent: cancelling a finished task returns its final
/// state, because the caller asking is a question, not a race.
async fn cancel_task(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match parse_task_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.agents.cancel(&id).await {
            Ok(view) => Json(view).into_response(),
            Err(e) => agent_error_response(&e),
        },
    }
}

/// Lists all schedules. Supports `?active_only=true` to drop inactive ones.
///
/// A schedule is a cron-ish (or `repeat_window_secs`) thing that the agent tick
/// loop fires: when due, it starts a task on the schedule's profile using the
/// schedule's task string and first position URL. Reading schedules is cheap
/// and does not touch profile state; writing needs manage_profiles.
fn is_valid_schedule_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

async fn list_schedules(
    State(s): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let active_only = q.get("active_only").is_some_and(|v| v == "true");
    match s.schedule_coordinator.list(active_only).await {
        Ok(view) => Json(view).into_response(),
        Err(e) => ApiError::from(e).into_response(),
    }
}

async fn list_schedule_runs(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let runs = s.schedule_coordinator.runs(&id).await;
    Json(runs).into_response()
}

/// Gets one schedule by id.
async fn get_schedule(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match s.schedule_coordinator.get(&id).await {
        Ok(view) => Json(view).into_response(),
        Err(e) => ApiError::from(e).into_response(),
    }
}

/// Upserts a schedule. `PUT` semantics: the same call is used to create and to
/// replace an existing schedule (identified by name + profile). On replace, the
/// new spec wins; runs history is preserved per schedule id.
///
/// Body is a [`ScheduleSpec`] (JSON). Cron-ish uses five fields plus the named
/// shorthands `hourly` / `daily`. Without `cronish`, set `repeat_window_secs` to
/// fire on a fixed cadence inside the launch window.
async fn upsert_schedule(State(s): State<AppState>, Json(spec): Json<ScheduleSpec>) -> Response {
    match s.schedule_coordinator.upsert(spec).await {
        Ok(view) => (StatusCode::OK, Json(view)).into_response(),
        Err(e) => ApiError::from(e).into_response(),
    }
}

/// Sets a schedule active / inactive. Inactive schedules are skipped by the tick
/// loop but keep their runs history and spec.
async fn set_schedule_active(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<HashMap<String, bool>>,
) -> Response {
    let active = body.get("active").copied().unwrap_or(false);
    match s.schedule_coordinator.set_active(&id, active).await {
        Ok(view) => Json(view).into_response(),
        Err(e) => ApiError::from(e).into_response(),
    }
}

/// Deletes a schedule and its runs. Idempotent: a schedule that does not exist
/// is a success (nothing to delete).
async fn delete_schedule(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match s.schedule_coordinator.delete(&id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => ApiError::from(e).into_response(),
    }
}

/// Budget snapshot: how many tasks / sessions / batch partitions are live and how
/// much action budget the open sessions have left. Read-only, cheap, meant for
/// dashboards and the scheduled-run gate that refuses to start a task when the
/// agent is saturated.
async fn budget_snapshot(State(s): State<AppState>) -> Response {
    let snap = crate::schedule::budget_snapshot(&s.agents).await;
    Json(snap).into_response()
}

#[derive(Debug, serde::Deserialize)]
struct OverlayRunHttpBody {
    #[serde(alias = "profile_id")]
    profile: String,
    task: String,
    #[serde(default)]
    url: Option<String>,
}

/// Overlay-run passthrough: same body the in-page bar sends through the
/// `__hollowRun` binding. Starts a task on the profile named in the body and
/// returns the task id or a refusal message. This is the HTTP mirror of the bar
/// path, so scripts and remote runners can drive a profile the same way the UI
/// does.
async fn overlay_run(State(s): State<AppState>, Json(body): Json<OverlayRunHttpBody>) -> Response {
    let profile = match parse_id(&body.profile) {
        Ok(pid) => pid,
        Err(_) => {
            return Json(OverlayRunResult {
                ok: false,
                message: "Bad profile id.".into(),
                task_id: None,
            })
            .into_response();
        }
    };
    let result = crate::schedule::run_overlay(
        &s.agents,
        profile,
        OverlayRunBody {
            task: body.task,
            url: body.url,
        },
    )
    .await;
    Json(result).into_response()
}

async fn get_agent_config(State(s): State<AppState>) -> Response {
    Json(s.agents.config()).into_response()
}

async fn get_agent_config_health(State(s): State<AppState>) -> Response {
    Json(s.agents.probe_config_health().await).into_response()
}

/// Replaces parts of the agent's model configuration.
///
/// A merge, not a replacement, and the one field that cannot be read back -
/// the API key - is the one that is kept when omitted, so changing the model
/// does not silently drop the key the caller can never see again.
async fn put_agent_config(
    State(s): State<AppState>,
    Json(input): Json<AgentConfigInput>,
) -> Response {
    match s.agents.set_config(input).await {
        Ok(view) => Json(view).into_response(),
        Err(e) => agent_error_response(&e),
    }
}

/// Maps an agent failure onto a status code, for the same reason as
/// [`launch_error_response`]: 409 means "a task is already running on that
/// profile", which the caller resolves itself, and everything else sends it
/// somewhere different.
fn agent_error_response(e: &AgentError) -> Response {
    let status = match e {
        AgentError::BadRequest(_) => StatusCode::BAD_REQUEST,
        AgentError::NoSuchProfile | AgentError::NoSuchTask => StatusCode::NOT_FOUND,
        AgentError::TaskAlreadyRunning { .. }
        | AgentError::NotAwaitingHuman(_)
        | AgentError::NotPaused(_) => StatusCode::CONFLICT,
        AgentError::Busy(_) => StatusCode::TOO_MANY_REQUESTS,
        AgentError::ModelNotConfigured => StatusCode::CONFLICT,
        AgentError::ConfigStore(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (
        status,
        Json(serde_json::json!({ "error": e.to_string(), "code": e.code() })),
    )
        .into_response()
}

fn session_error_response(e: &SessionError) -> Response {
    let status = match e {
        SessionError::BadRequest(_) => StatusCode::BAD_REQUEST,
        SessionError::NoSuchProfile | SessionError::NoSuchSession => StatusCode::NOT_FOUND,
        SessionError::SessionAlreadyOpen(_)
        | SessionError::StaleSnapshot { .. }
        | SessionError::BudgetExhausted(_) => StatusCode::CONFLICT,
        SessionError::PolicyViolation(_) => StatusCode::FORBIDDEN,
        SessionError::Browser(_) => StatusCode::BAD_GATEWAY,
    };
    (
        status,
        Json(serde_json::json!({ "error": e.to_string(), "code": code_for_status(status) })),
    )
        .into_response()
}

// ---- scoped tokens (Pillar 7) ----

async fn list_scoped_tokens(State(s): State<AppState>) -> Response {
    match s.service.list_scoped_tokens().await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn mint_scoped_token(
    State(s): State<AppState>,
    Json(input): Json<ScopedTokenInput>,
) -> Response {
    match s.service.mint_scoped_token(input).await {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn revoke_scoped_token(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match s.service.revoke_scoped_token(&id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

// ---- secret vault (Pillar 4 / Decision A2) ----

async fn list_vault_secrets(State(s): State<AppState>) -> Response {
    match s.service.list_vault_secrets().await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn get_vault_secret(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match s.service.get_vault_secret(&id).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn create_vault_secret(
    State(s): State<AppState>,
    Json(input): Json<VaultSecretInput>,
) -> Response {
    match s.service.create_vault_secret(input).await {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn update_vault_secret(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<VaultSecretInput>,
) -> Response {
    match s.service.update_vault_secret(&id, input).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn delete_vault_secret(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match s.service.delete_vault_secret(&id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

// ---- imperative sessions (Tier 1) ----

async fn open_session(
    State(s): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<SessionOpenSpec>>,
) -> Response {
    let pid = match parse_id(&id) {
        Ok(pid) => pid,
        Err(e) => return e.into_response(),
    };
    let spec = body.map(|Json(v)| v).unwrap_or_default();
    match s.agents.sessions().open(pid, spec).await {
        Ok(view) => (StatusCode::CREATED, Json(view)).into_response(),
        Err(e) => session_error_response(&e),
    }
}

async fn list_sessions(State(s): State<AppState>) -> Response {
    Json(s.agents.sessions().list().await).into_response()
}

async fn get_session(State(s): State<AppState>, Path(sid): Path<String>) -> Response {
    match s.agents.sessions().get(&sid).await {
        Ok(view) => Json(view).into_response(),
        Err(e) => session_error_response(&e),
    }
}

#[derive(Debug, Default, serde::Deserialize)]
struct CloseSessionQuery {
    #[serde(default)]
    stop_browser: Option<bool>,
}

async fn close_session(
    State(s): State<AppState>,
    Path(sid): Path<String>,
    Query(q): Query<CloseSessionQuery>,
) -> Response {
    match s.agents.sessions().close(&sid, q.stop_browser).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => session_error_response(&e),
    }
}

async fn session_observe(
    State(s): State<AppState>,
    Path(sid): Path<String>,
    body: Option<Json<SessionObserveRequest>>,
) -> Response {
    let req = body.map(|Json(v)| v).unwrap_or_default();
    match s.agents.sessions().observe(&sid, req).await {
        Ok(obs) => Json(obs).into_response(),
        Err(e) => session_error_response(&e),
    }
}

async fn session_act(
    State(s): State<AppState>,
    Path(sid): Path<String>,
    Json(action): Json<SessionAction>,
) -> Response {
    match s.agents.sessions().act(&sid, action).await {
        Ok(res) => Json(res).into_response(),
        Err(e) => session_error_response(&e),
    }
}

async fn session_tabs(State(s): State<AppState>, Path(sid): Path<String>) -> Response {
    match s.agents.sessions().tabs(&sid).await {
        Ok(tabs) => Json(tabs).into_response(),
        Err(e) => session_error_response(&e),
    }
}

async fn session_watch_network(
    State(s): State<AppState>,
    Path(sid): Path<String>,
    Json(cfg): Json<SessionNetworkConfigRequest>,
) -> Response {
    match s.agents.sessions().configure_network(&sid, cfg).await {
        Ok(view) => Json(view).into_response(),
        Err(e) => session_error_response(&e),
    }
}

#[derive(Debug, Default, serde::Deserialize)]
struct ReadNetworkQuery {
    #[serde(default)]
    clear: bool,
}

async fn session_read_network(
    State(s): State<AppState>,
    Path(sid): Path<String>,
    Query(q): Query<ReadNetworkQuery>,
) -> Response {
    match s.agents.sessions().read_network(&sid, q.clear).await {
        Ok(entries) => Json(entries).into_response(),
        Err(e) => session_error_response(&e),
    }
}

async fn session_record_start(State(s): State<AppState>, Path(sid): Path<String>) -> Response {
    match s.agents.sessions().start_recording(&sid).await {
        Ok(view) => Json(view).into_response(),
        Err(e) => session_error_response(&e),
    }
}

async fn session_record_stop(
    State(s): State<AppState>,
    Path(sid): Path<String>,
    Json(req): Json<StopRecordingRequest>,
) -> Response {
    match s.agents.sessions().stop_recording(&sid, req).await {
        Ok(pb) => (StatusCode::CREATED, Json(pb)).into_response(),
        Err(e) => session_error_response(&e),
    }
}

// ---- hybrid playbooks & quarantined selector heals (Tier 2 / Decision A4) ----

async fn list_playbooks(State(s): State<AppState>) -> Response {
    match s.service.list_playbooks().await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn get_playbook(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match s.service.get_playbook(&id).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn create_playbook(State(s): State<AppState>, Json(input): Json<PlaybookInput>) -> Response {
    match s.service.create_playbook(input).await {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn update_playbook(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<PlaybookInput>,
) -> Response {
    match s.service.update_playbook(&id, input).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn delete_playbook(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match s.service.delete_playbook(&id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

async fn promote_playbook_heals(
    State(s): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<PromoteHealsRequest>>,
) -> Response {
    let req = body.map(|Json(v)| v).unwrap_or_default();
    match s.service.promote_playbook_heals(&id, &req.heal_ids).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn discard_playbook_heals(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match s.service.discard_playbook_heals(&id).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn run_playbook_http(
    State(s): State<AppState>,
    Path((id, pid)): Path<(String, String)>,
    body: Option<Json<RunPlaybookRequest>>,
) -> Response {
    let profile_id = match parse_id(&id) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let req = body.map(|Json(v)| v).unwrap_or_default();
    match crate::playbooks::execute_playbook(
        &s.service,
        &s.launcher,
        &s.agents,
        profile_id,
        &pid,
        req,
    )
    .await
    {
        Ok(res) => Json(res).into_response(),
        Err(e) => e.into_response(),
    }
}

// ---- task resume, SSE events & fleet batches (Tier 3) ----

async fn resume_task(
    State(s): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<ResumeTaskRequest>>,
) -> Response {
    let tid = match parse_task_id(&id) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let req = body.map(|Json(v)| v).unwrap_or_default();
    match s.agents.resume(&tid, req).await {
        Ok(view) => Json(view).into_response(),
        Err(e) => agent_error_response(&e),
    }
}

async fn pause_task(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match parse_task_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.agents.pause(&id).await {
            Ok(view) => Json(view).into_response(),
            Err(e) => agent_error_response(&e),
        },
    }
}

async fn takeover_task(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match parse_task_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.agents.takeover(&id).await {
            Ok(view) => Json(view).into_response(),
            Err(e) => agent_error_response(&e),
        },
    }
}

async fn handback_task(
    State(s): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<ResumeTaskRequest>>,
) -> Response {
    let tid = match parse_task_id(&id) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let req = body.map(|Json(v)| v).unwrap_or_default();
    match s.agents.handback(&tid, req).await {
        Ok(view) => Json(view).into_response(),
        Err(e) => agent_error_response(&e),
    }
}

#[derive(Debug, Deserialize)]
struct MessageBody {
    text: String,
}

async fn message_task(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<MessageBody>,
) -> Response {
    match parse_task_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.agents.message_task(&id, &body.text).await {
            Ok(view) => Json(view).into_response(),
            Err(e) => agent_error_response(&e),
        },
    }
}

#[derive(Debug, Deserialize)]
struct ExtendBody {
    extra_secs: Option<u64>,
}

async fn extend_task(
    State(s): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<ExtendBody>>,
) -> Response {
    let tid = match parse_task_id(&id) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let extra = body.and_then(|Json(b)| b.extra_secs).unwrap_or(900);
    match s.agents.extend_lease(&tid, extra).await {
        Ok(view) => Json(view).into_response(),
        Err(e) => agent_error_response(&e),
    }
}

async fn approve_task(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match parse_task_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.agents.approve(&id).await {
            Ok(view) => Json(view).into_response(),
            Err(e) => agent_error_response(&e),
        },
    }
}

async fn skip_task(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match parse_task_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.agents.skip_approval(&id).await {
            Ok(view) => Json(view).into_response(),
            Err(e) => agent_error_response(&e),
        },
    }
}

#[derive(Debug, Deserialize)]
struct ContinueBody {
    extra_steps: Option<u32>,
}

async fn continue_task_run(
    State(s): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<ContinueBody>>,
) -> Response {
    let tid = match parse_task_id(&id) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let extra = body.and_then(|Json(b)| b.extra_steps);
    match s.agents.continue_task(&tid, extra).await {
        Ok(view) => (StatusCode::CREATED, Json(view)).into_response(),
        Err(e) => agent_error_response(&e),
    }
}

async fn task_prompt(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match parse_task_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.agents.step_prompt(&id, 0).await {
            Ok(prompt) => Json(serde_json::json!({ "prompt": prompt })).into_response(),
            Err(e) => agent_error_response(&e),
        },
    }
}

async fn task_artifact(
    State(s): State<AppState>,
    Path((id, name)): Path<(String, String)>,
) -> Response {
    if name.is_empty()
        || name.contains('/')
        || name.contains(char::from(b'\\'))
        || name.contains("..")
        || name.starts_with('.')
    {
        return ApiError::BadRequest("invalid artifact name".into()).into_response();
    }
    let dir = s
        .agents
        .data_root()
        .join("task-artifacts")
        .join(&id);
    let path = dir.join(&name);
    match std::fs::read(&path) {
        Ok(mut bytes) => {
            let mime = if name.ends_with(".jpg") || name.ends_with(".jpeg") {
                "image/jpeg"
            } else if name.ends_with(".png") {
                "image/png"
            } else if name.ends_with(".txt") {
                "text/plain; charset=utf-8"
            } else {
                "application/octet-stream"
            };
            // Text artifacts (prompts, notes) are scrubbed on the way out so
            // a file written before redaction landed cannot leak a secret
            // into the Run view.
            if name.ends_with(".txt") {
                if let Ok(text) = std::str::from_utf8(&bytes) {
                    let scrubbed = s.agents.scrub_text(text).await;
                    bytes = scrubbed.into_bytes();
                }
            }
            (
                StatusCode::OK,
                [(axum::http::header::CONTENT_TYPE, mime)],
                bytes,
            )
                .into_response()
        }
        Err(_) => ApiError::NotFound(format!("artifact {name}")).into_response(),
    }
}

async fn open_profile_window(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    let profile = match s.service.get_profile(&id).await {
        Ok(p) => p,
        Err(e) => return e.into_response(),
    };
    let upstream = match s.service.profile_proxy(&id).await {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    let identity = match profile.identity_id {
        Some(iid) => match s.service.get_identity(&iid).await {
            Ok(i) => Some(i),
            Err(e) => return e.into_response(),
        },
        None => None,
    };
    match s
        .launcher
        .open_window(&profile, upstream.as_ref(), identity.as_ref())
        .await
    {
        Ok(view) => Json(view).into_response(),
        Err(e) => launch_error_response(&e),
    }
}

async fn seed_recipes_if_empty(service: &Service) {
    if let Ok(existing) = service.list_recipes().await {
        if !existing.is_empty() {
            return;
        }
    }
    let now = hollow_store::now_rfc3339();
    for (name, prompt, _) in crate::workflow::builtin_recipes() {
        let vars = crate::workflow::recipe_variables(prompt);
        let row = hollow_store::StoredRecipe {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.to_string(),
            prompt: prompt.to_string(),
            variables_json: serde_json::to_string(&vars).unwrap_or_else(|_| "[]".into()),
            guardrails_json: None,
            created_at: now.clone(),
            updated_at: now.clone(),
        };
        let _ = service.upsert_recipe(&row).await;
    }
}

async fn list_recipes(State(s): State<AppState>) -> Response {
    seed_recipes_if_empty(&s.service).await;
    match s.service.list_recipes().await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

#[derive(Debug, Deserialize)]
struct RecipeInput {
    id: Option<String>,
    name: String,
    prompt: String,
    #[serde(default)]
    variables: Vec<String>,
    guardrails: Option<crate::workflow::TaskGuardrails>,
}

async fn upsert_recipe(State(s): State<AppState>, Json(input): Json<RecipeInput>) -> Response {
    let name = input.name.trim();
    let prompt = input.prompt.trim();
    if name.is_empty() || prompt.is_empty() {
        return ApiError::BadRequest("recipe name and prompt are required".into()).into_response();
    }
    let now = hollow_store::now_rfc3339();
    let id = input
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let vars = if input.variables.is_empty() {
        crate::workflow::recipe_variables(prompt)
    } else {
        input.variables
    };
    let existing = s.service.get_recipe(&id).await.ok().flatten();
    let row = hollow_store::StoredRecipe {
        id: id.clone(),
        name: name.to_string(),
        prompt: prompt.to_string(),
        variables_json: serde_json::to_string(&vars).unwrap_or_else(|_| "[]".into()),
        guardrails_json: input
            .guardrails
            .as_ref()
            .and_then(|g| serde_json::to_string(g).ok()),
        created_at: existing
            .as_ref()
            .map(|e| e.created_at.clone())
            .unwrap_or_else(|| now.clone()),
        updated_at: now,
    };
    match s.service.upsert_recipe(&row).await {
        Ok(()) => Json(row).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn get_recipe(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match s.service.get_recipe(&id).await {
        Ok(Some(row)) => Json(row).into_response(),
        Ok(None) => ApiError::NotFound(format!("recipe {id}")).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn delete_recipe(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match s.service.delete_recipe(&id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => ApiError::NotFound(format!("recipe {id}")).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn list_activity(
    State(s): State<AppState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Response {
    let limit = q
        .get("limit")
        .and_then(|s| s.parse().ok())
        .unwrap_or(100);
    let source = q.get("source").map(String::as_str);
    let profile_id = q.get("profile_id").map(String::as_str);
    match s.service.list_activity(limit, source, profile_id).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn list_provider_models(
    State(s): State<AppState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Response {
    let cfg = s.agents.config();
    let base = q
        .get("base_url")
        .cloned()
        .unwrap_or_else(|| cfg.base_url.clone());
    let base = base.trim().trim_end_matches('/');
    if base.is_empty() {
        return ApiError::BadRequest("no model endpoint configured".into()).into_response();
    }
    let url = format!("{base}/models");
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
    {
        Ok(c) => c,
        Err(e) => return ApiError::Internal(e.to_string()).into_response(),
    };
    let mut req = client.get(&url);
    if let Some(key) = q.get("api_key").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        req = req.bearer_auth(key);
    }
    match req.send().await {
        Ok(resp) => {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            let parsed: serde_json::Value =
                serde_json::from_str(&body).unwrap_or_else(|_| serde_json::json!({ "raw": body }));
            (StatusCode::from_u16(status.as_u16()).unwrap_or(StatusCode::BAD_GATEWAY), Json(parsed))
                .into_response()
        }
        Err(e) => Json(serde_json::json!({
            "error": format!("could not list models: {e}"),
            "models": [],
        }))
        .into_response(),
    }
}

async fn detect_providers() -> Response {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(1))
        .build();
    let Ok(client) = client else {
        return Json(serde_json::json!({ "ollama": false, "lm_studio": false })).into_response();
    };
    let ollama = client
        .get("http://127.0.0.1:11434/api/tags")
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false);
    let lm_studio = client
        .get("http://127.0.0.1:1234/v1/models")
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false);
    Json(serde_json::json!({
        "ollama": ollama,
        "lm_studio": lm_studio,
        "ollama_url": "http://127.0.0.1:11434/v1",
        "lm_studio_url": "http://127.0.0.1:1234/v1",
    }))
    .into_response()
}

async fn stream_task_events(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let tid = match parse_task_id(&id) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let last_event_id: u64 = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);

    let (view, rx) = match s.agents.subscribe(&tid).await {
        Ok(pair) => pair,
        Err(e) => return agent_error_response(&e),
    };

    let mut initial_events: Vec<SseEvent> = Vec::new();
    for step in &view.steps {
        let step_seq = u64::from(step.index) + 1;
        if step_seq > last_event_id {
            if let Ok(payload) = serde_json::to_string(step) {
                initial_events.push(
                    SseEvent::default()
                        .id(step_seq.to_string())
                        .event("step_replay")
                        .data(payload),
                );
            }
        }
    }
    if let Ok(snap_json) = serde_json::to_string(&view) {
        initial_events.push(SseEvent::default().event("task_snapshot").data(snap_json));
    }

    let stream = futures_util::stream::unfold(
        (std::collections::VecDeque::from(initial_events), rx),
        |(mut pending, mut rx_opt)| async move {
            if let Some(ev) = pending.pop_front() {
                return Some((Ok::<SseEvent, Infallible>(ev), (pending, rx_opt)));
            }
            let rx = rx_opt.as_mut()?;
            loop {
                match rx.recv().await {
                    Ok(ev) => {
                        let is_terminal = !ev.state.is_live();
                        let data = serde_json::to_string(&ev).unwrap_or_default();
                        let sse = SseEvent::default()
                            .id(ev.seq.to_string())
                            .event(ev.kind.clone())
                            .data(data);
                        if is_terminal {
                            return Some((Ok(sse), (pending, None)));
                        }
                        return Some((Ok(sse), (pending, rx_opt)));
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
                }
            }
        },
    );

    Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response()
}

async fn list_batches(State(s): State<AppState>) -> Response {
    match s.agents.batches().list().await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn start_batch(State(s): State<AppState>, Json(spec): Json<BatchSpec>) -> Response {
    match s.agents.batches().start(s.agents.clone(), spec).await {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn get_batch(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match s.agents.batches().get(&id).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn cancel_batch(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match s.agents.batches().cancel(&id).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn stream_batch_events(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let view = match s.agents.batches().get(&id).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let rx = match s.agents.batches().subscribe(&id).await {
        Ok(r) => r,
        Err(e) => return e.into_response(),
    };
    let init_data = serde_json::to_string(&view).unwrap_or_default();
    let mut initial = std::collections::VecDeque::new();
    initial.push_back(SseEvent::default().event("batch_snapshot").data(init_data));

    let stream =
        futures_util::stream::unfold((initial, rx), |(mut pending, mut rx_opt)| async move {
            if let Some(ev) = pending.pop_front() {
                return Some((Ok::<SseEvent, Infallible>(ev), (pending, rx_opt)));
            }
            let rx = rx_opt.as_mut()?;
            loop {
                match rx.recv().await {
                    Ok(ev) => {
                        let done = ev.kind == "batch_finished";
                        let data = serde_json::to_string(&ev).unwrap_or_default();
                        let sse = SseEvent::default().event(ev.kind).data(data);
                        if done {
                            return Some((Ok(sse), (pending, None)));
                        }
                        return Some((Ok(sse), (pending, rx_opt)));
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
                }
            }
        });

    Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response()
}

fn parse_task_id(s: &str) -> Result<TaskId, ApiError> {
    uuid::Uuid::parse_str(s)
        .map(TaskId::from)
        .map_err(|_| ApiError::BadRequest(format!("{s:?} is not a task id")))
}

/// The body of `POST /profiles/{id}/launch`.
///
/// One field, and it is optional, because a launch with no body is a valid
/// launch.
#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
pub struct LaunchRequest {
    /// Load the generated theme extension. Requires a vendored engine.
    #[serde(default)]
    pub themed: bool,
}

fn parse_proxy_id(s: &str) -> Result<ProxyId, ApiError> {
    uuid::Uuid::parse_str(s)
        .map(ProxyId::from_uuid)
        .map_err(|_| ApiError::BadRequest(format!("{s:?} is not a proxy id")))
}

fn parse_identity_id(s: &str) -> Result<IdentityId, ApiError> {
    uuid::Uuid::parse_str(s)
        .map(IdentityId::from_uuid)
        .map_err(|_| ApiError::BadRequest(format!("{s:?} is not an identity id")))
}

fn parse_id(s: &str) -> Result<ProfileId, ApiError> {
    uuid::Uuid::parse_str(s)
        .map(ProfileId::from_uuid)
        .map_err(|_| ApiError::BadRequest(format!("{s:?} is not a profile id")))
}

/// A running server.
pub struct ServerHandle {
    local_addr: SocketAddr,
    shutdown: tokio::sync::oneshot::Sender<()>,
    ticker_shutdown: tokio::sync::watch::Sender<bool>,
    /// Held so a test can read and write through the same service the routes
    /// use, rather than reaching into the store behind the server's back.
    service: Arc<Service>,
    port_file: Option<std::path::PathBuf>,
}

impl ServerHandle {
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// The service this server routes to. Exposed for tests, which need to set
    /// up a profile through the same path a client would.
    pub fn service(&self) -> &Arc<Service> {
        &self.service
    }

    pub async fn shutdown(self) {
        if let Some(path) = &self.port_file {
            let _ = std::fs::remove_file(path);
        }
        let _ = self.ticker_shutdown.send(true);
        let _ = self.shutdown.send(());
    }
}

/// Binds and serves on loopback.
///
/// The address is not a parameter. A local API that drives logged-in browsers
/// has no business listening on a routable interface, and making that a
/// per-call choice means it eventually gets chosen wrong.
///
/// `data_root` is where the token lives. The handle deliberately does **not**
/// hand the token back: a caller that owns the data root can read the file, and
/// a server that can be asked for its own credential is one more way for it to
/// end up in a log line.
pub async fn serve(
    service: Arc<Service>,
    data_root: &std::path::Path,
    port: u16,
    launcher: Arc<Launcher>,
    agents: Arc<AgentRunner>,
) -> Result<ServerHandle, ServeError> {
    // Resolve the token before binding. A failure here should not leave a
    // half-started server for the caller to clean up.
    let token = crate::auth::load_or_create_token(data_root)?;

    let ip = IpAddr::from([127, 0, 0, 1]);
    let listener = tokio::net::TcpListener::bind(SocketAddr::new(ip, port)).await?;
    let local_addr = listener.local_addr()?;

    let auth = Arc::new(Auth::new(token, local_addr.port()));
    let schedules = Arc::new(crate::schedule::ScheduleCoordinator::new(
        service.clone(),
        agents.clone(),
    ));
    let (ticker_tx, ticker_rx) = tokio::sync::watch::channel(false);
    schedules.spawn_ticker_with_shutdown(15, ticker_rx);
    // Wire the launcher's overlay-run sender to a receiver and start draining it.
    // `wire_overlay` creates the channel, gives the sender to the launcher (so a
    // future bar can reach us), and hands back the receiver for `serve_overlay`
    // to drain into the agent runner.
    let mut overlay_rx = None;
    crate::schedule::wire_overlay(&launcher, &agents, &mut overlay_rx).await;
    if let Some(rx) = overlay_rx.take() {
        crate::schedule::serve_overlay(&agents, rx);
    }
    let app = router_with_schedules(service.clone(), auth, launcher, agents, schedules);

    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = rx.await;
            })
            .await;
    });

    let port_file = {
        if let Err(e) = crate::api_port::write_port(data_root, local_addr.port()) {
            tracing::warn!(error = %e, "could not write api.port");
            None
        } else {
            Some(crate::api_port::port_path(data_root))
        }
    };

    Ok(ServerHandle {
        local_addr,
        service: service.clone(),
        shutdown: tx,
        ticker_shutdown: ticker_tx,
        port_file,
    })
}

#[derive(Debug, thiserror::Error)]
pub enum ServeError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::Service;
    use hollow_store::{MasterKey, SecretBox};

    pub(super) struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!(
                "hollow-api-{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4()
            ));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }

        /// The root, for tests that plant files the routes will meet.
        pub(super) fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Boots a real server on an ephemeral loopback port.
    pub(super) async fn boot() -> (ServerHandle, String, TempDir) {
        let (handle, token, dir, _launcher) = boot_full().await;
        (handle, token, dir)
    }

    /// The same, plus the launcher.
    ///
    /// Returned rather than exposed through the API because the launcher knows
    /// things the API deliberately does not report - whether a browser is
    /// actually tracked, whether a proxy endpoint is still listening - and those
    /// are exactly the facts a test about orphans has to check.
    pub(super) async fn boot_full() -> (ServerHandle, String, TempDir, Arc<Launcher>) {
        let dir = TempDir::new();
        let secrets = Arc::new(SecretBox::new(&MasterKey::from_bytes([3u8; 32])));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        let appearance = Arc::new(crate::appearance::Appearance::load(&dir.0));
        let service = Arc::new(Service::new(conn, secrets, appearance));
        let launcher = Arc::new(Launcher::new(&dir.0));
        let agents = Arc::new(crate::agent::AgentRunner::new(
            launcher.clone(),
            service.clone(),
            &dir.0,
        ));
        let handle = serve(service, &dir.0, 0, launcher.clone(), agents)
            .await
            .unwrap();
        let token = std::fs::read_to_string(crate::auth::token_path(&dir.0)).unwrap();
        (handle, token.trim().to_string(), dir, launcher)
    }

    #[tokio::test]
    async fn rejects_a_request_with_no_token() {
        let (handle, _, _dir) = boot().await;
        assert_eq!(get(handle.local_addr(), &[], "/proxies").await.0, 401);
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn rejects_a_rebound_host_even_with_the_token() {
        let (handle, token, _dir) = boot().await;
        let res = get(
            handle.local_addr(),
            &[
                ("host", "evil.com"),
                ("authorization", &format!("Bearer {token}")),
            ],
            "/proxies",
        )
        .await;
        assert_eq!(res.0, 403, "a rebound host must not be admitted");
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn accepts_a_correct_request() {
        let (handle, token, _dir) = boot().await;
        let res = get(
            handle.local_addr(),
            &[("authorization", &format!("Bearer {token}"))],
            "/healthz",
        )
        .await;
        assert_eq!(res.0, 200);
        assert_eq!(res.1, "ok");
        handle.shutdown().await;
    }

    /// The server must be reachable only on loopback.
    #[tokio::test]
    async fn binds_loopback_only() {
        let (handle, _, _dir) = boot().await;
        assert_eq!(handle.local_addr().ip().to_string(), "127.0.0.1");
        handle.shutdown().await;
    }

    /// A missing token and a wrong token get the same 401 answer, so a prober
    /// can't tell "no token" from "nearly the right token". The body says a
    /// token is needed (the one thing that fixes it) and nothing more.
    #[tokio::test]
    async fn a_rejection_says_nothing_about_why() {
        let (handle, _, _dir) = boot().await;

        let no_token = get(handle.local_addr(), &[], "/proxies").await;
        assert_eq!(no_token.0, 401);
        let v: serde_json::Value = serde_json::from_str(&no_token.1).unwrap();
        assert_eq!(v["code"], "unauthorized");

        let bad_token = get(
            handle.local_addr(),
            &[("authorization", "Bearer nope")],
            "/proxies",
        )
        .await;
        assert_eq!(bad_token.0, 401);
        assert_eq!(
            bad_token.1, no_token.1,
            "missing and wrong tokens must look the same"
        );
        handle.shutdown().await;
    }

    // ---- end to end over the wire ----

    /// The redaction guarantee has to hold on the wire, not just in the view
    /// type. This is the test that would fail if a handler ever serialised the
    /// stored config directly.
    #[tokio::test]
    async fn a_proxy_created_over_http_never_returns_its_password() {
        let (handle, token, _dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");

        let created = send(
            addr,
            "POST",
            "/proxies",
            &auth,
            Some(&serde_json::json!({
                "name": "residential",
                "kind": "socks5",
                "host": "proxy.example",
                "port": 1080,
                "username": "alice",
                "password": "hunter2"
            })),
        )
        .await;
        assert_eq!(created.0, 201, "create failed: {}", created.1);
        assert!(
            !created.1.contains("hunter2"),
            "create echoed: {}",
            created.1
        );
        assert!(!created.1.contains("alice"), "create echoed: {}", created.1);
        assert!(created.1.contains("has_credentials"), "{}", created.1);

        let id: serde_json::Value = serde_json::from_str(&created.1).unwrap();
        let id = id["id"].as_str().unwrap().to_string();

        for path in [format!("/proxies/{id}"), "/proxies".into()] {
            let body = get(addr, &[("authorization", &auth)], &path).await;
            assert!(!body.1.contains("hunter2"), "{path} leaked: {}", body.1);
            assert!(!body.1.contains("alice"), "{path} leaked: {}", body.1);
        }
        handle.shutdown().await;
    }

    /// Nothing anywhere under `/proxies` may hand back a credential. This walks
    /// the methods rather than trusting that the list above was exhaustive.
    #[tokio::test]
    async fn no_proxy_route_returns_a_credential() {
        let (handle, token, _dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");

        let created = send(
            addr,
            "POST",
            "/proxies",
            &auth,
            Some(&serde_json::json!({
                "name": "p", "kind": "socks5", "host": "h", "port": 1,
                "username": "alice", "password": "swordfish"
            })),
        )
        .await;
        let id: serde_json::Value = serde_json::from_str(&created.1).unwrap();
        let id = id["id"].as_str().unwrap().to_string();

        // A GET on a path that looks like it might expose credentials must not
        // be a way to get one.
        for path in [
            format!("/proxies/{id}/credentials"),
            format!("/proxies/{id}/password"),
            format!("/proxies/{id}?include=credentials"),
        ] {
            let res = get(addr, &[("authorization", &auth)], &path).await;
            assert!(!res.1.contains("swordfish"), "{path} returned the password");
        }
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn profiles_round_trip_over_http() {
        let (handle, token, _dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");

        let created = send(
            addr,
            "POST",
            "/profiles",
            &auth,
            Some(&serde_json::json!({"name": "alpha"})),
        )
        .await;
        assert_eq!(created.0, 201, "{}", created.1);
        let id: serde_json::Value = serde_json::from_str(&created.1).unwrap();
        let id = id["id"].as_str().unwrap().to_string();

        let fetched = get(
            addr,
            &[("authorization", &auth)],
            &format!("/profiles/{id}"),
        )
        .await;
        assert_eq!(fetched.0, 200);
        assert!(fetched.1.contains("alpha"));

        let deleted = send(addr, "DELETE", &format!("/profiles/{id}"), &auth, None).await;
        assert_eq!(deleted.0, 204);

        let gone = get(
            addr,
            &[("authorization", &auth)],
            &format!("/profiles/{id}"),
        )
        .await;
        assert_eq!(gone.0, 404);
        handle.shutdown().await;
    }

    /// A malformed id is a client mistake, not a 500.
    #[tokio::test]
    async fn a_malformed_id_is_a_400() {
        let (handle, token, _dir) = boot().await;
        let res = get(
            handle.local_addr(),
            &[("authorization", &format!("Bearer {token}"))],
            "/profiles/not-a-uuid",
        )
        .await;
        assert_eq!(res.0, 400, "{}", res.1);
        handle.shutdown().await;
    }

    /// The panel sends only a name, and the body is now a typed struct rather
    /// than untyped JSON. This is the regression test for that change.
    #[tokio::test]
    async fn a_name_only_post_still_creates_a_profile() {
        let (handle, token, _dir) = boot().await;
        let auth = format!("Bearer {token}");
        let (status, body) = send(
            handle.local_addr(),
            "POST",
            "/profiles",
            &auth,
            Some(&serde_json::json!({ "name": "panel style" })),
        )
        .await;
        assert_eq!(status, 201, "{body}");
        assert!(body.contains("panel style"));
        assert!(
            body.contains("headless"),
            "the stored profile has no settings"
        );
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn settings_survive_a_post_and_are_readable_back() {
        let (handle, token, _dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");

        let (status, body) = send(
            addr,
            "POST",
            "/profiles",
            &auth,
            Some(&serde_json::json!({
                "name": "configured",
                "settings": {
                    "headless": true,
                    "user_agent": "Hollow/1.0",
                    "extra_args": ["--mute-audio"]
                }
            })),
        )
        .await;
        assert_eq!(status, 201, "{body}");
        let id = serde_json::from_str::<serde_json::Value>(&body).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let (status, body) = get(
            addr,
            &[("authorization", &auth)],
            &format!("/profiles/{id}"),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let read: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(read["settings"]["headless"], true);
        assert_eq!(read["settings"]["user_agent"], "Hollow/1.0");
        assert_eq!(read["settings"]["extra_args"][0], "--mute-audio");
        handle.shutdown().await;
    }

    /// An omitted `settings` key inside the struct must not fail the request:
    /// every field of `BrowserSettings` has a default, so a client that only
    /// wants to set `headless` does not have to spell out the rest.
    #[tokio::test]
    async fn a_partial_settings_object_fills_in_the_defaults() {
        let (handle, token, _dir) = boot().await;
        let auth = format!("Bearer {token}");
        let (status, body) = send(
            handle.local_addr(),
            "POST",
            "/profiles",
            &auth,
            Some(&serde_json::json!({
                "name": "minimal",
                "settings": { "headless": true }
            })),
        )
        .await;
        assert_eq!(status, 201, "{body}");
        let read: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(read["settings"]["headless"], true);
        assert_eq!(read["settings"]["hide_automation"], false);
        assert!(read["settings"]["extra_args"]
            .as_array()
            .unwrap()
            .is_empty());
        handle.shutdown().await;
    }

    /// Validation has to be a 400 with a usable message. An error that only
    /// appears at launch, minutes later, is the failure mode this prevents.
    #[tokio::test]
    async fn a_reserved_argument_is_a_400_naming_the_flag() {
        let (handle, token, _dir) = boot().await;
        let (status, body) = send(
            handle.local_addr(),
            "POST",
            "/profiles",
            &format!("Bearer {token}"),
            Some(&serde_json::json!({
                "name": "escapee",
                "settings": { "extra_args": ["--user-data-dir=/tmp/shared"] }
            })),
        )
        .await;
        assert_eq!(status, 400, "{body}");
        assert!(body.contains("user-data-dir"), "{body}");
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn patch_updates_the_profile() {
        let (handle, token, _dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");
        let (_, body) = send(
            addr,
            "POST",
            "/profiles",
            &auth,
            Some(&serde_json::json!({ "name": "before" })),
        )
        .await;
        let id = serde_json::from_str::<serde_json::Value>(&body).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let (status, body) = send(
            addr,
            "PATCH",
            &format!("/profiles/{id}"),
            &auth,
            Some(&serde_json::json!({
                "name": "after",
                "settings": { "hide_automation": true }
            })),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let read: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(read["name"], "after");
        assert_eq!(read["settings"]["hide_automation"], true);
        assert_eq!(read["id"], id.as_str(), "a patch changed the id");
        handle.shutdown().await;
    }

    /// `PATCH` is a partial update: every key is optional, an omitted `name`
    /// keeps the current one, and an unknown key is refused by name.
    #[tokio::test]
    async fn a_patch_without_a_name_keeps_the_name_and_unknown_keys_are_refused() {
        let (handle, token, _dir) = boot().await;
        let auth = format!("Bearer {token}");
        let (_, body) = send(
            handle.local_addr(),
            "POST",
            "/profiles",
            &auth,
            Some(&serde_json::json!({ "name": "before" })),
        )
        .await;
        let id = serde_json::from_str::<serde_json::Value>(&body).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let (status, body) = send(
            handle.local_addr(),
            "PATCH",
            &format!("/profiles/{id}"),
            &auth,
            Some(&serde_json::json!({ "settings": { "headless": true } })),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["name"], "before", "{body}");
        assert_eq!(v["settings"]["headless"], true, "{body}");

        let (status, body) = send(
            handle.local_addr(),
            "PATCH",
            &format!("/profiles/{id}"),
            &auth,
            Some(&serde_json::json!({ "proxyId": null })),
        )
        .await;
        assert_eq!(status, 400, "{body}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["code"], "bad_request");
        assert!(v["error"].as_str().unwrap().contains("proxyId"), "{body}");
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn profiles_carry_tags_and_a_folder_through_create_patch_and_list() {
        let (handle, token, _dir) = boot().await;
        let auth = format!("Bearer {token}");
        let addr = handle.local_addr();
        let (status, body) = send(
            addr,
            "POST",
            "/profiles",
            &auth,
            Some(&serde_json::json!({ "name": "tagged", "tags": [" Work ", "work", "Client A"], "folder": " Clients " })),
        )
        .await;
        assert_eq!(status, 201, "{body}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["tags"], serde_json::json!(["Work", "Client A"]));
        assert_eq!(v["folder"], "Clients");
        let id = v["id"].as_str().unwrap().to_string();

        // Tags only: the folder is left alone.
        let (_, body) = send(addr, "PATCH", &format!("/profiles/{id}"), &auth,
            Some(&serde_json::json!({ "tags": ["Shop"] }))).await;
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["tags"], serde_json::json!(["Shop"]));
        assert_eq!(v["folder"], "Clients");

        // null clears the folder; the tags are left alone.
        let (_, body) = send(addr, "PATCH", &format!("/profiles/{id}"), &auth,
            Some(&serde_json::json!({ "folder": null }))).await;
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(v["folder"].is_null(), "{body}");
        assert_eq!(v["tags"], serde_json::json!(["Shop"]));

        let (status, body) = send(addr, "PATCH", &format!("/profiles/{id}"), &auth,
            Some(&serde_json::json!({ "tags": ["a,b"] }))).await;
        assert_eq!(status, 400, "{body}");
        let (status, _) = send(addr, "PATCH", &format!("/profiles/{id}"), &auth,
            Some(&serde_json::json!({ "folder": "a/b" }))).await;
        assert_eq!(status, 400);

        let (_, body) = send(addr, "GET", "/profiles", &auth, None).await;
        let list: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(list[0]["tags"], serde_json::json!(["Shop"]));
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn patching_something_absent_is_a_404() {
        let (handle, token, _dir) = boot().await;
        let (status, _body) = send(
            handle.local_addr(),
            "PATCH",
            &format!("/profiles/{}", uuid::Uuid::new_v4()),
            &format!("Bearer {token}"),
            Some(&serde_json::json!({ "name": "ghost" })),
        )
        .await;
        assert_eq!(status, 404);
        handle.shutdown().await;
    }

    /// The new verb must be behind the same authentication as everything else.
    #[tokio::test]
    async fn patch_requires_authentication() {
        let (handle, token, _dir) = boot().await;
        let auth = format!("Bearer {token}");
        let (_, body) = send(
            handle.local_addr(),
            "POST",
            "/profiles",
            &auth,
            Some(&serde_json::json!({ "name": "before" })),
        )
        .await;
        let id = serde_json::from_str::<serde_json::Value>(&body).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let (status, _) = send(
            handle.local_addr(),
            "PATCH",
            &format!("/profiles/{id}"),
            "",
            Some(&serde_json::json!({ "name": "attacker" })),
        )
        .await;
        assert!(status == 401 || status == 403, "got {status}");

        // And nothing changed.
        let (status, body) = get(
            handle.local_addr(),
            &[("authorization", &auth)],
            &format!("/profiles/{id}"),
        )
        .await;
        assert_eq!(status, 200);
        assert!(body.contains("before"), "an unauthenticated patch landed");
        handle.shutdown().await;
    }

    /// An unauthenticated caller must not be able to read anything, including
    /// the existence of the API.
    ///
    /// `/` is deliberately absent: it is the one route that runs on the `Host`
    /// check alone. It is named here so that adding a second exempt route fails
    /// this test rather than passing it unnoticed.
    #[tokio::test]
    async fn the_mcp_tool_catalogue_is_served_and_needs_a_token() {
        let (handle, token, _dir) = boot().await;
        let addr = handle.local_addr();
        assert_eq!(get(addr, &[], "/mcp/tools").await.0, 401);
        let auth = format!("Bearer {token}");
        let (status, body) = get(addr, &[("authorization", &auth)], "/mcp/tools").await;
        assert_eq!(status, 200);
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        let tools = v["tools"].as_array().unwrap();
        assert_eq!(v["count"].as_u64().unwrap() as usize, tools.len());
        assert_eq!(tools.len(), crate::mcp::tool_catalog().len());
        assert_eq!(tools.len(), 68, "the app, site and docs all say 68 tools");
        assert!(tools.iter().any(|t| t["name"] == "list_profiles"));
        assert!(tools.iter().all(|t| !t["description"].as_str().unwrap().is_empty()));
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn mcp_clients_are_listed_with_their_last_seen_time_and_need_a_token() {
        let (handle, token, dir) = boot().await;
        let addr = handle.local_addr();
        assert_eq!(get(addr, &[], "/mcp/clients").await.0, 401);
        let auth = format!("Bearer {token}");
        let (status, body) = get(addr, &[("authorization", &auth)], "/mcp/clients").await;
        assert_eq!(status, 200);
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["clients"].as_array().unwrap().len(), 0);

        let now = crate::mcp_clients::now_secs();
        crate::mcp_clients::touch(&dir.0, "claude-ai", Some("0.14.0"), now).unwrap();
        let (_, body) = get(addr, &[("authorization", &auth)], "/mcp/clients").await;
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        let c = &v["clients"][0];
        assert_eq!(c["name"], "claude-ai");
        assert_eq!(c["version"], "0.14.0");
        assert_eq!(c["connected"], true);
        assert_eq!(c["last_seen"].as_u64().unwrap(), now);
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn only_the_panel_is_reachable_without_a_token() {
        let (handle, _, _dir) = boot().await;
        for path in ["/healthz", "/proxies", "/profiles", "/appearance"] {
            let res = get(handle.local_addr(), &[], path).await;
            assert_eq!(res.0, 401, "{path} was reachable unauthenticated");
        }
        handle.shutdown().await;
    }

    // ---- the control panel ----

    /// Unauthenticated `GET /` renders the static shell and NEVER embeds `api.token`.
    #[tokio::test]
    async fn the_panel_is_served_without_a_token() {
        let (handle, token, _dir) = boot().await;
        let res = get(handle.local_addr(), &[], "/").await;
        assert_eq!(res.0, 200);
        assert!(
            !res.1.contains(&token),
            "unauthenticated panel leaked api.token"
        );
        assert!(res.1.contains("<!doctype html>"));
        assert!(res.1.contains("id=\"auth-gate\""));
        handle.shutdown().await;
    }

    /// The exemption is for the token, never for the `Host` check. This is the
    /// test that would fail if someone "simplified" the panel onto a route with
    /// no middleware at all: a rebound page would get the panel shell.
    #[tokio::test]
    async fn the_panel_refuses_a_rebound_host() {
        let (handle, token, _dir) = boot().await;
        for host in [
            "evil.com",
            "127.0.0.1.evil.com",
            "0.0.0.0",
            // The right loopback name on the wrong port: the allowed list is
            // built from the port the server actually bound.
            "127.0.0.1:1",
        ] {
            let res = get(handle.local_addr(), &[("host", host)], "/").await;
            assert_eq!(res.0, 403, "{host} was served the panel");
            assert!(!res.1.contains(&token), "{host} received the token");
        }
        handle.shutdown().await;
    }

    /// `api.token` appears in ZERO HTTP responses — neither `GET /` nor any
    /// authenticated route echoes it.
    #[tokio::test]
    async fn the_token_appears_in_zero_http_responses() {
        let (handle, token, _dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");

        let panel = get(addr, &[], "/").await;
        assert!(
            !panel.1.contains(&token),
            "GET / must never carry api.token"
        );

        for path in ["/healthz", "/proxies", "/profiles", "/appearance"] {
            let res = get(addr, &[("authorization", &auth)], path).await;
            assert!(
                !res.1.contains(&token),
                "{path} echoed the token: {}",
                &res.1[..res.1.len().min(200)]
            );
        }
        handle.shutdown().await;
    }

    /// Single-use bootstrap nonces unlock an ephemeral panel session without
    /// exposing `api.token`, and reject unauthenticated minting, replay, or
    /// cross-origin exchange.
    #[tokio::test]
    async fn panel_bootstrap_mints_ephemeral_session_and_rejects_replay_or_cross_origin() {
        let (handle, token, _dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");

        // Unauthenticated bootstrap mint is rejected.
        let (unauth_status, _) = send(addr, "POST", "/panel/bootstrap", "", None).await;
        assert_eq!(unauth_status, 401);

        // Authenticated mint returns a single-use nonce != api.token.
        let (mint_status, mint_body) = send(addr, "POST", "/panel/bootstrap", &auth, None).await;
        assert_eq!(mint_status, 200, "{mint_body}");
        let nonce = serde_json::from_str::<serde_json::Value>(&mint_body).unwrap()["nonce"]
            .as_str()
            .unwrap()
            .to_string();
        assert_ne!(nonce, token);

        // Cross-origin exchange is rejected WITHOUT burning the nonce, or at
        // minimum denied with 403 before exchange runs.
        let evil_exchange = send_inner(
            addr,
            "POST",
            "/panel/exchange",
            &[
                ("x-hollow-bootstrap".to_string(), "1".to_string()),
                ("origin".to_string(), "https://evil.example".to_string()),
            ],
            Some(&serde_json::json!({ "nonce": nonce })),
        )
        .await;
        assert_eq!(evil_exchange.0, 403);

        // Exchange without X-Hollow-Bootstrap header is rejected.
        let missing_hdr = send_inner(
            addr,
            "POST",
            "/panel/exchange",
            &[("origin".to_string(), format!("http://{addr}"))],
            Some(&serde_json::json!({ "nonce": nonce })),
        )
        .await;
        assert_eq!(missing_hdr.0, 403);

        // Valid same-origin loopback exchange succeeds once and returns a
        // session token distinct from `api.token`.
        let ok_exchange = send_inner(
            addr,
            "POST",
            "/panel/exchange",
            &[
                ("x-hollow-bootstrap".to_string(), "1".to_string()),
                ("origin".to_string(), format!("http://{addr}")),
            ],
            Some(&serde_json::json!({ "nonce": nonce })),
        )
        .await;
        assert_eq!(ok_exchange.0, 200, "{}", ok_exchange.2);
        let session_token = serde_json::from_str::<serde_json::Value>(&ok_exchange.2).unwrap()
            ["session_token"]
            .as_str()
            .unwrap()
            .to_string();
        assert_ne!(session_token, token);

        // The ephemeral session token is accepted on API routes.
        let check = get(
            addr,
            &[("authorization", &format!("Bearer {session_token}"))],
            "/healthz",
        )
        .await;
        assert_eq!(check.0, 200);

        // Replaying the same nonce is rejected with 403.
        let replay = send_inner(
            addr,
            "POST",
            "/panel/exchange",
            &[
                ("x-hollow-bootstrap".to_string(), "1".to_string()),
                ("origin".to_string(), format!("http://{addr}")),
            ],
            Some(&serde_json::json!({ "nonce": nonce })),
        )
        .await;
        assert_eq!(replay.0, 403);

        handle.shutdown().await;
    }

    /// A 404 for a panel-adjacent path must not fall through to serving the
    /// document. There is no fallback route, and a `404` body that contained the
    /// token would defeat the sweep above.
    #[tokio::test]
    async fn a_path_near_the_panel_does_not_serve_the_document() {
        let (handle, token, _dir) = boot().await;
        for path in ["/index.html", "/panel", "/../", "/anything-else"] {
            let res = get(handle.local_addr(), &[], path).await;
            assert!(!res.1.contains(&token), "{path} served the panel");
        }
        handle.shutdown().await;
    }

    /// A hostile `Host` is the one thing a caller can partly control, so the
    /// panel is checked for reflecting any part of it.
    #[tokio::test]
    async fn the_panel_never_reflects_a_host_header() {
        let (handle, _, _dir) = boot().await;
        let hostile = "\"><script>alert(1)</script>";
        let res = get(handle.local_addr(), &[("host", hostile)], "/").await;
        assert_eq!(res.0, 403);
        assert!(!res.1.contains("alert(1)"));
        handle.shutdown().await;
    }

    /// The panel renders the *saved* skin, so a skin change shows up on the next
    /// load without any client-side theming logic.
    #[tokio::test]
    async fn the_panel_reflects_the_saved_skin() {
        let (handle, token, _dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");

        let put = send(
            addr,
            "PUT",
            "/appearance",
            &auth,
            Some(&serde_json::json!({"accent": "moss", "theme": "dark"})),
        )
        .await;
        assert_eq!(put.0, 200, "{}", put.1);

        let panel = get(addr, &[], "/").await;
        assert!(panel.1.contains("--accent:#5b8c4a"), "{}", put.1);
        assert!(panel.1.contains("--bg:#171c28"));
        handle.shutdown().await;
    }

    /// Setting the skin needs the token. It is the one mutation a caller can
    /// make without one - the panel - but the panel cannot change the skin, it
    /// can only ask.
    #[tokio::test]
    async fn setting_the_skin_needs_the_token() {
        let (handle, _, _dir) = boot().await;
        let res = send(
            handle.local_addr(),
            "PUT",
            "/appearance",
            "",
            Some(&serde_json::json!({"accent": "rose"})),
        )
        .await;
        assert_eq!(res.0, 401);
        handle.shutdown().await;
    }

    /// A skin field nothing renders is refused rather than stored and dropped.
    #[tokio::test]
    async fn an_unknown_skin_field_is_a_400() {
        let (handle, token, _dir) = boot().await;
        let res = send(
            handle.local_addr(),
            "PUT",
            "/appearance",
            &format!("Bearer {token}"),
            Some(&serde_json::json!({"accent": "moss", "colour": "#fff"})),
        )
        .await;
        assert_eq!(res.0, 400, "{}", res.1);
        handle.shutdown().await;
    }

    /// A body missing a required field is 400 like every other bad body
    /// (axum's own answer is 422), with `code: invalid_body`.
    #[tokio::test]
    async fn a_body_missing_a_required_field_is_a_400_with_a_code() {
        let (handle, token, _dir) = boot().await;
        let res = send(
            handle.local_addr(),
            "POST",
            "/profiles",
            &format!("Bearer {token}"),
            Some(&serde_json::json!({"color": "#7496FF"})),
        )
        .await;
        assert_eq!(res.0, 400, "{}", res.1);
        let v: serde_json::Value = serde_json::from_str(&res.1).unwrap();
        assert_eq!(v["code"], "invalid_body", "{}", res.1);
        assert!(v["error"].as_str().unwrap().contains("name"), "{}", res.1);
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn the_favicon_request_is_answered_without_a_token() {
        let (handle, _, _dir) = boot().await;
        let (status, _, _) = raw_get(handle.local_addr(), "/favicon.ico").await;
        assert_eq!(status, 204);
        handle.shutdown().await;
    }

    /// The panel is the one response that is not JSON, so it is also the one
    /// most likely to be cached or framed by accident.
    #[tokio::test]
    async fn the_panel_response_is_not_cacheable_or_framable() {
        let (handle, _, _dir) = boot().await;
        let (status, headers, body) = raw_get(handle.local_addr(), "/").await;
        assert_eq!(status, 200);
        assert_eq!(header(&headers, "content-type"), "text/html; charset=utf-8");
        assert_eq!(header(&headers, "cache-control"), "no-store");
        assert_eq!(header(&headers, "x-content-type-options"), "nosniff");
        assert_eq!(header(&headers, "x-frame-options"), "DENY");
        // No CORS header, which is the other half of why the token in the body
        // is not readable by another origin.
        assert!(
            !headers.iter().any(|(k, _)| k.starts_with("access-control")),
            "the panel must not opt in to cross-origin reads"
        );
        assert!(body.contains("<!doctype html>"));
        handle.shutdown().await;
    }

    /// The panel must not be reachable by a method that is not `GET`. A `POST`
    /// to `/` that fell through to a handler would be a write with no token.
    #[tokio::test]
    async fn the_panel_only_answers_get() {
        let (handle, _, _dir) = boot().await;
        for method in ["POST", "PUT", "DELETE", "PATCH"] {
            let (status, _, _) = raw_send(
                handle.local_addr(),
                method,
                "/",
                Some(&serde_json::json!({})),
            )
            .await;
            assert!(
                status == 404 || status == 405,
                "{method} / returned {status}"
            );
        }
        handle.shutdown().await;
    }

    /// The panel is the one response with the token in it, and a profile name is
    /// caller-supplied text that lands in the same database. If any stored value
    /// were interpolated into the document, this would be the test that says so.
    #[tokio::test]
    async fn a_stored_value_never_reaches_the_panel_document() {
        let (handle, token, _dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");

        let before = get(addr, &[], "/").await.1;

        let hostile = "<script>alert(1)</script>\"'`--></style></svg><img src=x onerror=alert(2)>";
        let created = send(
            addr,
            "POST",
            "/profiles",
            &auth,
            Some(&serde_json::json!({ "name": hostile })),
        )
        .await;
        assert_eq!(created.0, 201, "{}", created.1);

        let after = get(addr, &[], "/").await.1;
        // Byte-equality is the whole invariant: the document is a constant
        // function of the skin, so a store write cannot move it by a byte.
        assert_eq!(
            before, after,
            "the panel document changed after a profile was created"
        );
        assert!(
            !after.contains(hostile),
            "the stored name reached the document"
        );
        handle.shutdown().await;
    }

    // ---- a hand-rolled client, so the test can send exactly what an attacker
    // would ----

    /// Like [`get`] but keeps the response headers, which the panel tests need
    /// and the others do not.
    async fn raw_get(addr: SocketAddr, path: &str) -> (u16, Vec<(String, String)>, String) {
        send_inner(addr, "GET", path, &[], None).await
    }

    /// The unauthenticated counterpart of [`send`], for exercising the panel.
    async fn raw_send(
        addr: SocketAddr,
        method: &str,
        path: &str,
        body: Option<&serde_json::Value>,
    ) -> (u16, Vec<(String, String)>, String) {
        send_inner(addr, method, path, &[], body).await
    }

    fn header(headers: &[(String, String)], name: &str) -> String {
        headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    }

    /// Returns `(status, body)`.
    pub(super) async fn get(
        addr: SocketAddr,
        headers: &[(&str, &str)],
        path: &str,
    ) -> (u16, String) {
        get_with(addr, headers, path).await
    }

    /// `headers` is appended after the defaults, so a test can override `Host`.
    pub(super) async fn send(
        addr: SocketAddr,
        method: &str,
        path: &str,
        authorization: &str,
        body: Option<&serde_json::Value>,
    ) -> (u16, String) {
        let headers: Vec<(String, String)> = if authorization.is_empty() {
            Vec::new()
        } else {
            vec![("authorization".into(), authorization.into())]
        };
        let (status, _, body) = send_inner(addr, method, path, &headers, body).await;
        (status, body)
    }

    pub(super) async fn get_with(
        addr: SocketAddr,
        headers: &[(&str, &str)],
        path: &str,
    ) -> (u16, String) {
        let hs: Vec<(String, String)> = headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let (status, _, body) = send_inner(addr, "GET", path, &hs, None).await;
        (status, body)
    }

    /// Returns `(status, headers, body)`. Header names are lowercased.
    pub(super) async fn send_inner(
        addr: SocketAddr,
        method: &str,
        path: &str,
        headers: &[(String, String)],
        body: Option<&serde_json::Value>,
    ) -> (u16, Vec<(String, String)>, String) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let mut req = format!("{method} {path} HTTP/1.1\r\n");
        // A supplied `host` replaces the default rather than appending to it:
        // emitting two Host headers would be parsed by whichever side happens
        // to look first, which is not a thing a test should be relying on.
        let host = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("host"))
            .map(|(_, v)| v.as_str());
        req.push_str(&format!("Host: {}\r\n", host.unwrap_or(&addr.to_string())));
        for (k, v) in headers {
            if k.eq_ignore_ascii_case("host") {
                continue;
            }
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        let payload = body.map(|b| b.to_string()).unwrap_or_default();
        req.push_str("Connection: close\r\n");
        if body.is_some() {
            req.push_str("Content-Type: application/json\r\n");
            req.push_str(&format!("Content-Length: {}\r\n", payload.len()));
        }
        req.push_str("\r\n");
        req.push_str(&payload);
        stream.write_all(req.as_bytes()).await.unwrap();

        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await.unwrap();
        let text = String::from_utf8_lossy(&buf).to_string();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((text.as_str(), ""));
        let mut lines = head.lines();
        let status = lines
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let headers = lines
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
            .collect();
        (status, headers, body.to_string())
    }
}

#[cfg(test)]
mod launch_route_tests {
    use super::tests::*;

    /// The launch routes start a real process, so they must be behind the same
    /// admission as everything else. This is the test that would catch a new
    /// route being added outside the token layer.
    #[tokio::test]
    async fn the_launch_routes_require_a_token() {
        let (handle, _token, _dir) = boot().await;
        let id = hollow_core::ProfileId::from_uuid(uuid::Uuid::nil());
        for path in [
            format!("/profiles/{id}/launch"),
            format!("/profiles/{id}/stop"),
        ] {
            let (status, _) = send(handle.local_addr(), "POST", &path, "", None).await;
            assert_eq!(status, 401, "{path} was reachable without a token");
        }
        handle.shutdown().await;
    }

    /// A launch that cannot proceed must not look like a success. The 501 is
    /// what tells a client the difference between "you asked for the wrong thing"
    /// and "the server broke".
    #[tokio::test]
    async fn a_themed_launch_without_an_engine_is_not_implemented() {
        let (handle, token, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("themed".into()).await.unwrap();

        let (status, body) = send(
            handle.local_addr(),
            "POST",
            &format!("/profiles/{}/launch", profile.id),
            &format!("Bearer {token}"),
            Some(&serde_json::json!({ "themed": true })),
        )
        .await;
        assert_eq!(status, 501, "body was {body}");
        let err: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(err["code"], "no_vendored_engine");
        // The message has to be usable, not a bare code.
        assert!(err["error"].as_str().unwrap().contains("137"));
        assert_eq!(err["error"], err["message"]);
        handle.shutdown().await;
    }

    /// An unknown profile is a 404, not a 500.
    #[tokio::test]
    async fn launching_an_unknown_profile_is_not_found() {
        let (handle, token, _dir) = boot().await;
        let id = hollow_core::ProfileId::from_uuid(uuid::Uuid::nil());
        let (status, _) = send(
            handle.local_addr(),
            "POST",
            &format!("/profiles/{id}/launch"),
            &format!("Bearer {token}"),
            Some(&serde_json::json!({})),
        )
        .await;
        assert_eq!(status, 404);
        handle.shutdown().await;
    }

    /// A malformed id must be a 400 rather than reaching the store.
    #[tokio::test]
    async fn a_malformed_id_is_a_bad_request() {
        let (handle, token, _dir) = boot().await;
        let (status, _) = send(
            handle.local_addr(),
            "POST",
            "/profiles/not-a-uuid/launch",
            &format!("Bearer {token}"),
            Some(&serde_json::json!({})),
        )
        .await;
        assert_eq!(status, 400);
        handle.shutdown().await;
    }

    /// A launch with no body at all is a valid launch, because `themed`
    /// defaults to false. A bodyless POST that 400s would make the endpoint
    /// harder to call than it needs to be.
    #[tokio::test]
    async fn a_launch_with_no_body_is_accepted() {
        let (handle, token, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("bare".into()).await.unwrap();
        let (status, body) = send(
            handle.local_addr(),
            "POST",
            &format!("/profiles/{}/launch", profile.id),
            &format!("Bearer {token}"),
            None,
        )
        .await;
        // Whether it starts depends on this machine having a browser; what is
        // asserted is that the bodyless request was understood rather than
        // rejected as malformed.
        assert!(
            status == 200 || status == 500,
            "bodyless launch gave {status}: {body}"
        );
        assert!(!body.contains("bad request"), "{body}");
        handle.shutdown().await;
    }

    /// The fingerprint route is auth-gated like everything else. An endpoint
    /// that reports a browser's environment is exactly the thing that must not
    /// be readable by anything that merely has loopback access.
    #[tokio::test]
    async fn a_fingerprint_request_without_a_token_is_rejected() {
        let (handle, _, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("guarded".into()).await.unwrap();
        let (status, _) = send(
            handle.local_addr(),
            "POST",
            &format!("/profiles/{}/fingerprint", profile.id),
            "",
            None,
        )
        .await;
        assert_eq!(status, 401);
        handle.shutdown().await;
    }

    /// A profile that is not running cannot be inspected, and that is a
    /// conflict rather than a fault: the remedy is to launch it.
    #[tokio::test]
    async fn a_fingerprint_request_for_a_stopped_profile_is_a_conflict() {
        let (handle, token, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("idle".into()).await.unwrap();
        let (status, body) = send(
            handle.local_addr(),
            "POST",
            &format!("/profiles/{}/fingerprint", profile.id),
            &format!("Bearer {token}"),
            None,
        )
        .await;
        // 409 rather than 200-with-no-findings, because "could not check" and
        // "checked, nothing wrong" are the two answers a user must not confuse.
        assert_eq!(status, 409, "{body}");
        assert!(body.contains("not running"), "{body}");
        handle.shutdown().await;
    }

    /// An unknown profile is a 404, not a 409. The two are different mistakes
    /// and the difference is the whole of the remedy.
    #[tokio::test]
    async fn a_fingerprint_request_for_an_unknown_profile_is_not_found() {
        let (handle, token, _dir) = boot().await;
        let missing = uuid::Uuid::new_v4();
        let (status, _) = send(
            handle.local_addr(),
            "POST",
            &format!("/profiles/{missing}/fingerprint"),
            &format!("Bearer {token}"),
            None,
        )
        .await;
        assert_eq!(status, 404);
        handle.shutdown().await;
    }

    /// A malformed id is rejected before anything is attached to.
    #[tokio::test]
    async fn a_fingerprint_request_with_a_malformed_id_is_a_bad_request() {
        let (handle, token, _dir) = boot().await;
        let (status, _) = send(
            handle.local_addr(),
            "POST",
            "/profiles/not-a-uuid/fingerprint",
            &format!("Bearer {token}"),
            None,
        )
        .await;
        assert_eq!(status, 400);
        handle.shutdown().await;
    }

    /// Stopping a profile that was never started is a no-op, not a failure.
    #[tokio::test]
    async fn stopping_an_unstarted_profile_is_no_content() {
        let (handle, token, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("idle".into()).await.unwrap();
        let (status, _) = send(
            handle.local_addr(),
            "POST",
            &format!("/profiles/{}/stop", profile.id),
            &format!("Bearer {token}"),
            None,
        )
        .await;
        assert_eq!(status, 204);
        handle.shutdown().await;
    }

    /// The response must report whether the theme was applied. A caller that
    /// cannot tell would see an unthemed browser and assume the skin is broken.
    #[tokio::test]
    async fn a_launch_response_says_whether_it_was_themed() {
        let (handle, token, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("flag".into()).await.unwrap();
        let (status, body) = send(
            handle.local_addr(),
            "POST",
            &format!("/profiles/{}/launch", profile.id),
            &format!("Bearer {token}"),
            Some(&serde_json::json!({ "themed": false })),
        )
        .await;
        if status == 200 {
            let v: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert_eq!(v["themed"], false, "{body}");
            assert!(v["debug_port"].as_u64().unwrap() > 0);
            assert!(!v["engine"].as_str().unwrap().is_empty());
        }
        handle.shutdown().await;
    }
}

/// Cookie jar routes: attach to a running profile's CDP, same NotRunning → 409
/// contract as fingerprint.
#[cfg(test)]
mod cookie_route_tests {
    use super::tests::*;

    /// Sends a raw (non-JSON) body, for Netscape cookie imports.
    async fn send_text(
        addr: std::net::SocketAddr,
        method: &str,
        path: &str,
        authorization: &str,
        body: &str,
        content_type: &str,
    ) -> (u16, String) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: {authorization}\r\nConnection: close\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await.unwrap();
        let text = String::from_utf8_lossy(&buf).to_string();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((text.as_str(), ""));
        let status = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        (status, body.to_string())
    }

    /// Like [`send_text`], but reads the response *while* the body is written
    /// and tolerates a write that fails because the server answered and closed
    /// first. A 413 answers in the middle of an upload, so a response read only
    /// after the write finished races the teardown that follows it.
    ///
    /// The write half is deliberately left open: shutting it down mid-upload
    /// makes hyper treat the request as truncated, which is a different failure
    /// from the one under test.
    async fn post_tolerantly(
        addr: std::net::SocketAddr,
        path: &str,
        authorization: &str,
        body: String,
    ) -> (u16, String) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let (mut rx, mut tx) = stream.into_split();
        let head = format!(
            "POST {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: {authorization}\r\nConnection: close\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let reader = tokio::spawn(async move {
            let mut buf = Vec::new();
            let _ = rx.read_to_end(&mut buf).await;
            buf
        });
        let _ = tx.write_all(head.as_bytes()).await;
        let _ = tx.write_all(body.as_bytes()).await;
        let buf = reader.await.unwrap();
        let text = String::from_utf8_lossy(&buf).to_string();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((text.as_str(), ""));
        let status = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        (status, body.to_string())
    }

    /// Cookie routes are auth-gated like everything else.
    #[tokio::test]
    async fn a_cookie_request_without_a_token_is_rejected() {
        let (handle, _, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("cookie-guarded".into()).await.unwrap();
        for (method, path) in [
            ("GET", format!("/profiles/{}/cookies", profile.id)),
            ("DELETE", format!("/profiles/{}/cookies", profile.id)),
            ("POST", format!("/profiles/{}/cookies/import", profile.id)),
            ("POST", format!("/profiles/{}/cookies/delete", profile.id)),
            (
                "GET",
                format!("/profiles/{}/cookies/export?format=json", profile.id),
            ),
        ] {
            let (status, _) = send(handle.local_addr(), method, &path, "", None).await;
            assert_eq!(status, 401, "{method} {path} was reachable without a token");
        }
        handle.shutdown().await;
    }

    /// Cookie errors carry the same `{"error", "code"}` shape as the rest.
    #[tokio::test]
    async fn cookie_errors_carry_a_machine_code() {
        let (handle, token, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("cookie-stopped".into()).await.unwrap();
        let auth = format!("Bearer {token}");
        let (status, body) = send(
            handle.local_addr(),
            "GET",
            &format!("/profiles/{}/cookies", profile.id),
            &auth,
            None,
        )
        .await;
        assert_eq!(status, 409, "{body}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["code"], "profile_not_running", "{body}");
        assert!(v["error"].is_string(), "{body}");

        handle.shutdown().await;
    }

    /// An unknown profile is a 404, not a 409.
    #[tokio::test]
    async fn a_cookie_request_for_an_unknown_profile_is_not_found() {
        let (handle, token, _dir) = boot().await;
        let missing = uuid::Uuid::new_v4();
        let (status, _) = send(
            handle.local_addr(),
            "GET",
            &format!("/profiles/{missing}/cookies"),
            &format!("Bearer {token}"),
            None,
        )
        .await;
        assert_eq!(status, 404);
        handle.shutdown().await;
    }

    /// A cookie import against a stopped profile is staged, not refused: the
    /// answer says `staged` and names nothing as set. This is also the smoke
    /// that proves the route exists.
    #[tokio::test]
    async fn importing_cookies_into_a_stopped_profile_stages_them() {
        let (handle, token, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("cookie-idle".into()).await.unwrap();
        let netscape = "example.com\tFALSE\t/\tFALSE\t0\tsid\tsecret\n";
        let (status, body) = send_text(
            handle.local_addr(),
            "POST",
            &format!("/profiles/{}/cookies/import", profile.id),
            &format!("Bearer {token}"),
            netscape,
            "text/plain",
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["staged"], true, "{body}");
        assert_eq!(
            v["cookies"].as_array().map(|a| a.len()),
            Some(0),
            "nothing is set in a browser that is not up: {body}"
        );
        // The staged import has to actually be in the store: the response
        // would be cheap to fake, the store is not.
        let staged = svc.staged_cookie_import_count(&profile.id).await.unwrap();
        assert_eq!(staged, 1, "import was not staged: {body}");
        handle.shutdown().await;
    }

    /// A body the parser cannot read at all is a bad request, running or not —
    /// staging would only park garbage for the next launch.
    #[tokio::test]
    async fn importing_an_unreadable_body_into_a_stopped_profile_is_a_bad_request() {
        let (handle, token, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("cookie-garbage".into()).await.unwrap();
        let (status, body) = send_text(
            handle.local_addr(),
            "POST",
            &format!("/profiles/{}/cookies/import", profile.id),
            &format!("Bearer {token}"),
            "this is not a cookie file at all\n",
            "text/plain",
        )
        .await;
        assert_eq!(status, 400, "{body}");
        assert!(body.contains("no cookies recognised"), "{body}");
        let staged = svc.staged_cookie_import_count(&profile.id).await.unwrap();
        assert_eq!(staged, 0, "garbage must not be staged");
        handle.shutdown().await;
    }

    /// A body beyond the size cap is rejected before it is ever parsed or
    /// staged, so an oversized upload cannot park itself in the store.
    #[tokio::test]
    async fn importing_an_oversized_body_is_rejected() {
        let (handle, _token, dir) = boot().await;
        let svc = handle.service().clone();
        let launcher = crate::launch::Launcher::new(dir.path());
        let profile = svc.create_profile("cookie-huge".into()).await.unwrap();
        let one = "example.com\tFALSE\t/\tFALSE\t0\tsid\tsecret\n";
        let huge = one.repeat(hollow_core::cookie::MAX_COOKIE_FILE_BYTES / one.len() + 1);
        let res = crate::cookies::import(&svc, &launcher, &profile.id, huge.as_bytes()).await;
        assert!(res.is_err(), "oversized body must be rejected");
        let staged = svc.staged_cookie_import_count(&profile.id).await.unwrap();
        assert_eq!(staged, 0, "an oversized body must not be staged");
        handle.shutdown().await;
    }

    /// A drain that cannot attach must not consume the imports. Attaching
    /// before taking is load-bearing: the reverse order deletes every parked
    /// row and applies nothing, which is how a launch that lost its browser
    /// also lost the cookies the user had queued for it.
    #[tokio::test]
    async fn a_failed_attach_leaves_staged_imports_parked() {
        let (handle, token, dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("cookie-parked".into()).await.unwrap();
        for value in ["one", "two"] {
            let (status, body) = send_text(
                handle.local_addr(),
                "POST",
                &format!("/profiles/{}/cookies/import", profile.id),
                &format!("Bearer {token}"),
                &format!("example.com\tFALSE\t/\tFALSE\t0\tsid\t{value}\n"),
                "text/plain",
            )
            .await;
            assert_eq!(status, 200, "{body}");
        }
        let staged = svc.staged_cookie_import_count(&profile.id).await.unwrap();
        assert_eq!(staged, 2, "both imports should be parked");

        // No browser was ever launched, so the drain cannot attach.
        let launcher = crate::launch::Launcher::new(dir.path());
        crate::cookies::apply_staged(&svc, &launcher, &profile.id).await;

        let staged = svc.staged_cookie_import_count(&profile.id).await.unwrap();
        assert_eq!(
            staged, 2,
            "a drain that could not attach must leave the imports parked"
        );
        handle.shutdown().await;
    }

    /// A file between axum's 2 MB default and the documented cookie cap is a
    /// legal import. The route buffers with the cookie limit, so the cap the
    /// docs promise is the cap a client meets — before this the body extractor
    /// refused such a file with a plain-text 413 the parser never saw.
    #[tokio::test]
    async fn a_cookie_file_past_axums_default_limit_is_accepted() {
        let (handle, token, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("cookie-bulky".into()).await.unwrap();
        // 3 MB of comments plus one real cookie: over the default limit,
        // inside the cap, and cheap for the parser.
        let mut file = String::with_capacity(3 * 1024 * 1024 + 64);
        while file.len() < 3 * 1024 * 1024 {
            file.push_str("# a comment line that pads the file out\n");
        }
        file.push_str("example.com\tFALSE\t/\tFALSE\t0\tsid\tsecret\n");
        let (status, body) = send_text(
            handle.local_addr(),
            "POST",
            &format!("/profiles/{}/cookies/import", profile.id),
            &format!("Bearer {token}"),
            &file,
            "text/plain",
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let staged = svc.staged_cookie_import_count(&profile.id).await.unwrap();
        assert_eq!(staged, 1, "the import was refused, not staged: {body}");
        handle.shutdown().await;
    }

    /// Past the documented cap the answer is a JSON 413, not the HTTP stack's
    /// plain-text one, so a client can show the caller why.
    #[tokio::test]
    async fn a_cookie_file_past_the_cap_is_a_json_413() {
        let (handle, token, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("cookie-oversize".into()).await.unwrap();
        let one = "example.com\tFALSE\t/\tFALSE\t0\tsid\tsecret\n";
        // Only just over the cap, so the server has read essentially the whole
        // body when it refuses: a client that still has megabytes in flight
        // gets a reset on teardown, which can swallow the response.
        let huge = one.repeat(hollow_core::cookie::MAX_COOKIE_FILE_BYTES / one.len() + 1);
        let (status, body) = post_tolerantly(
            handle.local_addr(),
            &format!("/profiles/{}/cookies/import", profile.id),
            &format!("Bearer {token}"),
            huge,
        )
        .await;
        assert_eq!(status, 413, "{body}");
        assert!(
            body.contains("\"error\""),
            "the status alone is not a message: {body}"
        );
        let staged = svc.staged_cookie_import_count(&profile.id).await.unwrap();
        assert_eq!(staged, 0, "an oversized body must not be staged");
        handle.shutdown().await;
    }
}

/// The agent task routes, behind the same admission as everything else.
///
/// These avoid starting a browser: the lifecycle test blocks the profile's
/// data directory so the task fails at launch, which exercises registration,
/// the state machine, and every route without a process.
#[cfg(test)]
mod agent_route_tests {
    use super::tests::*;

    /// The config round trip must never echo the key. Same rule, same shape,
    /// and for the same reason as the proxy password: a caller that can read
    /// the key back is a log line away from leaking it.
    #[tokio::test]
    async fn agent_config_round_trips_and_never_echoes_the_key() {
        let (handle, token, dir) = boot().await;
        let auth = format!("Bearer {token}");
        let addr = handle.local_addr();

        let (status, body) = send(
            addr,
            "PUT",
            "/agent/config",
            &auth,
            Some(&serde_json::json!({
                "base_url": "http://127.0.0.1:9/v1",
                "model": "test-model",
                "api_key": "sk-agent-test"
            })),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert!(body.contains("test-model"), "{body}");
        assert!(
            !body.contains("sk-agent-test"),
            "the key was echoed: {body}"
        );
        // Written with owner-only permissions, like the API token.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = std::fs::metadata(dir.path().join("agent.json"))
                .unwrap()
                .permissions();
            assert_eq!(perms.mode() & 0o777, 0o600);
        }

        // A merge that omits the key keeps it.
        let (status, body) = send(
            addr,
            "PUT",
            "/agent/config",
            &auth,
            Some(&serde_json::json!({ "model": "other-model" })),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            v["has_api_key"], true,
            "omitting the key dropped it: {body}"
        );

        let (status, body) = get(addr, &[("authorization", &auth)], "/agent/config").await;
        assert_eq!(status, 200);
        assert!(!body.contains("sk-agent-test"), "{body}");
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn agent_config_accepts_multiple_local_endpoints() {
        let (handle, token, _dir) = boot().await;
        let auth = format!("Bearer {token}");
        let addr = handle.local_addr();

        let (status, body) = send(
            addr,
            "PUT",
            "/agent/config",
            &auth,
            Some(&serde_json::json!({
                "endpoints": [
                    {
                        "id": "gx10",
                        "name": "GX10 Venus",
                        "base_url": "http://gx10.local:8002/v1",
                        "model": "UI-Venus",
                        "api_key": "sk-one"
                    },
                    {
                        "id": "ollama",
                        "name": "LAN Ollama",
                        "base_url": "http://192.168.1.50:11434/v1",
                        "model": "llama3.2",
                        "api_key": ""
                    }
                ],
                "active_endpoint_id": "ollama"
            })),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["model"], "llama3.2");
        assert_eq!(v["active_endpoint_id"], "ollama");
        assert_eq!(v["endpoints"].as_array().unwrap().len(), 2);
        assert_eq!(v["endpoints"][0]["has_api_key"], true);
        assert_eq!(v["endpoints"][1]["has_api_key"], false);
        assert!(!body.contains("sk-one"), "key leaked: {body}");

        let (status, body) = send(
            addr,
            "PUT",
            "/agent/config",
            &auth,
            Some(&serde_json::json!({ "active_endpoint_id": "gx10" })),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["model"], "UI-Venus");
        assert_eq!(v["has_api_key"], true);
        assert!(!body.contains("sk-one"), "{body}");

        handle.shutdown().await;
    }

    #[tokio::test]
    async fn a_bad_agent_config_is_a_400() {
        let (handle, token, _dir) = boot().await;
        let auth = format!("Bearer {token}");
        let (status, body) = send(
            handle.local_addr(),
            "PUT",
            "/agent/config",
            &auth,
            Some(&serde_json::json!({ "base_url": "ftp://nope" })),
        )
        .await;
        assert_eq!(status, 400, "{body}");
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn a_task_for_an_unknown_profile_is_a_404() {
        let (handle, token, _dir) = boot().await;
        let auth = format!("Bearer {token}");
        let (status, _) = send(
            handle.local_addr(),
            "POST",
            &format!("/profiles/{}/task", uuid::Uuid::new_v4()),
            &auth,
            Some(&serde_json::json!({ "task": "do something" })),
        )
        .await;
        assert_eq!(status, 404);
        handle.shutdown().await;
    }

    /// With no model set up a task is refused with 409 before any browser is
    /// launched, and the answer says what to do.
    #[tokio::test]
    async fn a_task_without_a_model_is_refused_before_launch() {
        let (handle, token, _dir, launcher) = boot_full().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("no-model".into()).await.unwrap();
        let (status, body) = send(
            handle.local_addr(),
            "POST",
            &format!("/profiles/{}/task", profile.id),
            &format!("Bearer {token}"),
            Some(&serde_json::json!({ "task": "do something" })),
        )
        .await;
        assert_eq!(status, 409, "{body}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["code"], "model_not_configured", "{body}");
        assert!(v["error"].as_str().unwrap().contains("model"), "{body}");
        assert_eq!(
            launcher.is_running(&profile.id).await,
            None,
            "a browser was launched"
        );
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn an_empty_task_is_a_400() {
        let (handle, token, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("quiet".into()).await.unwrap();
        let (status, _) = send(
            handle.local_addr(),
            "POST",
            &format!("/profiles/{}/task", profile.id),
            &format!("Bearer {token}"),
            Some(&serde_json::json!({ "task": "   " })),
        )
        .await;
        assert_eq!(status, 400);
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn unknown_tasks_are_404s() {
        let (handle, token, _dir) = boot().await;
        let auth = format!("Bearer {token}");
        let id = uuid::Uuid::new_v4();
        let (status, _) = get(
            handle.local_addr(),
            &[("authorization", &auth)],
            &format!("/tasks/{id}"),
        )
        .await;
        assert_eq!(status, 404);
        let (status, _) = send(
            handle.local_addr(),
            "POST",
            &format!("/tasks/{id}/cancel"),
            &auth,
            None,
        )
        .await;
        assert_eq!(status, 404);
        handle.shutdown().await;
    }

    /// The full lifecycle over HTTP, without a browser: the profile's data
    /// directory is blocked by a file, so the task fails at launch and every
    /// state change is observable through the routes.
    #[tokio::test]
    async fn a_task_that_cannot_start_reports_its_failure_through_the_routes() {
        let (handle, token, dir) = boot().await;
        let auth = format!("Bearer {token}");
        let svc = handle.service().clone();
        let profile = svc.create_profile("blocked".into()).await.unwrap();
        // A file where the data directory has to go, the same trick the
        // launcher's own tests use.
        std::fs::create_dir_all(dir.path().join("profiles")).unwrap();
        std::fs::write(
            dir.path().join("profiles").join(profile.id.to_string()),
            "x",
        )
        .unwrap();

        // A model has to be set up or the task is refused before launch. It
        // is never called: the browser fails to start first.
        let (status, body) = send(
            handle.local_addr(),
            "PUT",
            "/agent/config",
            &auth,
            Some(&serde_json::json!({
                "base_url": "http://127.0.0.1:9/v1",
                "model": "unused"
            })),
        )
        .await;
        assert_eq!(status, 200, "{body}");

        let (status, body) = send(
            handle.local_addr(),
            "POST",
            &format!("/profiles/{}/task", profile.id),
            &auth,
            Some(&serde_json::json!({
                "task": "summarise the page",
                "url": "https://example.com/"
            })),
        )
        .await;
        assert_eq!(status, 201, "{body}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        let task_id = v["id"].as_str().unwrap().to_string();
        assert_eq!(v["state"], "queued", "{body}");

        // The task ends on its own, having failed to start the browser.
        let mut state = String::new();
        for _ in 0..100 {
            let (status, body) = get(
                handle.local_addr(),
                &[("authorization", &auth)],
                &format!("/tasks/{task_id}"),
            )
            .await;
            assert_eq!(status, 200, "{body}");
            let v: serde_json::Value = serde_json::from_str(&body).unwrap();
            state = v["state"].as_str().unwrap().to_string();
            if state != "queued" && state != "running" {
                assert_eq!(state, "failed", "{body}");
                let error = v["error"].as_str().unwrap_or_default();
                assert!(
                    error.contains("could not start"),
                    "the failure did not name the browser: {error}"
                );
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert_eq!(state, "failed", "the task never reported its failure");

        // And it is listed.
        let (status, body) = get(handle.local_addr(), &[("authorization", &auth)], "/tasks").await;
        assert_eq!(status, 200);
        assert!(body.contains(&task_id), "{body}");

        // Cancelling a finished task reports it rather than erroring.
        let (status, body) = send(
            handle.local_addr(),
            "POST",
            &format!("/tasks/{task_id}/cancel"),
            &auth,
            None,
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert!(body.contains("\"failed\""), "{body}");
        handle.shutdown().await;
    }
}

/// Profile archive export / inspect / import over HTTP.
#[cfg(test)]
mod archive_route_tests {
    use super::tests::*;

    #[tokio::test]
    async fn export_inspect_import_round_trip_over_http() {
        let (handle, token, dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");
        let svc = handle.service().clone();

        let profile = svc.create_profile("alpha".into()).await.unwrap();
        let data = dir
            .path()
            .join("profiles")
            .join(profile.id.to_string())
            .join("data");
        std::fs::create_dir_all(data.join("Default")).unwrap();
        std::fs::write(data.join("Cookies"), b"cookie-bytes").unwrap();
        std::fs::write(data.join("Default/History"), b"history").unwrap();

        let (status, body) = send(
            addr,
            "POST",
            &format!("/profiles/{}/export", profile.id),
            &auth,
            None,
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let exported: serde_json::Value = serde_json::from_str(&body).unwrap();
        let path = exported["path"].as_str().unwrap();
        assert!(path.starts_with("archives/"), "{body}");
        assert!(exported["bytes"].as_u64().unwrap() > 0);
        assert!(dir.path().join(path).is_file());

        let (status, body) = send(
            addr,
            "POST",
            "/archives/inspect",
            &auth,
            Some(&serde_json::json!({ "path": path })),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let view: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(view["profileName"], "alpha");
        assert_eq!(view["sourceProfileId"], profile.id.to_string());
        assert_eq!(view["fileCount"], 2);

        let (status, body) = send(
            addr,
            "POST",
            "/archives/import",
            &auth,
            Some(&serde_json::json!({ "path": path })),
        )
        .await;
        assert_eq!(status, 201, "{body}");
        let imported: serde_json::Value = serde_json::from_str(&body).unwrap();
        let new_id = imported["id"].as_str().unwrap();
        assert_ne!(new_id, profile.id.to_string());
        assert_eq!(imported["name"], "alpha");

        let listed = svc.list_profiles().await.unwrap();
        assert_eq!(listed.len(), 2);

        handle.shutdown().await;
    }

    #[tokio::test]
    async fn path_traversal_on_inspect_is_rejected() {
        let (handle, token, _dir) = boot().await;
        let (status, body) = send(
            handle.local_addr(),
            "POST",
            "/archives/inspect",
            &format!("Bearer {token}"),
            Some(&serde_json::json!({ "path": "archives/../../etc/passwd" })),
        )
        .await;
        assert_eq!(status, 400, "{body}");
        assert!(body.contains("..") || body.contains("path"), "{body}");
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn path_traversal_on_import_is_rejected() {
        let (handle, token, _dir) = boot().await;
        let (status, body) = send(
            handle.local_addr(),
            "POST",
            "/archives/import",
            &format!("Bearer {token}"),
            Some(&serde_json::json!({ "path": "../secrets/master.key" })),
        )
        .await;
        assert_eq!(status, 400, "{body}");
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn a_traversal_entry_in_an_archive_is_a_bad_request() {
        let (handle, token, dir) = boot().await;
        let auth = format!("Bearer {token}");
        let svc = handle.service().clone();

        let profile = svc.create_profile("evil".into()).await.unwrap();
        let manifest = hollow_profile::Manifest::new(profile, None);
        let json = serde_json::to_vec(&manifest).unwrap();
        let archives = dir.path().join("archives");
        std::fs::create_dir_all(&archives).unwrap();
        {
            use std::io::Write;
            let f = std::fs::File::create(archives.join("evil.zip")).unwrap();
            let mut zip = zip::ZipWriter::new(f);
            for (name, body) in [
                ("manifest.json".to_string(), json.as_slice()),
                ("data/../../escape".to_string(), b"pwned".as_slice()),
            ] {
                zip.start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(body).unwrap();
            }
            zip.finish().unwrap();
        }

        let (status, body) = send(
            handle.local_addr(),
            "POST",
            "/archives/import",
            &auth,
            Some(&serde_json::json!({ "path": "archives/evil.zip" })),
        )
        .await;
        assert_eq!(status, 400, "{body}");
        assert!(body.contains("unsafe path"), "{body}");
        assert_eq!(
            svc.list_profiles().await.unwrap().len(),
            1,
            "a refused import must not insert a row"
        );

        handle.shutdown().await;
    }

    #[tokio::test]
    async fn an_empty_archive_is_a_bad_request() {
        let (handle, token, dir) = boot().await;
        std::fs::create_dir_all(dir.path().join("archives")).unwrap();
        std::fs::write(dir.path().join("archives/empty.zip"), b"").unwrap();

        let (status, body) = send(
            handle.local_addr(),
            "POST",
            "/archives/import",
            &format!("Bearer {token}"),
            Some(&serde_json::json!({ "path": "archives/empty.zip" })),
        )
        .await;
        assert_eq!(status, 400, "{body}");
        assert!(body.contains("empty"), "{body}");
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn archive_routes_need_the_token() {
        let (handle, _, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("guarded".into()).await.unwrap();
        for (method, path, body) in [
            ("POST", format!("/profiles/{}/export", profile.id), None),
            (
                "POST",
                "/archives/inspect".into(),
                Some(serde_json::json!({ "path": "archives/x.zip" })),
            ),
            (
                "POST",
                "/archives/import".into(),
                Some(serde_json::json!({ "path": "archives/x.zip" })),
            ),
        ] {
            let (status, _) = send(handle.local_addr(), method, &path, "", body.as_ref()).await;
            assert_eq!(status, 401, "{method} {path} reachable without a token");
        }
        handle.shutdown().await;
    }
}

#[cfg(test)]
mod delete_profile_tests {
    // Named explicitly rather than globbed: `super::*` also brings axum's `get`
    // routing helper, which collides with the test client of the same name.
    use super::tests::{boot, boot_full, get, send};
    use crate::http::parse_id;
    use std::net::SocketAddr;

    /// A SOCKS5 upstream that answers a handshake and a CONNECT with success.
    ///
    /// Enough for a launch: `ProxyManager::start` probes the upstream before
    /// binding, and the profile here has no egress expectations, so nothing
    /// reaches the network.
    fn live_upstream() -> u16 {
        use hollow_proxy::socks5;
        use std::net::{Ipv4Addr, SocketAddr, TcpListener};

        let l = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                std::thread::spawn(move || {
                    let _ = socks5::read_greeting(&mut c);
                    let _ = socks5::write_method(&mut c, socks5::METHOD_NONE);
                    if socks5::read_connect(&mut c).is_ok() {
                        let _ = socks5::write_reply(
                            &mut c,
                            socks5::REP_SUCCEEDED,
                            "127.0.0.1:0".parse().unwrap(),
                        );
                    }
                    let _ = c.shutdown(std::net::Shutdown::Both);
                });
            }
        });
        port
    }

    /// Creates a proxy and a profile attached to it over the wire, and returns
    /// the profile's id as a string.
    async fn profile_on_a_proxy(addr: SocketAddr, auth: &str, name: &str) -> String {
        let created = send(
            addr,
            "POST",
            "/proxies",
            auth,
            Some(&serde_json::json!({
                "name": "upstream",
                "kind": "socks5",
                "host": "127.0.0.1",
                "port": live_upstream(),
            })),
        )
        .await;
        assert_eq!(created.0, 201, "proxy create failed: {}", created.1);
        let proxy_id = serde_json::from_str::<serde_json::Value>(&created.1).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let created = send(
            addr,
            "POST",
            "/profiles",
            auth,
            Some(&serde_json::json!({ "name": name, "proxy_id": proxy_id })),
        )
        .await;
        assert_eq!(created.0, 201, "profile create failed: {}", created.1);
        serde_json::from_str::<serde_json::Value>(&created.1).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    /// Deleting a running profile must stop its browser and its proxy endpoint.
    ///
    /// The bug this pins: `DELETE /profiles/{id}` removed the row and left the
    /// browser running. Nothing can stop it afterwards - the row that named it
    /// is gone - and its local proxy endpoint stayed in the launcher's registry
    /// holding a port and a connection to the upstream. The clients that ran
    /// before this stopped the profile first, from the client side; a crash or
    /// any other API caller in between produced the orphan. The ordering
    /// belongs on the server, where every caller gets it.
    #[tokio::test]
    async fn deleting_a_running_profile_stops_its_browser_and_proxy() {
        let (handle, token, dir, launcher) = boot_full().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");

        // A stand-in engine: a launch must not need a real Chrome.
        let log = dir.path().join("args.log");
        let binary = crate::launch::tests::stub_engine(&dir.path().join("src"), &log);
        crate::launch::tests::pin(dir.path(), &binary);

        let id = profile_on_a_proxy(addr, &auth, "doomed").await;
        let pid = parse_id(&id).unwrap();

        let launched = send(
            addr,
            "POST",
            &format!("/profiles/{id}/launch"),
            &auth,
            Some(&serde_json::json!({ "themed": false })),
        )
        .await;
        assert_eq!(launched.0, 200, "launch failed: {}", launched.1);
        assert_eq!(
            launcher.is_running(&pid).await,
            Some(true),
            "the browser should be tracked before the delete"
        );
        assert!(
            launcher.has_live_proxy(pid),
            "the launch should have left a local proxy endpoint"
        );

        let deleted = send(addr, "DELETE", &format!("/profiles/{id}"), &auth, None).await;
        assert_eq!(deleted.0, 204, "delete failed: {}", deleted.1);

        assert_eq!(
            launcher.is_running(&pid).await,
            None,
            "the browser outlived the row that named it"
        );
        assert!(
            !launcher.has_live_proxy(pid),
            "the proxy endpoint outlived the profile, still holding its port"
        );
        let gone = get(
            addr,
            &[("authorization", &auth)],
            &format!("/profiles/{id}"),
        )
        .await;
        assert_eq!(gone.0, 404, "the row should be gone: {}", gone.1);

        handle.shutdown().await;
    }

    /// Deleting a profile that is not running must still work: `stop` on an
    /// untracked profile succeeds, so the new ordering cannot turn an ordinary
    /// delete into an error.
    #[tokio::test]
    async fn deleting_a_stopped_profile_still_succeeds() {
        let (handle, token, _dir, _launcher) = boot_full().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");

        let created = send(
            addr,
            "POST",
            "/profiles",
            &auth,
            Some(&serde_json::json!({ "name": "never-launched" })),
        )
        .await;
        assert_eq!(created.0, 201, "create failed: {}", created.1);
        let id = serde_json::from_str::<serde_json::Value>(&created.1).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let deleted = send(addr, "DELETE", &format!("/profiles/{id}"), &auth, None).await;
        assert_eq!(deleted.0, 204, "{}", deleted.1);
        handle.shutdown().await;
    }

    /// Changing a running profile's proxy route or mutating its active proxy
    /// must fail with 409 Conflict, while non-proxy updates still succeed;
    /// archived proxied profiles preserve `proxy_required: true` across import
    /// and refuse direct launch with 409 until a proxy is attached or direct
    /// access is explicitly approved.
    #[tokio::test]
    async fn running_profile_blocks_live_proxy_mutation_and_archive_import_enforces_proxy_required()
    {
        let (handle, token, dir, _launcher) = boot_full().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");

        let log = dir.path().join("args.log");
        let binary = crate::launch::tests::stub_engine(&dir.path().join("src"), &log);
        crate::launch::tests::pin(dir.path(), &binary);

        let id = profile_on_a_proxy(addr, &auth, "proxied-live").await;
        let prof_body = get(
            addr,
            &[("authorization", &auth)],
            &format!("/profiles/{id}"),
        )
        .await;
        let prof_json: serde_json::Value = serde_json::from_str(&prof_body.1).unwrap();
        let proxy1_id = prof_json["proxy_id"].as_str().unwrap().to_string();
        assert_eq!(prof_json["proxy_required"], true);

        let proxy2_resp = send(
            addr,
            "POST",
            "/proxies",
            &auth,
            Some(&serde_json::json!({
                "name": "upstream-2",
                "kind": "socks5",
                "host": "127.0.0.1",
                "port": live_upstream(),
            })),
        )
        .await;
        assert_eq!(proxy2_resp.0, 201);
        let proxy2_id = serde_json::from_str::<serde_json::Value>(&proxy2_resp.1).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Launch the profile on proxy1.
        let launched = send(
            addr,
            "POST",
            &format!("/profiles/{id}/launch"),
            &auth,
            Some(&serde_json::json!({ "themed": false })),
        )
        .await;
        assert_eq!(launched.0, 200, "{}", launched.1);

        let route = get(
            addr,
            &[("authorization", &auth)],
            &format!("/profiles/{id}/route"),
        )
        .await;
        assert_eq!(route.0, 200);
        let route_json: serde_json::Value = serde_json::from_str(&route.1).unwrap();
        assert_eq!(route_json["state"], "applied");
        assert_eq!(route_json["applied_proxy_id"], proxy1_id);

        // Switching proxy1 -> proxy2 while running is 409.
        let switch_res = send(
            addr,
            "PATCH",
            &format!("/profiles/{id}"),
            &auth,
            Some(&serde_json::json!({ "name": "proxied-live", "proxy_id": proxy2_id })),
        )
        .await;
        assert_eq!(switch_res.0, 409, "{}", switch_res.1);

        // Detaching proxy1 -> null while running is 409.
        let detach_res = send(
            addr,
            "PATCH",
            &format!("/profiles/{id}"),
            &auth,
            Some(&serde_json::json!({ "name": "proxied-live", "proxy_id": null })),
        )
        .await;
        assert_eq!(detach_res.0, 409, "{}", detach_res.1);

        // Updating active proxy1 while in use by a running browser is 409.
        let edit_proxy = send(
            addr,
            "PUT",
            &format!("/proxies/{proxy1_id}"),
            &auth,
            Some(&serde_json::json!({
                "name": "mutated",
                "kind": "socks5",
                "host": "127.0.0.1",
                "port": live_upstream(),
            })),
        )
        .await;
        assert_eq!(edit_proxy.0, 409, "{}", edit_proxy.1);

        // Non-proxy edits (e.g. renaming) while keeping the same proxy_id succeed.
        let rename_res = send(
            addr,
            "PATCH",
            &format!("/profiles/{id}"),
            &auth,
            Some(&serde_json::json!({ "name": "proxied-renamed", "proxy_id": proxy1_id })),
        )
        .await;
        assert_eq!(rename_res.0, 200, "{}", rename_res.1);

        // Stop the profile so we can export it as an archive and re-import it.
        let stopped = send(addr, "POST", &format!("/profiles/{id}/stop"), &auth, None).await;
        assert_eq!(stopped.0, 204);

        let exported = send(addr, "POST", &format!("/profiles/{id}/export"), &auth, None).await;
        assert_eq!(exported.0, 200, "{}", exported.1);
        let rel_path = serde_json::from_str::<serde_json::Value>(&exported.1).unwrap()["path"]
            .as_str()
            .unwrap()
            .to_string();

        let inspected = send(
            addr,
            "POST",
            "/archives/inspect",
            &auth,
            Some(&serde_json::json!({ "path": rel_path })),
        )
        .await;
        assert_eq!(inspected.0, 200, "{}", inspected.1);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&inspected.1).unwrap()["proxyRequired"],
            true
        );

        let imported = send(
            addr,
            "POST",
            "/archives/import",
            &auth,
            Some(&serde_json::json!({ "path": rel_path })),
        )
        .await;
        assert_eq!(imported.0, 201, "{}", imported.1);
        let imp_json: serde_json::Value = serde_json::from_str(&imported.1).unwrap();
        let imp_id = imp_json["id"].as_str().unwrap().to_string();
        assert!(imp_json["proxy_id"].is_null());
        assert_eq!(imp_json["proxy_required"], true);

        // Launching the imported profile without a proxy must fail closed with 409!
        let blocked_launch = send(
            addr,
            "POST",
            &format!("/profiles/{imp_id}/launch"),
            &auth,
            Some(&serde_json::json!({ "themed": false })),
        )
        .await;
        assert_eq!(blocked_launch.0, 409, "{}", blocked_launch.1);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&blocked_launch.1).unwrap()["code"],
            "proxy_required"
        );

        // Explicitly approving direct connection (`proxy_required: false`) allows launch.
        let allow_direct = send(
            addr,
            "PATCH",
            &format!("/profiles/{imp_id}"),
            &auth,
            Some(&serde_json::json!({
                "name": "proxied-renamed",
                "proxy_id": null,
                "proxy_required": false
            })),
        )
        .await;
        assert_eq!(allow_direct.0, 200, "{}", allow_direct.1);

        let ok_launch = send(
            addr,
            "POST",
            &format!("/profiles/{imp_id}/launch"),
            &auth,
            Some(&serde_json::json!({ "themed": false })),
        )
        .await;
        assert_eq!(ok_launch.0, 200, "{}", ok_launch.1);
        let _ = send(
            addr,
            "POST",
            &format!("/profiles/{imp_id}/stop"),
            &auth,
            None,
        )
        .await;

        handle.shutdown().await;
    }

    #[tokio::test]
    async fn scoped_tokens_enforce_profile_acl_capabilities_rate_limits_and_revocation() {
        let (handle, root_token, _dir) = boot().await;
        let addr = handle.local_addr();
        let root_auth = format!("Bearer {root_token}");

        // Create two profiles: A (allowed) and B (forbidden).
        let p_a: serde_json::Value = serde_json::from_str(
            &send(
                addr,
                "POST",
                "/profiles",
                &root_auth,
                Some(&serde_json::json!({ "name": "allowed-a" })),
            )
            .await
            .1,
        )
        .unwrap();
        let p_b: serde_json::Value = serde_json::from_str(
            &send(
                addr,
                "POST",
                "/profiles",
                &root_auth,
                Some(&serde_json::json!({ "name": "forbidden-b" })),
            )
            .await
            .1,
        )
        .unwrap();
        let id_a = p_a["id"].as_str().unwrap();
        let id_b = p_b["id"].as_str().unwrap();

        // Mint a scoped token restricted to profile A, observe=true, delete_profiles=false, rate_limit=3/min.
        let minted_resp = send(
            addr,
            "POST",
            "/auth/tokens",
            &root_auth,
            Some(&serde_json::json!({
                "name": "ci-worker",
                "allowed_profiles": [id_a],
                "capabilities": {
                    "observe": true,
                    "session_act": false,
                    "run_tasks": false,
                    "run_playbooks": false,
                    "delete_profiles": false,
                    "manage_vault": false
                },
                "rate_limit_per_min": 3
            })),
        )
        .await;
        assert_eq!(minted_resp.0, 201, "{}", minted_resp.1);

        // A capability name that doesn't exist is refused, not silently
        // replaced by the default grants.
        let unknown_cap = send(
            addr,
            "POST",
            "/auth/tokens",
            &root_auth,
            Some(&serde_json::json!({
                "name": "typo",
                "capabilities": { "read_profiles": true }
            })),
        )
        .await;
        assert_eq!(unknown_cap.0, 400, "{}", unknown_cap.1);
        let zero_ttl = send(
            addr,
            "POST",
            "/auth/tokens",
            &root_auth,
            Some(&serde_json::json!({ "name": "zero", "ttl_seconds": 0 })),
        )
        .await;
        assert_eq!(zero_ttl.0, 400, "{}", zero_ttl.1);
        assert!(unknown_cap.1.contains("read_profiles"), "{}", unknown_cap.1);
        let minted_json: serde_json::Value = serde_json::from_str(&minted_resp.1).unwrap();
        let scoped_raw = minted_json["token"].as_str().unwrap();
        let token_id = minted_json["record"]["id"].as_str().unwrap();
        assert!(scoped_raw.starts_with("hlw_tok_"));
        let scoped_auth = format!("Bearer {scoped_raw}");

        // 1. Allowed read on profile A succeeds (request #1 of 3).
        let read_a = get(
            addr,
            &[("authorization", &scoped_auth)],
            &format!("/profiles/{id_a}"),
        )
        .await;
        assert_eq!(read_a.0, 200, "{}", read_a.1);

        // 2. Read on forbidden profile B is rejected with 403 (request #2 of 3).
        let read_b = get(
            addr,
            &[("authorization", &scoped_auth)],
            &format!("/profiles/{id_b}"),
        )
        .await;
        assert_eq!(read_b.0, 403);

        // 3. Privileged endpoint `/auth/tokens` is rejected with 403 (request #3 of 3).
        let self_escalate = get(addr, &[("authorization", &scoped_auth)], "/auth/tokens").await;
        assert_eq!(self_escalate.0, 403);

        // 4. Fourth request within the minute exceeds rate_limit_per_min=3 -> 429 Too Many Requests!
        let throttled = get(
            addr,
            &[("authorization", &scoped_auth)],
            &format!("/profiles/{id_a}"),
        )
        .await;
        assert_eq!(throttled.0, 429, "{}", throttled.1);

        // 5. Revoke token and verify list never leaks raw token string.
        let listed = get(addr, &[("authorization", &root_auth)], "/auth/tokens").await;
        assert_eq!(listed.0, 200);
        assert!(!listed.1.contains(scoped_raw));

        let revoked = send(
            addr,
            "DELETE",
            &format!("/auth/tokens/{token_id}"),
            &root_auth,
            None,
        )
        .await;
        assert_eq!(revoked.0, 204);

        handle.shutdown().await;
    }

    #[tokio::test]
    async fn vault_secrets_seal_material_and_enforce_strict_origin_and_password_field_pins() {
        let (handle, token, _dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");

        let prof: serde_json::Value = serde_json::from_str(
            &send(
                addr,
                "POST",
                "/profiles",
                &auth,
                Some(&serde_json::json!({ "name": "vault-prof" })),
            )
            .await
            .1,
        )
        .unwrap();
        let pid = parse_id(prof["id"].as_str().unwrap()).unwrap();

        // Create vault secret with primary_origin + allowed_origins SSO + TOTP seed.
        let created = send(
            addr,
            "POST",
            "/vault/secrets",
            &auth,
            Some(&serde_json::json!({
                "alias": "acme-prod",
                "primary_origin": "https://app.acme.example:443/login",
                "allowed_origins": ["https://sso.acme.example/oauth"],
                "profile_id": pid.to_string(),
                "username": "ops@acme.example",
                "password": "UltraSecretPassword!99",
                "totp_secret": "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"
            })),
        )
        .await;
        assert_eq!(created.0, 201, "{}", created.1);
        assert!(!created.1.contains("UltraSecretPassword!99"));
        assert!(!created.1.contains("GEZDGNBVGY3TQOJQ"));
        let view: serde_json::Value = serde_json::from_str(&created.1).unwrap();
        assert_eq!(view["primary_origin"], "https://app.acme.example");
        assert!(view["handles"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("{{secret:acme-prod.password}}")));

        // Late-binding succeeds on primary_origin and allowed_origins with type="password".
        let ok_primary = crate::vault::resolve_secret_handles(
            handle.service(),
            pid,
            "{{secret:acme-prod.password}}",
            "https://app.acme.example",
            Some("password"),
        )
        .await
        .unwrap();
        assert_eq!(ok_primary.plaintext, "UltraSecretPassword!99");
        assert!(ok_primary.used_secrets);

        let ok_sso_totp = crate::vault::resolve_secret_handles(
            handle.service(),
            pid,
            "{{secret:acme-prod.totp}}",
            "https://sso.acme.example",
            Some("text"),
        )
        .await
        .unwrap();
        assert_eq!(ok_sso_totp.plaintext.len(), 6);
        assert!(ok_sso_totp.plaintext.chars().all(|c| c.is_ascii_digit()));

        // Refuses password handle on non-password <input type="text">!
        let text_field_err = crate::vault::resolve_secret_handles(
            handle.service(),
            pid,
            "{{secret:acme-prod.password}}",
            "https://app.acme.example",
            Some("text"),
        )
        .await
        .err()
        .expect("should refuse text input");
        assert!(
            text_field_err.contains("type=\"password\""),
            "{text_field_err}"
        );

        // Refuses unapproved subdomain / cross-origin!
        let origin_err = crate::vault::resolve_secret_handles(
            handle.service(),
            pid,
            "{{secret:acme-prod.username}}",
            "https://evil.acme.example",
            Some("text"),
        )
        .await
        .err()
        .expect("should refuse unapproved subdomain");
        assert!(origin_err.contains("origin pin violation"), "{origin_err}");

        handle.shutdown().await;
    }

    #[tokio::test]
    async fn playbooks_quarantine_selector_heals_until_promoted_and_batches_deduplicate() {
        let (handle, token, _dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");

        let pb_resp = send(
            addr,
            "POST",
            "/playbooks",
            &auth,
            Some(&serde_json::json!({
                "name": "Monthly Export",
                "description": "Deterministic export flow",
                "parameters": [{ "name": "month", "required": true }],
                "steps": [
                    { "step": "navigate", "url": "https://portal.example/reports/{{param.month}}" },
                    { "step": "click", "locator": "button:Download CSV" }
                ],
                "on_locator_miss": "quarantine_heal"
            })),
        )
        .await;
        assert_eq!(pb_resp.0, 201, "{}", pb_resp.1);
        let pb_json: serde_json::Value = serde_json::from_str(&pb_resp.1).unwrap();
        let pb_id = pb_json["id"].as_str().unwrap().to_string();

        // Quarantine a healed selector via Service; verify saved steps remain untouched!
        handle
            .service()
            .record_playbook_heal(
                &pb_id,
                hollow_store::PendingSelectorHeal {
                    heal_id: "heal_1".into(),
                    step_index: 1,
                    original_locator: "button:Download CSV".into(),
                    proposed_locator: "button:Export CSV".into(),
                    matched_role: "button".into(),
                    matched_name: "Export CSV".into(),
                    observed_url: "https://portal.example/reports/2026-11".into(),
                    created_at: "2026-11-23T00:00:00Z".into(),
                },
            )
            .await
            .unwrap();

        let fetched = get(
            addr,
            &[("authorization", &auth)],
            &format!("/playbooks/{pb_id}"),
        )
        .await;
        let fetched_json: serde_json::Value = serde_json::from_str(&fetched.1).unwrap();
        assert_eq!(fetched_json["steps"][1]["locator"], "button:Download CSV");
        assert_eq!(fetched_json["pending_heals"].as_array().unwrap().len(), 1);

        // An unknown heal id is refused, and nothing changes.
        let typo = send(
            addr,
            "POST",
            &format!("/playbooks/{pb_id}/promote-heals"),
            &auth,
            Some(&serde_json::json!({ "heal_ids": ["heal_1", "heal_9"] })),
        )
        .await;
        assert_eq!(typo.0, 400, "{}", typo.1);
        assert!(typo.1.contains("heal_9"), "{}", typo.1);

        // Explicitly promote heal_1 -> step[1] updates and pending_heals empties!
        let promoted = send(
            addr,
            "POST",
            &format!("/playbooks/{pb_id}/promote-heals"),
            &auth,
            Some(&serde_json::json!({ "heal_ids": ["heal_1"] })),
        )
        .await;
        assert_eq!(promoted.0, 200, "{}", promoted.1);
        let prom_json: serde_json::Value = serde_json::from_str(&promoted.1).unwrap();
        assert_eq!(prom_json["steps"][1]["locator"], "button:Export CSV");
        assert!(prom_json["pending_heals"].as_array().unwrap().is_empty());

        // Fleet batch validation: duplicate profile_ids in a batch are rejected with 400.
        let prof: serde_json::Value = serde_json::from_str(
            &send(
                addr,
                "POST",
                "/profiles",
                &auth,
                Some(&serde_json::json!({ "name": "fleet-1" })),
            )
            .await
            .1,
        )
        .unwrap();
        let pid = prof["id"].as_str().unwrap();

        let dup_batch = send(
            addr,
            "POST",
            "/batches",
            &auth,
            Some(&serde_json::json!({
                "name": "dup-test",
                "profile_ids": [pid, pid],
                "workload": { "kind": "playbook", "playbook_id": pb_id }
            })),
        )
        .await;
        assert_eq!(dup_batch.0, 400, "{}", dup_batch.1);

        handle.shutdown().await;
    }

    #[tokio::test]
    async fn coherence_audit_detects_workspace_collision_and_waf_purge_preserves_logins() {
        let (handle, token, dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");

        // Create one shared proxy and two profiles attached to it -> triggers Gate G6 collision!
        let px_resp = send(
            addr,
            "POST",
            "/proxies",
            &auth,
            Some(&serde_json::json!({
                "name": "Shared Berlin",
                "kind": "socks5",
                "host": "de-ber.example",
                "port": 1080,
                "socks_remote_dns": true,
                "expected_ip": "185.220.101.42"
            })),
        )
        .await;
        assert_eq!(px_resp.0, 201, "{}", px_resp.1);
        let px_id = serde_json::from_str::<serde_json::Value>(&px_resp.1).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let p1_resp = send(
            addr,
            "POST",
            "/profiles",
            &auth,
            Some(&serde_json::json!({ "name": "Alpha", "proxy_id": px_id })),
        )
        .await;
        assert_eq!(p1_resp.0, 201, "{}", p1_resp.1);
        let p1_id = serde_json::from_str::<serde_json::Value>(&p1_resp.1).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let p2_resp = send(
            addr,
            "POST",
            "/profiles",
            &auth,
            Some(&serde_json::json!({ "name": "Beta", "proxy_id": px_id })),
        )
        .await;
        assert_eq!(p2_resp.0, 201, "{}", p2_resp.1);

        // Seed an offline Chromium Cookies SQLite DB for Alpha with cf_clearance + login_session.
        let cookies_dir = dir
            .path()
            .join("profiles")
            .join(&p1_id)
            .join("data")
            .join("Default")
            .join("Network");
        std::fs::create_dir_all(&cookies_dir).unwrap();
        let conn = rusqlite::Connection::open(cookies_dir.join("Cookies")).unwrap();
        conn.execute_batch(
            "CREATE TABLE cookies (
                creation_utc INTEGER NOT NULL,
                host_key TEXT NOT NULL,
                top_frame_site_key TEXT NOT NULL DEFAULT '',
                name TEXT NOT NULL,
                value TEXT NOT NULL DEFAULT '',
                encrypted_value BLOB NOT NULL DEFAULT X'',
                last_update_utc INTEGER NOT NULL DEFAULT 0
            );
            INSERT INTO cookies (creation_utc, host_key, name, last_update_utc)
            VALUES (13380000000000000, '.shop.example', 'cf_clearance', 13380000000000000),
                   (13380000000000000, '.shop.example', '_abck', 13380000000000000),
                   (13380000000000000, '.shop.example', 'auth_session', 13380100000000000);",
        )
        .unwrap();
        drop(conn);

        // 1. Coherence audit works offline (stopped profile) and flags G6 Workspace IP Collision!
        let coh = get(
            addr,
            &[("authorization", &auth)],
            &format!("/profiles/{p1_id}/coherence"),
        )
        .await;
        assert_eq!(coh.0, 200, "{}", coh.1);
        let coh_json: serde_json::Value = serde_json::from_str(&coh.1).unwrap();
        assert_eq!(coh_json["band"], "veto");
        assert_eq!(coh_json["gates"].as_array().unwrap().len(), 10);
        assert_eq!(
            coh_json["storage"]["waf_tokens"].as_array().unwrap().len(),
            2
        );
        assert_eq!(
            coh_json["workspace_collision"]["colliding_profiles"][0],
            "Beta"
        );

        // 2. Selective WAF purge removes cf_clearance & _abck while preserving auth_session!
        let purge = send(
            addr,
            "POST",
            &format!("/profiles/{p1_id}/cookies/purge-waf"),
            &auth,
            None,
        )
        .await;
        assert_eq!(purge.0, 200, "{}", purge.1);
        let purge_json: serde_json::Value = serde_json::from_str(&purge.1).unwrap();
        assert_eq!(purge_json["mode"], "offline_db");
        assert_eq!(purge_json["purged"].as_array().unwrap().len(), 2);
        assert_eq!(purge_json["preservedCookieCount"], 1);

        handle.shutdown().await;
    }

    #[tokio::test]
    async fn coherence_quick_fix_repairs_browser_settings_and_improves_score() {
        let (handle, token, _dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");

        // Create a profile with multiple browser/hygiene contradictions:
        // Windows UA + Apple Metal GPU, hide_automation=false, invalid device_memory=3,
        // no screen dimensions, no noise_seed.
        let created = send(
            addr,
            "POST",
            "/profiles",
            &auth,
            Some(&serde_json::json!({
                "name": "BrokenConfig",
                "settings": {
                    "hide_automation": false,
                    "user_agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/158.0.0.0 Safari/537.36",
                    "webgl_vendor": "Google Inc. (Apple)",
                    "webgl_renderer": "ANGLE (Apple, ANGLE Metal Renderer: Apple M2, Unspecified Version)",
                    "hardware_concurrency": 1,
                    "device_memory": 3
                }
            })),
        )
        .await;
        assert_eq!(created.0, 201, "{}", created.1);
        let pid = serde_json::from_str::<serde_json::Value>(&created.1).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Pre-fix audit should report fatal contradictions, short_report, and auto_fixable_count > 0.
        let before = get(
            addr,
            &[("authorization", &auth)],
            &format!("/profiles/{pid}/coherence"),
        )
        .await;
        assert_eq!(before.0, 200, "{}", before.1);
        let before_json: serde_json::Value = serde_json::from_str(&before.1).unwrap();
        assert_eq!(before_json["band"], "veto");
        assert!(
            before_json["auto_fixable_count"].as_u64().unwrap_or(0) >= 4,
            "expected multiple auto-fixable findings: {before_json}"
        );
        assert!(
            !before_json["short_report"]
                .as_str()
                .unwrap_or("")
                .is_empty(),
            "short_report must be populated"
        );

        // Quick Fix automatically repairs browser config settings and lifts score.
        let fixed = send(
            addr,
            "POST",
            &format!("/profiles/{pid}/coherence/fix"),
            &auth,
            None,
        )
        .await;
        assert_eq!(fixed.0, 200, "{}", fixed.1);
        let fixed_json: serde_json::Value = serde_json::from_str(&fixed.1).unwrap();
        let before_score = fixed_json["before_score"].as_f64().unwrap();
        let after_score = fixed_json["after_score"].as_f64().unwrap();
        assert!(
            after_score > before_score,
            "expected after_score ({after_score}) > before_score ({before_score})"
        );
        assert_eq!(fixed_json["report"]["auto_fixable_count"].as_u64(), Some(0));
        assert_eq!(fixed_json["profile"]["settings"]["hide_automation"], true);
        assert_eq!(fixed_json["profile"]["settings"]["device_memory"], 8);
        assert_eq!(fixed_json["profile"]["settings"]["hardware_concurrency"], 8);
        assert!(fixed_json["profile"]["settings"]["noise_seed"].is_u64());
        assert!(
            !fixed_json["applied_fixes"].as_array().unwrap().is_empty(),
            "applied_fixes should list concrete updates"
        );

        handle.shutdown().await;
    }

    /// Audit P1-3: a UA for another OS than this machine, a New York
    /// timezone with German, and 64 cores used to pass G1 and G3 as clean.
    #[tokio::test]
    async fn coherence_flags_host_os_and_timezone_language_and_fixes_them() {
        let (handle, token, _dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");
        let foreign_ua = if cfg!(target_os = "windows") {
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36"
        } else {
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36"
        };
        let created = send(
            addr,
            "POST",
            "/profiles",
            &auth,
            Some(&serde_json::json!({
                "name": "Contradictions",
                "settings": {
                    "hide_automation": true,
                    "user_agent": foreign_ua,
                    "timezone": "America/New_York",
                    "accept_languages": "de-DE,de;q=0.9",
                    "hardware_concurrency": 64,
                    "device_memory": 8
                }
            })),
        )
        .await;
        assert_eq!(created.0, 201, "{}", created.1);
        let pid = serde_json::from_str::<serde_json::Value>(&created.1).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        let ids = |report: &serde_json::Value| -> Vec<String> {
            report["audit_findings"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| f["id"].as_str().unwrap().to_string())
                .collect()
        };
        let gate = |report: &serde_json::Value, id: &str| -> String {
            report["gates"]
                .as_array()
                .unwrap()
                .iter()
                .find(|g| g["id"] == id)
                .unwrap()["status"]
                .as_str()
                .unwrap()
                .to_string()
        };

        let before = get(
            addr,
            &[("authorization", &auth)],
            &format!("/profiles/{pid}/coherence"),
        )
        .await;
        assert_eq!(before.0, 200, "{}", before.1);
        let before_json: serde_json::Value = serde_json::from_str(&before.1).unwrap();
        let before_ids = ids(&before_json);
        assert!(
            before_ids.iter().any(|f| f == "ua_host_os_mismatch"),
            "{before_ids:?}"
        );
        assert!(
            before_ids.iter().any(|f| f == "timezone_language_mismatch"),
            "{before_ids:?}"
        );
        assert_eq!(gate(&before_json, "G1"), "veto");
        assert_eq!(gate(&before_json, "G3"), "caution");
        assert_ne!(before_json["band"], "ready");
        assert!(
            before_json["short_report"]
                .as_str()
                .unwrap()
                .contains("vetoed by G1"),
            "{}",
            before_json["short_report"]
        );

        // One finding at a time: only Accept-Language changes.
        let one = send(
            addr,
            "POST",
            &format!("/profiles/{pid}/coherence/fix/timezone_language_mismatch"),
            &auth,
            None,
        )
        .await;
        assert_eq!(one.0, 200, "{}", one.1);
        let one_json: serde_json::Value = serde_json::from_str(&one.1).unwrap();
        let settings = &one_json["profile"]["settings"];
        assert_eq!(settings["accept_languages"], "en-US,en");
        assert_eq!(settings["timezone"], "America/New_York");
        assert_eq!(settings["user_agent"], foreign_ua);
        assert_eq!(gate(&one_json["report"], "G3"), "pass");
        assert!(ids(&one_json["report"])
            .iter()
            .any(|f| f == "ua_host_os_mismatch"));

        // Fix all clears the host-OS contradiction too.
        let all = send(
            addr,
            "POST",
            &format!("/profiles/{pid}/coherence/fix"),
            &auth,
            None,
        )
        .await;
        assert_eq!(all.0, 200, "{}", all.1);
        let all_json: serde_json::Value = serde_json::from_str(&all.1).unwrap();
        let after_ids = ids(&all_json["report"]);
        assert!(
            !after_ids.iter().any(|f| f == "ua_host_os_mismatch"),
            "{after_ids:?}"
        );
        assert!(
            !after_ids.iter().any(|f| f == "timezone_language_mismatch"),
            "{after_ids:?}"
        );
        assert_eq!(gate(&all_json["report"], "G1"), "pass");
        assert_ne!(all_json["profile"]["settings"]["user_agent"], foreign_ua);

        handle.shutdown().await;
    }

    #[tokio::test]
    async fn coherence_fix_can_repair_one_finding_and_leave_the_rest() {
        let (handle, token, _dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");
        let ua = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/158.0.0.0 Safari/537.36";
        let created = send(
            addr,
            "POST",
            "/profiles",
            &auth,
            Some(&serde_json::json!({
                "name": "OneAtATime",
                "settings": {
                    "hide_automation": false,
                    "user_agent": ua,
                    "hardware_concurrency": 1,
                    "device_memory": 3
                }
            })),
        )
        .await;
        assert_eq!(created.0, 201, "{}", created.1);
        let pid = serde_json::from_str::<serde_json::Value>(&created.1).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        let ids = |report: &serde_json::Value| -> Vec<String> {
            report["audit_findings"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| f["id"].as_str().unwrap().to_string())
                .collect()
        };

        let before = get(
            addr,
            &[("authorization", &auth)],
            &format!("/profiles/{pid}/coherence"),
        )
        .await;
        assert_eq!(before.0, 200, "{}", before.1);
        let before_json: serde_json::Value = serde_json::from_str(&before.1).unwrap();
        let before_ids = ids(&before_json);
        for id in [
            "hide_automation_disabled",
            "headless_ua_leak",
            "invalid_hardware_specs",
        ] {
            assert!(
                before_ids.iter().any(|f| f == id),
                "{id} missing: {before_ids:?}"
            );
        }
        let before_fixable = before_json["auto_fixable_count"].as_u64().unwrap();

        // Fix only automation concealment.
        let fixed = send(
            addr,
            "POST",
            &format!("/profiles/{pid}/coherence/fix/hide_automation_disabled"),
            &auth,
            None,
        )
        .await;
        assert_eq!(fixed.0, 200, "{}", fixed.1);
        let fixed_json: serde_json::Value = serde_json::from_str(&fixed.1).unwrap();
        let settings = &fixed_json["profile"]["settings"];
        assert_eq!(settings["hide_automation"], true);
        // Everything else is untouched.
        assert_eq!(settings["user_agent"], ua);
        assert_eq!(settings["device_memory"], 3);
        assert_eq!(settings["hardware_concurrency"], 1);
        assert!(settings["noise_seed"].is_null());
        assert_eq!(
            fixed_json["applied_fixes"].as_array().unwrap().len(),
            1,
            "{fixed_json}"
        );
        let after_ids = ids(&fixed_json["report"]);
        assert!(!after_ids.iter().any(|f| f == "hide_automation_disabled"));
        assert!(after_ids.iter().any(|f| f == "headless_ua_leak"));
        assert!(after_ids.iter().any(|f| f == "invalid_hardware_specs"));
        assert_eq!(
            fixed_json["report"]["auto_fixable_count"].as_u64(),
            Some(before_fixable - 1)
        );

        // The same finding again is no longer in the report: 409.
        let again = send(
            addr,
            "POST",
            &format!("/profiles/{pid}/coherence/fix/hide_automation_disabled"),
            &auth,
            None,
        )
        .await;
        assert_eq!(again.0, 409, "{}", again.1);

        // Ids Quick Fix can't repair, or doesn't know, are rejected.
        for bad in [
            "socks_remote_dns_disabled",
            "workspace_ip_collision",
            "nope",
        ] {
            let r = send(
                addr,
                "POST",
                &format!("/profiles/{pid}/coherence/fix/{bad}"),
                &auth,
                None,
            )
            .await;
            assert_eq!(r.0, 400, "{bad}: {}", r.1);
        }

        // The UA fix replaces the headless string only.
        let ua_fixed = send(
            addr,
            "POST",
            &format!("/profiles/{pid}/coherence/fix/headless_ua_leak"),
            &auth,
            None,
        )
        .await;
        assert_eq!(ua_fixed.0, 200, "{}", ua_fixed.1);
        let ua_json: serde_json::Value = serde_json::from_str(&ua_fixed.1).unwrap();
        let new_ua = ua_json["profile"]["settings"]["user_agent"]
            .as_str()
            .unwrap();
        assert!(
            !new_ua.to_ascii_lowercase().contains("headless"),
            "{new_ua}"
        );
        assert_eq!(ua_json["profile"]["settings"]["device_memory"], 3);

        // Fix-all still repairs whatever is left.
        let all = send(
            addr,
            "POST",
            &format!("/profiles/{pid}/coherence/fix"),
            &auth,
            None,
        )
        .await;
        assert_eq!(all.0, 200, "{}", all.1);
        let all_json: serde_json::Value = serde_json::from_str(&all.1).unwrap();
        assert_eq!(all_json["report"]["auto_fixable_count"].as_u64(), Some(0));

        // Unknown profile: 404.
        let missing = send(
            addr,
            "POST",
            &format!(
                "/profiles/{}/coherence/fix/hide_automation_disabled",
                uuid::Uuid::new_v4()
            ),
            &auth,
            None,
        )
        .await;
        assert_eq!(missing.0, 404, "{}", missing.1);

        handle.shutdown().await;
    }

    #[tokio::test]
    async fn proxy_test_routes_verify_saved_and_draft_proxies() {
        use std::io::{Read, Write};
        use std::net::{Ipv4Addr, SocketAddr, TcpListener};

        // Loopback HTTP proxy responder that requires Basic auth and rejects
        // requests with HTTP 407 so tests never rely on external internet.
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let proxy_port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf);
                let _ = s.write_all(
                    b"HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm=\"test\"\r\nContent-Length: 0\r\n\r\n",
                );
            }
        });

        let (handle, token, _dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");

        // 1. Create a saved credentialed proxy pointing at the 407 responder.
        let created = send(
            addr,
            "POST",
            "/proxies",
            &auth,
            Some(&serde_json::json!({
                "name": "joefortune",
                "kind": "http",
                "host": "127.0.0.1",
                "port": proxy_port,
                "username": "alice",
                "password": "wrong"
            })),
        )
        .await;
        assert_eq!(created.0, 201, "{}", created.1);
        let proxy_id = serde_json::from_str::<serde_json::Value>(&created.1).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 2. POST /proxies/{id}/test must detect the 407 auth rejection, not report TCP-only OK.
        let tested = send(
            addr,
            "POST",
            &format!("/proxies/{proxy_id}/test"),
            &auth,
            None,
        )
        .await;
        assert_eq!(tested.0, 200, "{}", tested.1);
        let report: serde_json::Value = serde_json::from_str(&tested.1).unwrap();
        assert_eq!(report["ok"], false);
        assert_eq!(report["stage"], "auth");
        assert_eq!(report["tcp_ok"], true);
        assert_eq!(report["tunnel_ok"], false);
        assert_eq!(report["auth_used"], true);
        assert!(
            report["message"].as_str().unwrap().contains("407"),
            "expected 407 diagnosis, got: {report}"
        );

        // 3. POST /proxies/{id}/test with draft body & preserve_credentials keeps stored auth.
        let tested_draft_saved = send(
            addr,
            "POST",
            &format!("/proxies/{proxy_id}/test"),
            &auth,
            Some(&serde_json::json!({
                "name": "joefortune",
                "kind": "http",
                "host": "127.0.0.1",
                "port": proxy_port,
                "preserve_credentials": true
            })),
        )
        .await;
        assert_eq!(tested_draft_saved.0, 200, "{}", tested_draft_saved.1);
        let draft_saved_report: serde_json::Value =
            serde_json::from_str(&tested_draft_saved.1).unwrap();
        assert_eq!(draft_saved_report["stage"], "auth");
        assert_eq!(draft_saved_report["auth_used"], true);

        // 4. POST /proxies/test probes an unsaved draft without storing it.
        let tested_unsaved = send(
            addr,
            "POST",
            "/proxies/test",
            &auth,
            Some(&serde_json::json!({
                "name": "unsaved",
                "kind": "http",
                "host": "127.0.0.1",
                "port": proxy_port
            })),
        )
        .await;
        assert_eq!(tested_unsaved.0, 200, "{}", tested_unsaved.1);
        let unsaved_report: serde_json::Value = serde_json::from_str(&tested_unsaved.1).unwrap();
        assert_eq!(unsaved_report["ok"], false);
        assert_eq!(unsaved_report["stage"], "auth");
        assert_eq!(unsaved_report["auth_used"], false);

        handle.shutdown().await;
    }
}
