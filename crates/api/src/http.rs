//! The HTTP front end.
//!
//! # Two admission layers, and why
//!
//! There are two routers, and the split between them is the whole security
//! design of this file:
//!
//! * [`api`] is admitted by [`admit`], which requires the `Host` check *and* the
//!   bearer token. Every route that does anything is in it.
//! * [`panel`] is admitted by [`admit_host_only`], which requires the `Host`
//!   check alone. It contains exactly one route, and that route serves the
//!   control panel with the token already in its body - a panel that demanded
//!   the token before it could render is a panel nobody opens.
//!
//! The `Host` check is not relaxed for the panel. It is the check that rejects a
//! rebound `evil.com`, so a page that cannot pass it never reaches the document
//! that carries the token. `panicking` in the sense that matters: the exemption
//! is one route, visible in the router below, not a flag someone can set.
//!
//! The MCP server has no equivalent exemption, because it has no equivalent
//! problem - see `mcp.rs`.

use crate::agent::{AgentConfigInput, AgentError, AgentRunner, TaskId, TaskSpec};
use crate::auth::Auth;
use crate::launch::{LaunchError, Launcher};
use crate::service::{ApiError, IdentityInput, PersonaInput, ProfileSpec, ProxyInput, Service};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use hollow_core::cookie::MAX_COOKIE_FILE_BYTES;
use hollow_core::{IdentityId, PersonaId, ProfileId, ProxyId, Skin};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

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
}

pub fn router(
    service: Arc<Service>,
    auth: Arc<Auth>,
    launcher: Arc<Launcher>,
    agents: Arc<AgentRunner>,
) -> Router {
    let state = AppState {
        service,
        auth,
        launcher,
        agents,
    };
    // Annotated so the middleware layer can see which state it will extract
    // from; inference cannot work backwards through `with_state`.
    let api = Router::<AppState>::new()
        .route("/healthz", get(healthz))
        .route("/proxies", get(list_proxies).post(create_proxy))
        .route(
            "/proxies/{id}",
            get(get_proxy).put(update_proxy).delete(delete_proxy),
        )
        .route("/identities", get(list_identities).post(create_identity))
        .route(
            "/identities/{id}",
            get(get_identity)
                .put(update_identity)
                .delete(delete_identity),
        )
        .route("/personas", get(list_personas).post(create_persona))
        .route(
            "/personas/{id}",
            get(get_persona).put(update_persona).delete(delete_persona),
        )
        .route("/profiles", get(list_profiles).post(create_profile))
        .route(
            "/profiles/{id}",
            get(get_profile)
                .patch(update_profile)
                .delete(delete_profile),
        )
        .route("/appearance", get(get_appearance).put(put_appearance))
        .route("/running", get(list_running))
        .route("/profiles/{id}/launch", post(launch_profile))
        .route("/profiles/{id}/stop", post(stop_profile))
        .route("/profiles/{id}/fingerprint", post(fingerprint_profile))
        .route(
            "/profiles/{id}/cookies",
            get(list_cookies).delete(clear_cookies),
        )
        .route("/profiles/{id}/cookies/import", post(import_cookies))
        .route("/profiles/{id}/cookies/delete", post(delete_cookie))
        .route("/profiles/{id}/cookies/export", get(export_cookies))
        .route("/profiles/{id}/export", post(export_profile_archive))
        .route("/archives/inspect", post(inspect_archive))
        .route("/archives/import", post(import_archive))
        .route("/profiles/{id}/task", post(start_task))
        .route("/tasks", get(list_tasks))
        .route("/tasks/{id}", get(get_task))
        .route("/tasks/{id}/cancel", post(cancel_task))
        .route("/agent/config", get(get_agent_config).put(put_agent_config))
        // `from_fn` cannot extract `State`; `from_fn_with_state` is the variant
        // that can. The layer is the only place a request is admitted, so this
        // is also the only place a future route could bypass it.
        .layer(axum::middleware::from_fn_with_state(state.clone(), admit));

    // The one route that runs without a token. See the module docs.
    let panel = Router::<AppState>::new()
        .route("/", get(panel_document))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            admit_host_only,
        ));

    api.merge(panel).with_state(state)
}

/// Rejects anything that is not a loopback request carrying the token.
async fn admit(
    State(state): State<AppState>,
    headers: HeaderMap,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    if let Err(e) = state.auth.authorize_headers(&headers) {
        // The reason is logged, never returned: telling a prober *why* it was
        // rejected only helps it try the next thing.
        tracing::warn!(error = %e, "rejected an API request");
        return (StatusCode::FORBIDDEN, "forbidden").into_response();
    }
    next.run(req).await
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

/// Serves the control panel with the token in its body.
async fn panel_document(State(state): State<AppState>) -> Response {
    let skin = state.service.get_skin().await;
    match crate::panel::render(&skin, state.auth.token()) {
        Some(body) => crate::panel::into_response(body),
        None => crate::panel::error_response(),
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
    match parse_proxy_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.service.update_proxy(&id, input).await {
            Ok(v) => Json(v).into_response(),
            Err(e) => e.into_response(),
        },
    }
}

async fn delete_proxy(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match parse_proxy_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.service.delete_proxy(&id).await {
            Ok(()) => StatusCode::NO_CONTENT.into_response(),
            Err(e) => e.into_response(),
        },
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

async fn list_personas(State(s): State<AppState>) -> Response {
    match s.service.list_personas().await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn get_persona(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match parse_persona_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.service.get_persona(&id).await {
            Ok(v) => Json(v).into_response(),
            Err(e) => e.into_response(),
        },
    }
}

async fn create_persona(State(s): State<AppState>, Json(input): Json<PersonaInput>) -> Response {
    match s.service.create_persona(input).await {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn update_persona(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<PersonaInput>,
) -> Response {
    match parse_persona_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.service.update_persona(&id, input).await {
            Ok(v) => Json(v).into_response(),
            Err(e) => e.into_response(),
        },
    }
}

async fn delete_persona(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match parse_persona_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.service.delete_persona(&id).await {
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

/// Applies a specification to an existing profile.
///
/// `name` is required. `settings` is atomic - send it to replace, send `{}` to
/// reset to the defaults. `color` and `geometry` are merged (omit = leave).
/// Attachment ids use three-state merge: omit = leave, `null` = clear, id =
/// attach. See [`Service::update_profile`].
async fn update_profile(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(spec): Json<ProfileSpec>,
) -> Response {
    match parse_id(&id) {
        Err(e) => e.into_response(),
        Ok(id) => match s.service.update_profile(&id, spec).await {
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
        },
    }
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
            // The browser is up: drain staged cookie imports (an import made
            // while the profile was stopped) before responding, so the jar is
            // ready when the caller gets its launch answer.
            crate::cookies::apply_staged(&s.service, &s.launcher, &id).await;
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
    (status, Json(serde_json::json!({ "error": e.to_string() }))).into_response()
}

/// Maps a launch failure onto a status code.
///
/// The distinction that matters is 409 for "already running" and 501 for "no
/// vendored engine": one is a conflict the caller resolves by stopping the
/// browser, the other is a setup step only the operator can do, and reporting
/// both as 500 would send the caller looking at logs.
fn launch_error_response(e: &LaunchError) -> Response {
    let status = match e {
        LaunchError::AlreadyRunning => StatusCode::CONFLICT,
        LaunchError::NoSuchProfile => StatusCode::NOT_FOUND,
        LaunchError::NoVendoredEngine => StatusCode::NOT_IMPLEMENTED,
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

async fn get_agent_config(State(s): State<AppState>) -> Response {
    Json(s.agents.config()).into_response()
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
        AgentError::TaskAlreadyRunning(_) => StatusCode::CONFLICT,
        AgentError::ConfigStore(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, Json(serde_json::json!({ "error": e.to_string() }))).into_response()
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

fn parse_persona_id(s: &str) -> Result<PersonaId, ApiError> {
    uuid::Uuid::parse_str(s)
        .map(PersonaId::from_uuid)
        .map_err(|_| ApiError::BadRequest(format!("{s:?} is not a persona id")))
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
    /// Held so a test can read and write through the same service the routes
    /// use, rather than reaching into the store behind the server's back.
    service: Arc<Service>,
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
    let app = router(service.clone(), auth, launcher, agents);

    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = rx.await;
            })
            .await;
    });

    Ok(ServerHandle {
        local_addr,
        service: service.clone(),
        shutdown: tx,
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
        assert_eq!(get(handle.local_addr(), &[], "/proxies").await.0, 403);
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

    /// A rejection says "forbidden" and nothing else. Naming which check failed
    /// would hand a prober a map of what to try next.
    #[tokio::test]
    async fn a_rejection_says_nothing_about_why() {
        let (handle, _, _dir) = boot().await;

        let no_token = get(handle.local_addr(), &[], "/proxies").await;
        assert_eq!(no_token.0, 403);
        assert_eq!(no_token.1, "forbidden");

        let bad_token = get(
            handle.local_addr(),
            &[("authorization", "Bearer nope")],
            "/proxies",
        )
        .await;
        assert_eq!(bad_token.0, 403);
        assert_eq!(bad_token.1, "forbidden");
        assert!(!bad_token.1.contains("token"));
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

    /// `name` is required on both verbs. A patch without one is not a patch, it
    /// is a request to rename a profile to nothing.
    #[tokio::test]
    async fn a_patch_without_a_name_is_a_400() {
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
        // A body that is valid JSON but missing a required field is
        // unprocessable rather than malformed, so the framework answers 422.
        // Either way it is a client error, and either way it has to say which
        // field was wrong.
        assert!(status == 400 || status == 422, "got {status}: {body}");
        assert!(
            body.contains("name"),
            "the error does not name the field: {body}"
        );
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
    async fn only_the_panel_is_reachable_without_a_token() {
        let (handle, _, _dir) = boot().await;
        for path in ["/healthz", "/proxies", "/profiles", "/appearance"] {
            let res = get(handle.local_addr(), &[], path).await;
            assert_eq!(res.0, 403, "{path} was reachable unauthenticated");
        }
        handle.shutdown().await;
    }

    // ---- the control panel ----

    /// The panel is the one thing a user can open without a credential, so it
    /// has to work; everything else has to stay shut.
    #[tokio::test]
    async fn the_panel_is_served_without_a_token() {
        let (handle, token, _dir) = boot().await;
        let res = get(handle.local_addr(), &[], "/").await;
        assert_eq!(res.0, 200);
        assert!(res.1.contains(&format!("const TOKEN = \"{token}\";")));
        assert!(res.1.contains("<!doctype html>"));
        handle.shutdown().await;
    }

    /// The exemption is for the token, never for the `Host` check. This is the
    /// test that would fail if someone "simplified" the panel onto a route with
    /// no middleware at all: a rebound page would get the token in the body.
    #[tokio::test]
    async fn the_panel_refuses_a_rebound_host() {
        let (handle, _, _dir) = boot().await;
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
            assert!(!res.1.contains("const TOKEN"), "{host} received the token");
        }
        handle.shutdown().await;
    }

    /// The token is in the panel's body and nowhere else. If a second response
    /// ever carried it, the same-origin argument that justifies the panel stops
    /// being a single-origin argument.
    #[tokio::test]
    async fn the_token_appears_in_exactly_one_response() {
        let (handle, token, _dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");

        let panel = get(addr, &[], "/").await;
        assert!(panel.1.contains(&token), "the panel should carry it");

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
        assert!(panel.1.contains("--bg:#16161a"));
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
        assert_eq!(res.0, 403);
        handle.shutdown().await;
    }

    /// A skin field nothing renders is refused rather than stored and dropped.
    #[tokio::test]
    async fn an_unknown_skin_field_is_a_422() {
        let (handle, token, _dir) = boot().await;
        let res = send(
            handle.local_addr(),
            "PUT",
            "/appearance",
            &format!("Bearer {token}"),
            Some(&serde_json::json!({"accent": "moss", "colour": "#fff"})),
        )
        .await;
        assert!(
            res.0 == 400 || res.0 == 422,
            "expected a client error, got {}: {}",
            res.0,
            res.1
        );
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
            assert_eq!(status, 403, "{path} was reachable without a token");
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
        assert_eq!(err["error"], "no_vendored_engine");
        // The message has to be usable, not a bare code.
        assert!(err["message"].as_str().unwrap().contains("137"));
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
        assert_eq!(status, 403);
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
            assert_eq!(status, 403, "{method} {path} was reachable without a token");
        }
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
        let manifest = hollow_profile::Manifest::new(profile, None, None);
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
            assert_eq!(status, 403, "{method} {path} reachable without a token");
        }
        handle.shutdown().await;
    }
}

#[cfg(test)]
mod delete_profile_tests {
    // Named explicitly rather than globbed: `super::*` also brings axum's `get`
    // routing helper, which collides with the test client of the same name.
    use super::tests::{boot_full, get, send};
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
}
