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

pub mod idempotency;

use crate::agent::{
    AgentConfigInput, AgentError, AgentRunner, NudgeTaskRequest, ResumeTaskRequest, TaskId,
    TaskSpec, YieldTaskRequest,
};
use crate::auth::Auth;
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
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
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
    /// Optional zero-knowledge client-side encrypted Cloud Vault coordinator.
    cloud_sync: Arc<crate::cloud_sync::CloudSyncCoordinator>,
    /// Blind-handle encrypted autofill coordinator (cards, personal presets, entities, docs).
    autofill: Arc<crate::autofill::AutofillCoordinator>,
    /// Runtime HTTPS tunnel coordinator for remote iOS/iPadOS companion access.
    tunnel: Arc<crate::tunnel::TunnelCoordinator>,
    /// Persistent node identity & role metadata (`node.json`).
    node_meta: Arc<std::sync::Mutex<crate::node::NodeMetadata>>,
    /// Hollow Carry workspace snapshot & idempotent offline action queue coordinator.
    companion_sync: Arc<crate::companion_sync::CompanionSyncCoordinator>,
    /// Persistent HTTP `Idempotency-Key` replay cache for offline companion replays.
    idempotency: idempotency::IdempotencyStore,
}

pub fn router(
    service: Arc<Service>,
    auth: Arc<Auth>,
    launcher: Arc<Launcher>,
    agents: Arc<AgentRunner>,
) -> Router {
    let schedules = Arc::new(crate::schedule::ScheduleCoordinator::new(
        service.clone(),
        agents.harness().clone(),
    ));
    let local_port = auth
        .allowed_hosts()
        .first()
        .and_then(|h| h.rsplit_once(':'))
        .and_then(|(_, p)| p.parse::<u16>().ok())
        .unwrap_or(8787);
    let tunnel = Arc::new(crate::tunnel::TunnelCoordinator::new(
        local_port,
        auth.clone(),
    ));
    let node_meta = Arc::new(std::sync::Mutex::new(
        crate::node::NodeMetadata::load_or_init(
            launcher.data_root(),
            crate::node::NodeRole::Desktop,
        ),
    ));
    let companion_sync = crate::companion_sync::CompanionSyncCoordinator::new(launcher.data_root());
    router_with_schedules(
        service,
        auth,
        launcher,
        agents,
        schedules,
        tunnel,
        node_meta,
        companion_sync,
    )
}

#[allow(clippy::too_many_arguments)]
fn router_with_schedules(
    service: Arc<Service>,
    auth: Arc<Auth>,
    launcher: Arc<Launcher>,
    agents: Arc<AgentRunner>,
    schedule_coordinator: Arc<crate::schedule::ScheduleCoordinator>,
    tunnel: Arc<crate::tunnel::TunnelCoordinator>,
    node_meta: Arc<std::sync::Mutex<crate::node::NodeMetadata>>,
    companion_sync: Arc<crate::companion_sync::CompanionSyncCoordinator>,
) -> Router {
    let cloud_sync = agents.cloud_sync().clone();
    let autofill = agents.autofill().clone();
    let idempotency = idempotency::IdempotencyStore::new(launcher.data_root());
    let state = AppState {
        rate_windows: Arc::new(std::sync::Mutex::new(HashMap::new())),
        service,
        auth,
        launcher,
        agents,
        schedule_coordinator,
        cloud_sync,
        autofill,
        tunnel,
        node_meta,
        companion_sync,
        idempotency,
    };
    // Annotated so the middleware layer can see which state it will extract
    // from; inference cannot work backwards through `with_state`.
    let api = Router::<AppState>::new()
        .route("/healthz", get(healthz))
        .route("/node/info", get(get_node_info).put(put_node_info))
        .route("/node/wake", post(post_node_wake))
        .route("/panel/bootstrap", post(panel_bootstrap))
        .route("/companion/pair", post(pair_companion_device))
        .route("/companion/snapshot", get(get_companion_snapshot))
        .route("/companion/queue/drain", post(drain_companion_queue))
        .route(
            "/diagnostics/coherence/evaluate",
            post(evaluate_stateless_coherence_http),
        )
        .route("/diagnostics/proxy/probe", post(test_proxy_draft))
        .route("/tunnel/status", get(get_tunnel_status))
        .route("/tunnel/start", post(start_tunnel))
        .route("/tunnel/stop", post(stop_tunnel))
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
            "/vault/secrets/template.csv",
            get(download_vault_secrets_template_csv),
        )
        .route(
            "/vault/secrets/import-csv",
            post(import_vault_secrets_csv_http),
        )
        .route(
            "/vault/secrets/{id}",
            get(get_vault_secret)
                .put(update_vault_secret)
                .delete(delete_vault_secret),
        )
        .route(
            "/autofill/presets",
            get(list_autofill_presets).post(create_autofill_preset),
        )
        .route(
            "/autofill/presets/template.csv",
            get(download_autofill_presets_template_csv),
        )
        .route(
            "/autofill/presets/import-csv",
            post(import_autofill_presets_csv_http),
        )
        .route(
            "/autofill/presets/{id}",
            get(get_autofill_preset)
                .put(update_autofill_preset)
                .delete(delete_autofill_preset),
        )
        .route("/autofill/approvals", get(list_autofill_approvals))
        .route(
            "/autofill/approvals/request",
            post(request_autofill_approval),
        )
        .route(
            "/autofill/approvals/{id}/approve",
            post(approve_autofill_request),
        )
        .route(
            "/autofill/approvals/{id}/reject",
            post(reject_autofill_request),
        )
        .route("/autofill/receipts", get(list_autofill_receipts))
        .route(
            "/autofill/transactions",
            get(list_card_transactions_http).post(record_card_transaction_http),
        )
        .route(
            "/autofill/presets/{id}/velocity",
            get(get_card_velocity_http),
        )
        .route(
            "/autofill/presets/{id}/reset-cooldown",
            post(reset_card_cooldown_http),
        )
        .route(
            "/cards/transactions",
            get(list_card_transactions_http).post(record_card_transaction_http),
        )
        .route("/cards/{id}/velocity", get(get_card_velocity_http))
        .route("/cards/{id}/reset-cooldown", post(reset_card_cooldown_http))
        .route("/proxies", get(list_proxies).post(create_proxy))
        .route("/proxies/test", post(test_proxy_draft))
        .route("/proxies/probes", get(list_proxy_probes))
        .route(
            "/proxies/{id}",
            get(get_proxy).put(update_proxy).delete(delete_proxy),
        )
        .route("/proxies/{id}/test", post(test_proxy_saved))
        .route("/cookies/inspect", post(inspect_cookie_jar_http))
        .route("/identities", get(list_identities).post(create_identity))
        .route(
            "/identities/{id}",
            get(get_identity)
                .put(update_identity)
                .delete(delete_identity),
        )
        .route("/profiles", get(list_profiles).post(create_profile))
        .route("/profiles/import-sheet", post(import_profile_sheet))
        .route("/team", get(get_team).put(put_team))
        .route("/team/audit", get(get_launch_audit))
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
        .route("/profiles/{id}/open-window", post(open_profile_window))
        .route("/profiles/{id}/tabs", get(list_profile_tabs))
        .route("/profiles/{id}/viewport/frame", get(profile_viewport_frame))
        .route(
            "/profiles/{id}/trust",
            get(list_profile_trust).delete(reset_profile_trust),
        )
        .route(
            "/profiles/{id}/sidepanel-presence",
            post(post_sidepanel_presence),
        )
        .route("/profiles/{id}/fingerprint", post(fingerprint_profile))
        .route(
            "/profiles/{id}/coherence",
            get(coherence_profile).post(coherence_profile),
        )
        .route(
            "/profiles/{id}/coherence/history",
            get(coherence_history_profile),
        )
        .route("/profiles/{id}/coherence/fix", post(fix_coherence_profile))
        .route(
            "/profiles/{id}/coherence/receipt",
            get(coherence_receipt_profile),
        )
        .route(
            "/profiles/{id}/fingerprint-lab",
            get(fingerprint_lab_profile),
        )
        .route("/profiles/{id}/handoff", post(export_profile_handoff))
        .route("/profiles/{id}/lifecycle", post(set_profile_lifecycle_http))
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
        // Zero-Knowledge Encrypted Cloud Sync & Dedicated Vault
        .route("/cloud-sync/status", get(get_cloud_sync_status))
        .route("/cloud-sync/generate-key", post(generate_cloud_sync_key))
        .route(
            "/cloud-sync/config",
            put(put_cloud_sync_config).delete(delete_cloud_sync_config),
        )
        .route("/cloud-sync/push", post(push_cloud_sync))
        .route("/cloud-sync/pull", post(pull_cloud_sync))
        .route("/cloud-sync/leases", get(list_cloud_sync_leases))
        .route(
            "/cloud-sync/leases/{profile_id}",
            delete(release_cloud_sync_lease),
        )
        .route("/cloud-sync/mailbox/enqueue", post(enqueue_cloud_mailbox))
        .route("/cloud-sync/mailbox/drain", post(drain_cloud_mailbox))
        .route(
            "/cloud-sync/mailbox/receipts/{action_id}",
            get(get_cloud_mailbox_receipt),
        )
        // Tier 1: Stateful imperative browser sessions
        .route("/profiles/{id}/sessions", post(open_session))
        .route("/sessions", get(list_sessions))
        .route("/sessions/{sid}", get(get_session).delete(close_session))
        .route("/sessions/{sid}/observe", post(session_observe))
        .route("/sessions/{sid}/act", post(session_act))
        .route("/sessions/{sid}/journal", get(session_journal_http))
        .route(
            "/sessions/{sid}/rotate-lease",
            post(session_rotate_lease_http),
        )
        .route("/sessions/{sid}/tabs", get(session_tabs))
        .route("/sessions/{sid}/downloads", get(session_downloads_http))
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
        .route(
            "/playbooks/{id}/propose-heal",
            post(propose_playbook_heal_http),
        )
        .route("/playbooks/{id}/heals", delete(discard_playbook_heals))
        .route(
            "/profiles/{id}/playbooks/{pid}/run",
            post(run_playbook_http),
        )
        .route(
            "/profiles/{id}/playbooks/record",
            post(record_profile_playbook),
        )
        // Tier 3: Durable autonomous sagas + SSE + Human Gate + Fleet Batches + Mirrored Focus + Memory Cloud
        .route("/profiles/{id}/agent-mirror", get(get_profile_agent_mirror))
        .route(
            "/profiles/{id}/agent-notes",
            get(get_profile_agent_notes_http).put(put_profile_agent_notes_http),
        )
        .route("/profiles/{id}/task", post(start_task))
        .route("/profiles/{id}/tasks", post(start_task))
        .route("/tasks", get(list_tasks))
        .route("/tasks/{id}", get(get_task))
        .route("/tasks/{id}/cancel", post(cancel_task))
        .route("/tasks/{id}/yield", post(yield_task))
        .route("/tasks/{id}/nudge", post(nudge_task))
        .route("/tasks/{id}/resume", post(resume_task))
        .route("/tasks/{id}/pause", post(pause_task))
        .route("/tasks/{id}/takeover", post(takeover_task))
        .route("/tasks/{id}/handback", post(handback_task))
        .route("/tasks/{id}/message", post(message_task))
        .route("/tasks/{id}/pin", post(pin_element_task_http))
        .route(
            "/tasks/{id}/compile-playbook",
            post(compile_task_playbook_http),
        )
        .route("/tasks/{id}/extend", post(extend_task))
        .route("/tasks/{id}/approve", post(approve_task))
        .route("/tasks/{id}/auto-approve", post(auto_approve_task))
        .route("/tasks/{id}/max-steps", post(set_task_max_steps))
        .route("/tasks/{id}/skip", post(skip_task))
        .route("/tasks/{id}/continue", post(continue_task_run))
        .route("/tasks/{id}/prompt", get(task_prompt))
        .route("/tasks/{id}/artifacts/{name}", get(task_artifact))
        .route(
            "/tasks/{id}/events",
            get(stream_task_events).post(stream_task_events),
        )
        .route(
            "/agent/events",
            get(stream_all_agent_events).post(stream_all_agent_events),
        )
        .route("/agent/activity", get(list_activity))
        .route("/agent/models", get(list_provider_models))
        .route("/agent/providers/detect", get(detect_providers))
        .route("/batches", get(list_batches).post(start_batch))
        .route("/batches/{id}", get(get_batch))
        .route("/batches/{id}/cancel", post(cancel_batch))
        .route("/batches/{id}/export", get(export_batch_http))
        .route("/batches/{id}/events", get(stream_batch_events))
        .route("/agent/config", get(get_agent_config).put(put_agent_config))
        .route("/agent/config/health", get(get_agent_config_health))
        .route("/harnesses/status", get(get_harness_status_http))
        .route("/harnesses/install", post(install_harness_http))
        .route("/harnesses/grok/auth", get(get_grok_auth_http))
        .route("/harnesses/grok/login", post(start_grok_login_http))
        .route("/harnesses/grok/logout", post(logout_grok_http))
        .route("/agent/schedules", get(list_schedules))
        .route("/agent/schedules", post(upsert_schedule))
        .route("/agent/schedules/{id}", get(get_schedule))
        .route(
            "/agent/schedules/{id}/active",
            put(set_schedule_active).post(set_schedule_active),
        )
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
        .route("/panel/exchange", post(panel_exchange))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            admit_host_only,
        ));

    api.merge(panel).with_state(state)
}

/// Rejects anything that is not a loopback request carrying the root token,
/// a panel session token, or an authorized `hlw_tok_...` scoped token.
async fn admit(
    State(state): State<AppState>,
    headers: HeaderMap,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    if let Some(internal) = req
        .extensions()
        .get::<crate::mailbox_worker::MailboxInternalPrincipal>()
        .cloned()
    {
        let rec = internal.0;
        if !check_rate_limit(&state.rate_windows, &rec.id, rec.rate_limit_per_min) {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(serde_json::json!({ "error": "scoped token rate limit exceeded" })),
            )
                .into_response();
        }
        if authorize_scoped_request(&rec, req.method(), req.uri().path(), &state.agents).await {
            let principal = format!("tok:{}", rec.id);
            return state.idempotency.execute(&principal, req, next).await;
        }
        return (StatusCode::FORBIDDEN, "forbidden").into_response();
    }

    match state.auth.authorize_headers(&headers) {
        Ok(()) => state.idempotency.execute("root", req, next).await,
        Err(e) => {
            if let Ok(Some(scoped_raw)) = state.auth.presented_scoped_bearer(&headers) {
                if let Ok(Some(rec)) = state.service.verify_scoped_token(scoped_raw).await {
                    if !check_rate_limit(&state.rate_windows, &rec.id, rec.rate_limit_per_min) {
                        return (
                            StatusCode::TOO_MANY_REQUESTS,
                            Json(
                                serde_json::json!({ "error": "scoped token rate limit exceeded" }),
                            ),
                        )
                            .into_response();
                    }
                    if authorize_scoped_request(&rec, req.method(), req.uri().path(), &state.agents)
                        .await
                    {
                        let principal = format!("tok:{}", rec.id);
                        return state.idempotency.execute(&principal, req, next).await;
                    }
                    tracing::warn!(
                        token_id = %rec.id,
                        method = %req.method(),
                        path = %req.uri().path(),
                        "scoped token lacked capability or profile ACL for request"
                    );
                    return (StatusCode::FORBIDDEN, "forbidden").into_response();
                }
            }
            tracing::warn!(error = %e, "rejected an API request");
            (StatusCode::FORBIDDEN, "forbidden").into_response()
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

    // Scoped tokens can NEVER mint/revoke tokens, pair new devices, control the HTTPS tunnel, unlock panel bootstrap, or reconfigure E2EE Cloud Vault.
    if path.starts_with("/auth/")
        || path.starts_with("/panel/")
        || path == "/companion/pair"
        || path.starts_with("/tunnel/")
        || path == "/tunnel"
    {
        return false;
    }
    if path == "/companion/snapshot" {
        return is_read && caps.observe;
    }
    if path == "/companion/queue/drain" {
        return *method == Method::POST && caps.observe;
    }
    if path == "/node/info" {
        return is_read && caps.observe;
    }
    if path == "/node/wake" {
        return *method == Method::POST && caps.session_act;
    }
    if path.starts_with("/companion/") || path.starts_with("/node/") {
        return false;
    }
    if path == "/diagnostics/coherence/evaluate" {
        return *method == Method::POST && (caps.fingerprint || caps.observe);
    }
    if path == "/diagnostics/proxy/probe" {
        return *method == Method::POST
            && rec.allowed_profiles.is_empty()
            && (caps.manage_proxies || caps.fingerprint);
    }
    if path.starts_with("/cloud-sync/") {
        if is_read && path.starts_with("/cloud-sync/mailbox/receipts/") {
            return caps.observe || caps.run_tasks || caps.manage_profiles;
        }
        return is_read
            && path == "/cloud-sync/status"
            && rec.allowed_profiles.is_empty()
            && caps.observe;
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
        ["vault", "secrets"] if is_read => {
            !rec.name.starts_with("ios-companion:") && (caps.observe || caps.manage_vault)
        }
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
        ["autofill", "presets"] | ["autofill", "presets", _] => {
            // Scoped clients (e.g. paired iPhone) may read blind summaries only;
            // creating, editing, or deleting encrypted cards/presets requires root desktop token.
            is_read && !restricted && caps.observe
        }
        ["autofill", "approvals"]
        | ["autofill", "receipts"]
        | ["autofill", "transactions"]
        | ["autofill", "presets", _, "velocity"]
        | ["cards", "transactions"]
        | ["cards", _, "velocity"] => {
            if is_read {
                caps.observe
            } else {
                (*method == Method::POST)
                    && (segs.as_slice() == ["autofill", "transactions"]
                        || segs.as_slice() == ["cards", "transactions"])
                    && (caps.session_act || caps.run_tasks || caps.manage_vault)
            }
        }
        ["autofill", "presets", _, "reset-cooldown"] | ["cards", _, "reset-cooldown"] => {
            !restricted && *method == Method::POST && (caps.manage_vault || caps.manage_profiles)
        }
        ["autofill", "approvals", "request"] => {
            *method == Method::POST && caps.session_act && !rec.name.starts_with("ios-companion:")
        }
        ["autofill", "approvals", _, "approve"] | ["autofill", "approvals", _, "reject"] => {
            *method == Method::POST && caps.run_tasks
        }
        ["autofill", ..] => false,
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
        ["archives", "inspect"] | ["archives", "import"] => {
            !restricted && *method == Method::POST && caps.manage_profiles
        }
        ["cookies", "inspect"] => caps.manage_cookies || caps.observe,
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
        ["mcp", "tools"] | ["mcp", "clients"] => !restricted && is_read && caps.observe,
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
        ["profiles", "import-sheet"] => {
            !restricted && *method == Method::POST && caps.manage_profiles
        }
        ["team"] | ["team", "audit"] => {
            if restricted {
                return false;
            }
            if is_read {
                caps.observe || caps.manage_profiles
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
                ["route"] | ["tabs"] => caps.observe,
                ["viewport", "frame"] => is_read && caps.observe,
                ["agent-mirror"] => *method == Method::GET && caps.observe,
                ["agent-notes"] => {
                    if is_read {
                        caps.observe || caps.run_tasks
                    } else {
                        caps.manage_profiles || caps.run_tasks
                    }
                }
                ["trust"] => {
                    if is_read {
                        caps.observe || caps.run_tasks
                    } else {
                        caps.manage_profiles || caps.run_tasks
                    }
                }
                ["sidepanel-presence"] => caps.observe || caps.run_tasks,
                ["launch"] | ["stop"] | ["open-window"] => {
                    caps.session_act || caps.run_tasks || caps.run_playbooks
                }
                ["fingerprint"] => caps.fingerprint,
                ["coherence"] | ["coherence", "history"] | ["coherence", "receipt"] => {
                    caps.fingerprint || caps.observe
                }
                ["fingerprint-lab"] => caps.fingerprint || caps.observe,
                ["coherence", "fix"] => caps.manage_profiles || caps.fingerprint,
                ["lifecycle"] => caps.manage_profiles,
                ["cookies", "purge-waf"] => {
                    caps.manage_cookies || caps.fingerprint || caps.manage_profiles
                }
                ["cookies", ..] => caps.manage_cookies,
                ["export"] | ["handoff"] => caps.manage_profiles,
                ["sessions"] => caps.observe || caps.session_act,
                ["task"] | ["tasks"] => caps.run_tasks,
                ["playbooks", "record"] => caps.run_playbooks,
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
                ["observe"] | ["tabs"] | ["downloads"] => caps.observe,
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
        ["agent", "recipes"] | ["agent", "recipes", _] => {
            (is_read && caps.observe) || (!restricted && caps.run_tasks)
        }
        ["agent", "activity"] | ["agent", "models"] | ["agent", "providers", "detect"] => {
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
        ["agent", "events"] => {
            !restricted && (is_read || *method == Method::POST) && (caps.observe || caps.run_tasks)
        }
        ["harnesses", "status"] => !restricted && is_read && caps.observe,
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

async fn list_mcp_tools() -> Response {
    let tools: Vec<serde_json::Value> = crate::mcp::Toolset::tool_catalog()
        .into_iter()
        .map(|(name, description)| serde_json::json!({ "name": name, "description": description }))
        .collect();
    Json(serde_json::json!({ "count": tools.len(), "tools": tools })).into_response()
}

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

async fn list_proxy_probes(State(s): State<AppState>) -> Response {
    match s.service.list_proxy_probes().await {
        Ok(map) => Json(map).into_response(),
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
    "engine",
    "tags",
    "folder",
];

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

/// Applies a partial specification to an existing profile.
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
                s.launcher
                    .push_copilot_to_profile(
                        &id,
                        &serde_json::json!({
                            "type": "presence",
                            "presence": v.settings.agent_presence.as_str(),
                        }),
                    )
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
fn operator_header(headers: &HeaderMap) -> Option<String> {
    headers
        .get("x-hollow-operator")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

async fn import_profile_sheet(
    State(s): State<AppState>,
    Json(body): Json<crate::fleet::SheetBody>,
) -> Response {
    match crate::fleet::import_sheet(&s.service, &body.csv).await {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn get_team(State(s): State<AppState>) -> Response {
    match crate::team::load(s.launcher.data_root()) {
        Ok(team) => (StatusCode::OK, Json(team.unwrap_or_default())).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn put_team(State(s): State<AppState>, Json(body): Json<crate::team::TeamFile>) -> Response {
    match crate::team::save(s.launcher.data_root(), &body) {
        Ok(()) => (StatusCode::OK, Json(body)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn get_launch_audit(State(s): State<AppState>) -> Response {
    match crate::team::recent_launches(s.launcher.data_root(), 200) {
        Ok(rows) => (StatusCode::OK, Json(rows)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn fingerprint_lab_profile(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    let profile = match s.service.get_profile(&id).await {
        Ok(p) => p,
        Err(e) => return e.into_response(),
    };
    let identity = match profile.identity_id {
        Some(iid) => match s.service.get_identity(&iid).await {
            Ok(i) => Some(i),
            Err(e) => return e.into_response(),
        },
        None => None,
    };
    let country = match s.service.profile_proxy(&id).await {
        Ok(proxy) => proxy.and_then(|p| p.expected_country),
        Err(e) => return e.into_response(),
    };
    let lab = crate::fleet::fingerprint_lab(&profile, identity.as_ref(), country.as_deref());
    (StatusCode::OK, Json(lab)).into_response()
}

async fn coherence_receipt_profile(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    let profile = match s.service.get_profile(&id).await {
        Ok(p) => p,
        Err(e) => return e.into_response(),
    };
    let report = match crate::fingerprint::audit_coherence_with_options(
        &s.service,
        &s.launcher,
        &id,
        crate::fingerprint::CoherenceAuditOptions {
            include_amiunique: false,
            card_preset_id: None,
        },
    )
    .await
    {
        Ok(report) => report,
        Err(e) => return e.into_response(),
    };
    let findings: Vec<String> = report
        .audit_findings
        .iter()
        .take(12)
        .map(|f| format!("- [{}] {}", f.severity, crate::fleet::redact_ips(&f.title)))
        .collect();
    let text = crate::fleet::redact_ips(&format!(
        "Hollow coherence receipt\nProfile: {}\nScore: {:.1} / 100\nBand: {:?}\n\nThis receipt omits cookies and full IP addresses. It shows whether the profile agrees with itself. It does not promise a site will not notice the browser.\n\n{}",
        profile.name,
        report.score,
        report.band,
        if findings.is_empty() {
            "No stored findings.".to_string()
        } else {
            findings.join("\n")
        }
    ));
    let wants_text = headers
        .get(axum::http::header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("text/plain"));
    if wants_text {
        (
            StatusCode::OK,
            [(
                axum::http::header::CONTENT_TYPE,
                "text/plain; charset=utf-8",
            )],
            text,
        )
            .into_response()
    } else {
        (
            StatusCode::OK,
            Json(serde_json::json!({
                "profileName": profile.name,
                "score": report.score,
                "band": report.band,
                "text": text,
            })),
        )
            .into_response()
    }
}

async fn export_profile_handoff(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<crate::archives::HandoffBody>,
) -> Response {
    if let Err(e) = crate::team::authorize_destructive(
        s.launcher.data_root(),
        operator_header(&headers).as_deref(),
    ) {
        return e.into_response();
    }
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    match crate::archives::export_handoff(&s.service, &s.launcher, &id, &body.passphrase).await {
        Ok(exp) => (StatusCode::OK, Json(exp)).into_response(),
        Err(e) => archive_error_response(e),
    }
}

async fn delete_profile(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = crate::team::authorize_destructive(
        s.launcher.data_root(),
        operator_header(&headers).as_deref(),
    ) {
        return e.into_response();
    }
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    for sess in s.agents.sessions().list().await {
        if sess.profile_id == id {
            let _ = s.agents.sessions().close(&sess.id, Some(false)).await;
        }
    }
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
            let root = s.launcher.data_root();
            let _ = std::fs::remove_file(root.join("locks").join(format!("{id}.lease")));
            let _ =
                std::fs::remove_dir_all(root.join("agent-sidepanel-profiles").join(id.to_string()));
            s.launcher.clear_focus_reticle(&id).await;
            let _ = s.cloud_sync.force_release_lease(&id).await;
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
    headers: HeaderMap,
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
    if let Err(e) = s.service.enforce_launch_lifecycle_gate(&profile) {
        return e.into_response();
    }
    if let Err(e) =
        crate::fingerprint::enforce_prelaunch_coherence_gate(&s.service, &s.launcher, &profile)
            .await
    {
        return e.into_response();
    }
    if let Err(e) =
        crate::team::check_operator(s.launcher.data_root(), operator_header(&headers).as_deref())
    {
        return e.into_response();
    }
    if let Err(e) = s.cloud_sync.acquire_launch_lease(&id, &profile.name).await {
        return e.into_response();
    }
    match s
        .launcher
        .launch(&profile, upstream.as_ref(), identity.as_ref(), req.themed)
        .await
    {
        Ok(l) => {
            let _ = crate::team::record_launch(
                s.launcher.data_root(),
                &profile.id.to_string(),
                &profile.name,
                operator_header(&headers).as_deref(),
            );
            s.launcher
                .finalize_post_launch(&s.service, &profile, &l)
                .await;
            (StatusCode::OK, Json(l)).into_response()
        }
        Err(e) => {
            let _ = s.cloud_sync.force_release_lease(&id).await;
            let _ = s
                .service
                .record_velocity_event(&id, "launch", "failed")
                .await;
            if let (LaunchError::Proxy(msg), Some(up)) = (&e, upstream.as_ref()) {
                if crate::launch::is_proxy_auth_failure(msg) {
                    let mut body = Launcher::error_json(&e);
                    body["code"] = serde_json::json!(crate::service::PROXY_CREDENTIAL_UNLOCK);
                    body["subject_id"] = serde_json::json!(up.id.to_string());
                    body["subject_name"] = serde_json::json!(up.name);
                    return (StatusCode::CONFLICT, Json(body)).into_response();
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
            Ok(()) => {
                let cs = s.cloud_sync.clone();
                tokio::spawn(async move {
                    cs.on_profile_stopped(&id).await;
                });
                StatusCode::NO_CONTENT.into_response()
            }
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
    let profile = match s.service.get_profile(&id).await {
        Ok(p) => p,
        Err(e) => return e.into_response(),
    };
    let identity = match profile.identity_id {
        Some(iid) => s.service.get_identity(&iid).await.ok(),
        None => None,
    };
    match crate::fingerprint::inspect_with_profile(
        &s.launcher,
        &id,
        Some(&profile),
        identity.as_ref(),
    )
    .await
    {
        Ok(mut report) => {
            report.cleanip = Some(
                crate::cleanip::assess_profile(
                    &s.service,
                    &profile,
                    profile.observed_egress_ip.clone(),
                )
                .await,
            );
            (StatusCode::OK, Json(report)).into_response()
        }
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

#[derive(Debug, Default, serde::Deserialize)]
struct CoherenceAuditQuery {
    /// Whether to include `amiunique.org/fingerprint` check (defaults to `true`).
    #[serde(default)]
    amiunique: Option<bool>,
    /// Optional payment card preset ID or alias to evaluate against this profile (`G8`–`G10`).
    #[serde(default)]
    card_id: Option<String>,
}

/// Runs the 4-Pillar, 10-Gate Multiplicative Coherence & Hygiene Audit
/// (including `amiunique.org/fingerprint` verification by default).
///
/// Works offline (pre-launch) without requiring the browser to be running, and
/// incorporates live CDP + browser-routed `amiunique.org` findings when running.
async fn coherence_profile(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<CoherenceAuditQuery>,
) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    let opts = crate::fingerprint::CoherenceAuditOptions {
        include_amiunique: q.amiunique.unwrap_or(true),
        card_preset_id: q.card_id,
    };
    match crate::fingerprint::audit_coherence_with_options(&s.service, &s.launcher, &id, opts).await
    {
        Ok(report) => (StatusCode::OK, Json(report)).into_response(),
        Err(e) => e.into_response(),
    }
}

/// Automatically repairs auto-fixable browser & AmIUnique coherence settings
/// (proxy leak lock, automation concealment, geo/locale + base-tag `Accept-Language`
/// alignment, OS/UA/Client-Hints/WebGL parity, hardware/screen normalization,
/// entropy noise seeds, stale WAF clearance tokens, and live browser hot-sync)
/// and returns the updated profile plus refreshed report.
async fn fix_coherence_profile(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<CoherenceAuditQuery>,
) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    let opts = crate::fingerprint::CoherenceAuditOptions {
        include_amiunique: q.amiunique.unwrap_or(true),
        card_preset_id: q.card_id,
    };
    match crate::fingerprint::auto_fix_coherence_with_options(&s.service, &s.launcher, &id, opts)
        .await
    {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(e) => e.into_response(),
    }
}

#[derive(Debug, Default, serde::Deserialize)]
struct CoherenceHistoryQuery {
    #[serde(default)]
    limit: Option<usize>,
}

async fn coherence_history_profile(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<CoherenceHistoryQuery>,
) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    match s.service.list_matrix_runs(&id, q.limit.unwrap_or(20)).await {
        Ok(rows) => (StatusCode::OK, Json(rows)).into_response(),
        Err(e) => e.into_response(),
    }
}

#[derive(Debug, serde::Deserialize)]
struct SetLifecycleBody {
    state: hollow_core::ProfileLifecycleState,
    #[serde(default)]
    cooldown_minutes: Option<u64>,
}

async fn set_profile_lifecycle_http(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<SetLifecycleBody>,
) -> Response {
    let id = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    match s
        .service
        .set_profile_lifecycle(&id, body.state, body.cooldown_minutes)
        .await
    {
        Ok(profile) => (StatusCode::OK, Json(profile)).into_response(),
        Err(e) => e.into_response(),
    }
}

#[derive(Debug, Default, serde::Deserialize)]
struct InspectCookieQuery {
    #[serde(default)]
    strip_waf: bool,
}

async fn inspect_cookie_jar_http(
    Query(q): Query<InspectCookieQuery>,
    req: axum::extract::Request,
) -> Response {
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
    match crate::cookies::inspect_cookie_jar(&body, q.strip_waf) {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(e) => cookie_error_response(e),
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
        LaunchError::AlreadyRunning
        | LaunchError::ProxyRequired
        | LaunchError::GeoMismatch(_)
        | LaunchError::ForeignLease(_) => StatusCode::CONFLICT,
        LaunchError::NoSuchProfile => StatusCode::NOT_FOUND,
        LaunchError::NoVendoredEngine | LaunchError::NoHollowEngine => StatusCode::NOT_IMPLEMENTED,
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
async fn export_profile_archive(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = crate::team::authorize_destructive(
        s.launcher.data_root(),
        operator_header(&headers).as_deref(),
    ) {
        return e.into_response();
    }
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
    match crate::archives::inspect_archive_with(
        s.launcher.data_root(),
        &body.path,
        body.passphrase.as_deref(),
    ) {
        Ok(view) => (StatusCode::OK, Json(view)).into_response(),
        Err(e) => archive_error_response(e),
    }
}

/// Imports an archive as a new profile (fresh id).
async fn import_archive(
    State(s): State<AppState>,
    Json(body): Json<crate::archives::ArchivePathBody>,
) -> Response {
    match crate::archives::import_archive_with(
        &s.service,
        &s.launcher,
        &body.path,
        body.passphrase.as_deref(),
    )
    .await
    {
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
    let snap = crate::schedule::budget_snapshot(s.agents.harness()).await;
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
        s.agents.harness(),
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

#[derive(Debug, Default, serde::Deserialize)]
struct InstallHarnessBody {
    #[serde(default)]
    version: Option<String>,
}

#[derive(Debug, Default, serde::Deserialize)]
struct GrokLoginBody {
    /// `"oauth"` (default PKCE browser sign-in) or `"device_code"`.
    #[serde(default)]
    mode: Option<String>,
}

async fn get_harness_status_http(State(s): State<AppState>) -> Response {
    Json(s.agents.status().await).into_response()
}

async fn get_grok_auth_http(State(s): State<AppState>) -> Response {
    Json(s.agents.grok_auth_status().await).into_response()
}

async fn start_grok_login_http(
    State(s): State<AppState>,
    body: Option<Json<GrokLoginBody>>,
) -> Response {
    let mode = body.and_then(|Json(b)| b.mode);
    match s.agents.start_grok_login(mode.as_deref()).await {
        Ok(view) => Json(view).into_response(),
        Err(msg) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": msg, "code": "grok_login_failed" })),
        )
            .into_response(),
    }
}

async fn logout_grok_http(State(s): State<AppState>) -> Response {
    match s.agents.logout_grok().await {
        Ok(view) => Json(view).into_response(),
        Err(msg) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": msg, "code": "grok_logout_failed" })),
        )
            .into_response(),
    }
}

async fn install_harness_http(
    State(s): State<AppState>,
    body: Option<Json<InstallHarnessBody>>,
) -> Response {
    let requested_version = body.and_then(|Json(b)| b.version);
    match s
        .agents
        .install_grok_build(requested_version.as_deref())
        .await
    {
        Ok(view) => Json(view).into_response(),
        Err(msg) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": msg, "code": "harness_install_failed" })),
        )
            .into_response(),
    }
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
        AgentError::TaskAlreadyRunning(_)
        | AgentError::NotAwaitingHuman(_)
        | AgentError::NotPaused(_)
        | AgentError::ModelNotConfigured => StatusCode::CONFLICT,
        AgentError::Busy(_) => StatusCode::TOO_MANY_REQUESTS,
        AgentError::ConfigStore(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (
        status,
        Json(serde_json::json!({ "error": e.to_string(), "code": e.code() })),
    )
        .into_response()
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

#[derive(Debug, serde::Deserialize)]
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

#[derive(Debug, serde::Deserialize)]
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

#[derive(Debug, serde::Deserialize)]
struct AutoApproveBody {
    enabled: Option<bool>,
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

async fn auto_approve_task(
    State(s): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<AutoApproveBody>>,
) -> Response {
    let tid = match parse_task_id(&id) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let enabled = body.and_then(|Json(b)| b.enabled).unwrap_or(true);
    match s.agents.set_auto_approve(&tid, enabled).await {
        Ok(view) => Json(view).into_response(),
        Err(e) => agent_error_response(&e),
    }
}

#[derive(Debug, serde::Deserialize)]
struct SetMaxStepsBody {
    max_steps: u32,
}

async fn set_task_max_steps(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<SetMaxStepsBody>,
) -> Response {
    let tid = match parse_task_id(&id) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    match s.agents.set_max_steps(&tid, body.max_steps).await {
        Ok(view) => Json(view).into_response(),
        Err(e) => agent_error_response(&e),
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

#[derive(Debug, serde::Deserialize)]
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
    let tid = match parse_task_id(&id) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let path = s.agents.artifact_dir(&tid).join(&name);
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

async fn list_activity(
    State(s): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let limit = q.get("limit").and_then(|s| s.parse().ok()).unwrap_or(100);
    let source = q.get("source").map(String::as_str);
    let profile_id = q.get("profile_id").map(String::as_str);
    match s.service.list_activity(limit, source, profile_id).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn list_provider_models(
    State(s): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let full_cfg =
        crate::harness::HarnessConfig::load_sealed(s.agents.data_root(), s.service.secret_box());
    let base = q
        .get("base_url")
        .cloned()
        .unwrap_or_else(|| full_cfg.base_url.clone());
    let base = base.trim().trim_end_matches('/');
    if base.is_empty() {
        return ApiError::BadRequest("no model endpoint configured".into()).into_response();
    }
    let url = format!("{base}/models");
    let mut builder = reqwest::Client::builder().timeout(Duration::from_secs(8));
    if crate::harness::is_local_or_tailscale_url(base) {
        builder = builder.no_proxy();
    }
    let client = match builder.build() {
        Ok(c) => c,
        Err(e) => return ApiError::Internal(e.to_string()).into_response(),
    };
    let mut req = client.get(&url);
    if let Some(key) = q.get("api_key").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        req = req.bearer_auth(key);
    } else if base == full_cfg.base_url.trim().trim_end_matches('/') {
        if let Some(key) = full_cfg
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            req = req.bearer_auth(key);
        }
    }
    match req.send().await {
        Ok(resp) => {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            let parsed: serde_json::Value =
                serde_json::from_str(&body).unwrap_or_else(|_| serde_json::json!({ "raw": body }));
            (
                StatusCode::from_u16(status.as_u16()).unwrap_or(StatusCode::BAD_GATEWAY),
                Json(parsed),
            )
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
        .no_proxy()
        .timeout(Duration::from_secs(1))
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

fn session_error_response(e: &SessionError) -> Response {
    let status = match e {
        SessionError::BadRequest(_) => StatusCode::BAD_REQUEST,
        SessionError::NoSuchProfile | SessionError::NoSuchSession => StatusCode::NOT_FOUND,
        SessionError::SessionAlreadyOpen(_)
        | SessionError::StaleSnapshot { .. }
        | SessionError::BudgetExhausted(_)
        | SessionError::LeaseRevoked(_) => StatusCode::CONFLICT,
        SessionError::PolicyViolation(_) => StatusCode::FORBIDDEN,
        SessionError::Browser(_) => StatusCode::BAD_GATEWAY,
    };
    (status, Json(serde_json::json!({ "error": e.to_string() }))).into_response()
}

fn extract_lease_header(headers: &HeaderMap) -> Option<&str> {
    headers
        .get("x-hollow-lease-id")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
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

async fn list_vault_secrets(State(s): State<AppState>, headers: HeaderMap) -> Response {
    match s.service.list_vault_secrets().await {
        Ok(mut v) => {
            if let Some(rec) = resolve_request_scoped_record(&s, &headers).await {
                if !rec.allowed_profiles.is_empty() {
                    v.retain(|sec| {
                        sec.profile_id
                            .is_none_or(|pid| rec.allowed_profiles.contains(&pid))
                    });
                }
            }
            Json(v).into_response()
        }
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
        Ok(v) => {
            sync_launcher_vault_aliases(&s.service, &s.launcher).await;
            (StatusCode::CREATED, Json(v)).into_response()
        }
        Err(e) => e.into_response(),
    }
}

async fn update_vault_secret(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<VaultSecretInput>,
) -> Response {
    match s.service.update_vault_secret(&id, input).await {
        Ok(v) => {
            sync_launcher_vault_aliases(&s.service, &s.launcher).await;
            Json(v).into_response()
        }
        Err(e) => e.into_response(),
    }
}

async fn delete_vault_secret(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match s.service.delete_vault_secret(&id).await {
        Ok(()) => {
            sync_launcher_vault_aliases(&s.service, &s.launcher).await;
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => e.into_response(),
    }
}

#[derive(Debug, Default, serde::Deserialize)]
struct VaultCsvImportQuery {
    #[serde(default)]
    duplicate_mode: Option<String>,
    #[serde(default)]
    kind: Option<String>,
}

async fn download_vault_secrets_template_csv() -> Response {
    let (filename, csv) = crate::vault_csv::vault_logins_template_csv();
    csv_download_response(filename, csv)
}

async fn import_vault_secrets_csv_http(
    State(s): State<AppState>,
    Query(q): Query<VaultCsvImportQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let (csv, body_mode, _) = match parse_csv_upload_payload(&headers, &body) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let mode = match body_mode {
        Some(m) => m,
        None => match crate::vault_csv::CsvDuplicateMode::from_opt_str(q.duplicate_mode.as_deref())
        {
            Ok(m) => m,
            Err(e) => return e.into_response(),
        },
    };
    match crate::vault_csv::import_vault_secrets_csv(&s.service, &csv, mode).await {
        Ok(result) => {
            if !result.created.is_empty() || !result.updated.is_empty() {
                sync_launcher_vault_aliases(&s.service, &s.launcher).await;
            }
            (StatusCode::OK, Json(result)).into_response()
        }
        Err(e) => e.into_response(),
    }
}

fn csv_download_response(filename: &str, csv: String) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{filename}\""),
            ),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        csv,
    )
        .into_response()
}

fn parse_csv_upload_payload(
    headers: &HeaderMap,
    body: &[u8],
) -> Result<
    (
        String,
        Option<crate::vault_csv::CsvDuplicateMode>,
        Option<String>,
    ),
    ApiError,
> {
    let is_json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("application/json"));

    if is_json || body.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{') {
        let parsed: crate::vault_csv::VaultCsvImportBody = serde_json::from_slice(body)
            .map_err(|e| ApiError::BadRequest(format!("invalid JSON body: {e}")))?;
        return Ok((parsed.csv, parsed.duplicate_mode, parsed.default_kind));
    }

    let text = String::from_utf8(body.to_vec())
        .map_err(|_| ApiError::BadRequest("CSV upload must be UTF-8 encoded text".into()))?;
    Ok((text, None, None))
}

#[derive(Debug, Default, serde::Deserialize)]
struct AutofillListQuery {
    #[serde(default)]
    kind: Option<String>,
}

#[derive(Debug, Default, serde::Deserialize)]
struct AutofillReceiptsQuery {
    #[serde(default)]
    limit: Option<usize>,
}

async fn list_autofill_presets(
    State(s): State<AppState>,
    Query(q): Query<AutofillListQuery>,
) -> Response {
    let kind = match q.kind.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        Some(raw) => match hollow_store::AutofillPresetKind::from_str_strict(raw) {
            Ok(k) => Some(k),
            Err(_) => {
                return ApiError::BadRequest(format!(
                    "unsupported preset kind {raw:?} (use card, personal, entity, or document)"
                ))
                .into_response()
            }
        },
        None => None,
    };
    match s.service.list_autofill_presets(kind).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn get_autofill_preset(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match s.service.get_autofill_preset(&id).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn create_autofill_preset(
    State(s): State<AppState>,
    Json(input): Json<crate::autofill::AutofillPresetInput>,
) -> Response {
    match s.service.create_autofill_preset(input).await {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn update_autofill_preset(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<crate::autofill::AutofillPresetInput>,
) -> Response {
    match s.service.update_autofill_preset(&id, input).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn delete_autofill_preset(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match s.service.delete_autofill_preset(&id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

async fn download_autofill_presets_template_csv(Query(q): Query<AutofillListQuery>) -> Response {
    let kind = match q
        .kind
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty() && !k.eq_ignore_ascii_case("all"))
    {
        Some(raw) => match hollow_store::AutofillPresetKind::from_str_strict(raw) {
            Ok(k) => Some(k),
            Err(_) => {
                return ApiError::BadRequest(format!(
                    "unsupported preset kind {raw:?} (use card, personal, entity, or all)"
                ))
                .into_response()
            }
        },
        None => None,
    };
    let (filename, csv) = crate::vault_csv::autofill_presets_template_csv(kind);
    csv_download_response(filename, csv)
}

async fn import_autofill_presets_csv_http(
    State(s): State<AppState>,
    Query(q): Query<VaultCsvImportQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let (csv, body_mode, body_kind) = match parse_csv_upload_payload(&headers, &body) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let mode = match body_mode {
        Some(m) => m,
        None => match crate::vault_csv::CsvDuplicateMode::from_opt_str(q.duplicate_mode.as_deref())
        {
            Ok(m) => m,
            Err(e) => return e.into_response(),
        },
    };
    let raw_kind = body_kind.or(q.kind);
    let default_kind = match raw_kind
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty() && !k.eq_ignore_ascii_case("all"))
    {
        Some(raw) => match hollow_store::AutofillPresetKind::from_str_strict(raw) {
            Ok(k) => Some(k),
            Err(_) => {
                return ApiError::BadRequest(format!(
                    "unsupported default_kind {raw:?} (use card, personal, or entity)"
                ))
                .into_response()
            }
        },
        None => None,
    };
    match crate::vault_csv::import_autofill_presets_csv(&s.service, &csv, default_kind, mode).await
    {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn list_autofill_approvals(State(s): State<AppState>) -> Response {
    Json(s.autofill.list_pending()).into_response()
}

async fn request_autofill_approval(
    State(s): State<AppState>,
    Json(body): Json<crate::autofill::RequestFillApprovalBody>,
) -> Response {
    match s.autofill.request_approval(body).await {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn approve_autofill_request(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<crate::autofill::ApproveFillBody>,
) -> Response {
    match s.autofill.approve_and_execute(&id, body).await {
        Ok(res) => {
            if let Some(ref tid_str) = res.receipt.task_id {
                if let Ok(uuid) = tid_str.parse::<uuid::Uuid>() {
                    let tid = crate::TaskId::from(uuid);
                    let note = if res.post_card_click_frozen {
                        format!(
                            "Approved blind fill of saved card {} (fields: {}). Hard non-submit freeze is ACTIVE — do NOT click Pay/Submit; inform the user that checkout is ready for their manual review and submission.",
                            res.receipt.preset_label,
                            res.fields_filled.join(", ")
                        )
                    } else {
                        format!(
                            "Approved blind fill of preset {} (fields: {}). Filled values are redacted in subsequent observations; continue the task without requesting raw details.",
                            res.receipt.preset_label,
                            res.fields_filled.join(", ")
                        )
                    };
                    let _ = s
                        .agents
                        .resume(
                            &tid,
                            crate::ResumeTaskRequest {
                                operator_note: Some(note),
                                ..Default::default()
                            },
                        )
                        .await;
                }
            }
            Json(res).into_response()
        }
        Err(e) => e.into_response(),
    }
}

async fn reject_autofill_request(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<crate::autofill::RejectFillBody>,
) -> Response {
    match s.autofill.reject(&id, body).await {
        Ok(receipt) => {
            if let Some(ref tid_str) = receipt.task_id {
                if let Ok(uuid) = tid_str.parse::<uuid::Uuid>() {
                    let tid = crate::TaskId::from(uuid);
                    let _ = s
                        .agents
                        .resume(
                            &tid,
                            crate::ResumeTaskRequest {
                                operator_note: Some(format!(
                                    "User rejected the requested autofill fill for {}. Do not retry filling it unless instructed.",
                                    receipt.preset_label
                                )),
                                ..Default::default()
                            },
                        )
                        .await;
                }
            }
            Json(receipt).into_response()
        }
        Err(e) => e.into_response(),
    }
}

async fn list_autofill_receipts(
    State(s): State<AppState>,
    Query(q): Query<AutofillReceiptsQuery>,
) -> Response {
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    match s.service.list_autofill_receipts(limit).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

#[derive(Debug, Default, serde::Deserialize)]
struct CardTransactionsQuery {
    #[serde(default)]
    profile_id: Option<String>,
    #[serde(default)]
    card_id: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
}

async fn list_card_transactions_http(
    State(s): State<AppState>,
    Query(q): Query<CardTransactionsQuery>,
) -> Response {
    let pid = match q
        .profile_id
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        Some(raw) => match parse_id(raw) {
            Ok(id) => Some(id),
            Err(e) => return e.into_response(),
        },
        None => None,
    };
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    match s
        .service
        .list_card_transactions(pid.as_ref(), q.card_id.as_deref(), limit)
        .await
    {
        Ok(rows) => Json(rows).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn record_card_transaction_http(
    State(s): State<AppState>,
    Json(mut input): Json<crate::autofill::CardTransactionInput>,
) -> Response {
    if input.fill_to_submit_ms.is_none() {
        if let Some(ref cid) = input.card_preset_id {
            if let Ok(card) = s.service.resolve_card_preset(cid).await {
                input.fill_to_submit_ms = s
                    .autofill
                    .elapsed_since_card_fill_ms(input.profile_id.or(card.profile_id), &card.id);
            }
        }
    }
    match s.service.record_card_transaction(input).await {
        Ok(out) => (StatusCode::CREATED, Json(out)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn get_card_velocity_http(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let card = match s.service.resolve_card_preset(&id).await {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };
    match s
        .service
        .summarize_card_velocity(
            Some(&card.id),
            card.profile_id.as_ref(),
            card.metadata.cooldown_until.as_deref(),
        )
        .await
    {
        Ok(vel) => Json(vel).into_response(),
        Err(e) => e.into_response(),
    }
}

#[derive(Debug, Default, serde::Deserialize)]
struct ResetCardCooldownBody {
    #[serde(default)]
    profile_id: Option<ProfileId>,
}

async fn reset_card_cooldown_http(
    State(s): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<ResetCardCooldownBody>>,
) -> Response {
    let pid = body.and_then(|Json(b)| b.profile_id);
    match s.service.reset_card_cooldown(&id, pid).await {
        Ok(preset) => Json(preset).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn sync_launcher_vault_aliases(service: &Service, launcher: &Launcher) {
    if let Ok(secrets) = service.list_vault_secrets().await {
        let aliases = secrets.into_iter().map(|s| s.alias).collect();
        launcher.set_vault_aliases(aliases).await;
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
    headers: HeaderMap,
    Path(sid): Path<String>,
    Query(q): Query<CloseSessionQuery>,
) -> Response {
    let lease = extract_lease_header(&headers);
    match s
        .agents
        .sessions()
        .close_with_lease(&sid, q.stop_browser, lease)
        .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => session_error_response(&e),
    }
}

async fn session_observe(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(sid): Path<String>,
    body: Option<Json<SessionObserveRequest>>,
) -> Response {
    let req = body.map(|Json(v)| v).unwrap_or_default();
    let lease = extract_lease_header(&headers);
    match s
        .agents
        .sessions()
        .observe_with_lease(&sid, req, lease)
        .await
    {
        Ok(obs) => Json(obs).into_response(),
        Err(e) => session_error_response(&e),
    }
}

async fn session_act(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(sid): Path<String>,
    Json(action): Json<SessionAction>,
) -> Response {
    let lease = extract_lease_header(&headers);
    match s
        .agents
        .sessions()
        .act_with_lease(&sid, action, lease)
        .await
    {
        Ok(res) => Json(res).into_response(),
        Err(e) => session_error_response(&e),
    }
}

async fn session_journal_http(State(s): State<AppState>, Path(sid): Path<String>) -> Response {
    match s.agents.sessions().journal(&sid).await {
        Ok(entries) => Json(entries).into_response(),
        Err(e) => session_error_response(&e),
    }
}

async fn session_rotate_lease_http(State(s): State<AppState>, Path(sid): Path<String>) -> Response {
    match s.agents.sessions().rotate_lease(&sid).await {
        Ok(lease_id) => Json(serde_json::json!({ "lease_id": lease_id })).into_response(),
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
    #[serde(default)]
    url_contains: Option<String>,
    #[serde(default)]
    json_only: bool,
}

async fn session_read_network(
    State(s): State<AppState>,
    Path(sid): Path<String>,
    Query(q): Query<ReadNetworkQuery>,
) -> Response {
    match s
        .agents
        .sessions()
        .read_network_filtered(&sid, q.clear, q.url_contains.as_deref(), q.json_only)
        .await
    {
        Ok(entries) => Json(entries).into_response(),
        Err(e) => session_error_response(&e),
    }
}

async fn session_downloads_http(State(s): State<AppState>, Path(sid): Path<String>) -> Response {
    match s.agents.sessions().list_downloads(&sid).await {
        Ok(files) => Json(files).into_response(),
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

#[derive(Debug, serde::Deserialize)]
struct ProposePlaybookHealBody {
    step_index: usize,
    original_locator: String,
    proposed_locator: String,
    #[serde(default)]
    matched_role: String,
    #[serde(default)]
    matched_name: String,
    #[serde(default)]
    observed_url: String,
}

async fn propose_playbook_heal_http(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<ProposePlaybookHealBody>,
) -> Response {
    if body.proposed_locator.trim().is_empty() {
        return ApiError::BadRequest("proposed_locator must not be empty".into()).into_response();
    }
    let heal = hollow_store::PendingSelectorHeal {
        heal_id: format!("heal_{}", uuid::Uuid::new_v4().simple()),
        step_index: body.step_index,
        original_locator: body.original_locator,
        proposed_locator: body.proposed_locator,
        matched_role: body.matched_role,
        matched_name: body.matched_name,
        observed_url: body.observed_url,
        created_at: hollow_store::now_rfc3339(),
    };
    match s.service.record_playbook_heal(&id, heal).await {
        Ok(heals) => (StatusCode::CREATED, Json(heals)).into_response(),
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
        s.agents.harness(),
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

// ---- task resume, yield, tabs, recorded playbooks, SSE events & fleet batches ----

#[derive(Debug, Default, serde::Deserialize)]
struct RecordPlaybookBody {
    #[serde(default)]
    name: String,
    #[serde(default)]
    steps: Vec<hollow_gateway::RecordedBrowserStep>,
}

async fn list_profile_tabs(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let pid = match parse_id(&id) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    if let Err(e) = s.service.get_profile(&pid).await {
        return e.into_response();
    }
    let Some(port) = s.launcher.debug_port(&pid).await else {
        return Json(Vec::<hollow_cdp::Tab>::new()).into_response();
    };
    match hollow_cdp::list_tabs_on_port(port).await {
        Ok(tabs) => Json(tabs).into_response(),
        Err(_) => Json(Vec::<hollow_cdp::Tab>::new()).into_response(),
    }
}

#[derive(Debug, serde::Deserialize)]
struct CompanionPairRequest {
    device_name: String,
    #[serde(default)]
    base_url: Option<String>,
    #[serde(default)]
    host_name: Option<String>,
    #[serde(default)]
    node_name: Option<String>,
    #[serde(default)]
    cert_sha256: Option<String>,
    #[serde(default)]
    ttl_seconds: Option<u64>,
    #[serde(default)]
    allowed_profiles: Vec<ProfileId>,
    /// Optional per-node capability scopes (`observe`, `session_act`, `run_tasks`, …).
    #[serde(default)]
    scopes: Option<Vec<String>>,
    /// Include the zero-knowledge `mailbox=` block when signed in to Hollow Cloud (default `true`).
    #[serde(default, alias = "include_mailbox_grant")]
    include_mailbox: Option<bool>,
}

/// Mints a least-privilege `mobile_companion` scoped token (`hlw_tok_...`),
/// registers a `companion_devices` entry, and returns a QR-ready `hollow://pair?...`
/// URI (`docs/hollow-server-spec.md` §3). Strictly admitted only with root `api.token`.
async fn pair_companion_device(
    State(s): State<AppState>,
    Json(body): Json<CompanionPairRequest>,
) -> Response {
    let device_name = body.device_name.trim();
    if device_name.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "device_name must not be empty" })),
        )
            .into_response();
    }
    let capabilities = match crate::node::parse_strict_companion_scopes(body.scopes.as_deref()) {
        Ok(c) => c,
        Err(crate::node::ScopeParseError::Empty) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "empty_scopes" })),
            )
                .into_response();
        }
        Err(crate::node::ScopeParseError::Unknown(scope)) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "unknown_scope", "scope": scope })),
            )
                .into_response();
        }
    };
    let granted_scopes = crate::node::capabilities_to_scope_list(&capabilities);
    let ttl_seconds = body
        .ttl_seconds
        .unwrap_or(86_400 * 30)
        .clamp(300, 86_400 * 90);
    let companion_device_id = format!("ph_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
    let token_label = format!("ios-companion:{device_name}");
    let minted = match s
        .service
        .mint_companion_device_token(
            &companion_device_id,
            device_name,
            ScopedTokenInput {
                name: token_label,
                capabilities,
                allowed_profiles: body.allowed_profiles,
                rate_limit_per_min: Some(180),
                ttl_seconds: Some(ttl_seconds),
            },
        )
        .await
    {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };

    let active_tunnel_url = s.tunnel.active_public_url().await;
    let base_url = body
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| {
            if let Some(ref tunnel_url) = active_tunnel_url {
                tunnel_url.clone()
            } else if let Some(first_host) = s.auth.companion_hosts().into_iter().next() {
                format!("https://{first_host}")
            } else {
                let first_loopback = s
                    .auth
                    .allowed_hosts()
                    .first()
                    .map(String::as_str)
                    .unwrap_or("127.0.0.1:8787");
                format!("http://{first_loopback}")
            }
        });

    let requested_label = body
        .node_name
        .as_deref()
        .or(body.host_name.as_deref())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToOwned::to_owned);

    let meta = {
        let mut guard = s.node_meta.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ref custom_name) = requested_label {
            if &guard.node_name != custom_name {
                guard.node_name = custom_name.clone();
                let _ = guard.save(s.launcher.data_root());
            }
        }
        guard.clone()
    };
    let host_name = requested_label.unwrap_or_else(|| meta.node_name.clone());
    let cert_sha256 = body
        .cert_sha256
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToOwned::to_owned);

    let scopes_csv = granted_scopes.join(",");
    let mut pairing_uri = format!(
        "hollow://pair?v=1&url={}&token={}&host={}&node_id={}&node_name={}&scopes={}",
        percent_encode_query(&base_url),
        percent_encode_query(&minted.token),
        percent_encode_query(&host_name),
        percent_encode_query(&meta.node_id),
        percent_encode_query(&host_name),
        percent_encode_query(&scopes_csv),
    );
    if let Some(ref pin) = cert_sha256 {
        pairing_uri.push_str("&pin=");
        pairing_uri.push_str(&percent_encode_query(pin));
    }
    if let Some(ref exp_str) = minted.record.expires_at {
        let exp_param =
            time::OffsetDateTime::parse(exp_str, &time::format_description::well_known::Rfc3339)
                .map(|dt| dt.unix_timestamp().to_string())
                .unwrap_or_else(|_| exp_str.clone());
        pairing_uri.push_str("&exp=");
        pairing_uri.push_str(&percent_encode_query(&exp_param));
    }

    let want_mailbox = body.include_mailbox.unwrap_or(true);
    let mut mailbox_included = false;
    let mut mailbox_reason: Option<&'static str> = None;
    let mailbox_grant = if want_mailbox {
        match s
            .cloud_sync
            .mint_spec_mailbox_block(&meta, &companion_device_id)
            .ok()
            .flatten()
        {
            Some(spec_block) => {
                if let Ok(raw_json) = serde_json::to_vec(&spec_block) {
                    let encoded = idempotency::base64url_encode(&raw_json);
                    pairing_uri.push_str("&mailbox=");
                    pairing_uri.push_str(&encoded);
                    mailbox_included = true;
                }
                s.cloud_sync
                    .mint_mailbox_grant(&meta.node_id)
                    .ok()
                    .flatten()
            }
            None => {
                mailbox_reason = Some("cloud_not_configured");
                None
            }
        }
    } else {
        None
    };

    let mut payload = serde_json::json!({
        "v": 1,
        "token_id": minted.record.id,
        "token": minted.token,
        "device_id": companion_device_id,
        "device_name": device_name,
        "base_url": base_url,
        "host_name": host_name,
        "node_id": meta.node_id,
        "node_name": host_name,
        "role": meta.role,
        "scopes": granted_scopes,
        "granted_scopes": granted_scopes,
        "cert_sha256": cert_sha256,
        "pairing_uri": pairing_uri,
        "expires_at": minted.record.expires_at,
        "tunnel_active": active_tunnel_url.is_some(),
        "mailbox": mailbox_included,
        "mailbox_grant": mailbox_grant,
    });
    if let Some(reason) = mailbox_reason {
        payload["mailbox_reason"] = serde_json::json!(reason);
    }

    (
        StatusCode::CREATED,
        [(axum::http::header::CACHE_CONTROL, "no-store")],
        Json(payload),
    )
        .into_response()
}

async fn resolve_request_scoped_record(
    s: &AppState,
    headers: &HeaderMap,
) -> Option<hollow_store::ScopedTokenRecord> {
    let raw = s.auth.presented_scoped_bearer(headers).ok().flatten()?;
    s.service.verify_scoped_token(raw).await.ok().flatten()
}

async fn build_node_info_view(
    s: &AppState,
    scoped: Option<&hollow_store::ScopedTokenRecord>,
) -> crate::node::NodeInfoView {
    let meta = s
        .node_meta
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let running_profiles = s.launcher.running_ports().await.len();
    let active_tasks = s
        .agents
        .list()
        .await
        .into_iter()
        .filter(|t| t.state.is_live())
        .count();
    let (mbx_ready, tenant_id) = s.cloud_sync.mailbox_summary();
    let granted_scopes = match scoped {
        Some(rec) => {
            let caps_in: crate::vault::ScopedTokenCapabilitiesInput =
                rec.capabilities.clone().into();
            crate::node::capabilities_to_scope_list(&caps_in)
        }
        None => crate::node::all_root_scopes(),
    };
    crate::node::NodeInfoView {
        node_id: meta.node_id,
        node_name: meta.node_name,
        role: meta.role,
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        running_profiles,
        active_tasks,
        cloud_mailbox_enabled: mbx_ready,
        tenant_id,
        wake_mac_address: meta.wake_mac_address,
        granted_scopes,
    }
}

async fn get_node_info(State(s): State<AppState>, headers: HeaderMap) -> Response {
    let scoped = resolve_request_scoped_record(&s, &headers).await;
    let info = build_node_info_view(&s, scoped.as_ref()).await;
    Json(info).into_response()
}

#[derive(Debug, Default, serde::Deserialize)]
struct UpdateNodeInfoInput {
    #[serde(default)]
    node_name: Option<String>,
    #[serde(default)]
    role: Option<crate::node::NodeRole>,
    #[serde(default)]
    wake_relay: Option<bool>,
    #[serde(default)]
    wake: Option<Option<crate::node::NodeWakeTarget>>,
    #[serde(default)]
    wake_mac_address: Option<Option<String>>,
}

async fn put_node_info(
    State(s): State<AppState>,
    Json(input): Json<UpdateNodeInfoInput>,
) -> Response {
    {
        let mut guard = s.node_meta.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(name) = input
            .node_name
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
        {
            guard.node_name = name;
        }
        if let Some(role) = input.role {
            guard.role = role;
        }
        if let Some(relay) = input.wake_relay {
            guard.wake_relay = relay;
        }
        if let Some(w) = input.wake {
            guard.wake_mac_address = w.as_ref().map(|t| t.mac.clone());
            guard.wake = w;
        } else if let Some(wake) = input.wake_mac_address {
            let cleaned = wake.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
            guard.wake = cleaned.as_ref().map(|m| crate::node::NodeWakeTarget {
                mac: m.clone(),
                broadcast: None,
            });
            guard.wake_mac_address = cleaned;
        }
        if let Err(e) = guard.save(s.launcher.data_root()) {
            return ApiError::Internal(format!("could not persist node.json: {e}")).into_response();
        }
    }
    let info = build_node_info_view(&s, None).await;
    Json(info).into_response()
}

#[derive(Debug, serde::Deserialize)]
struct NodeWakeRequest {
    mac: String,
    #[serde(default)]
    broadcast: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    node_id: Option<String>,
}

/// Broadcasts a 102-byte Wake-on-LAN magic packet over UDP ports 9 and 7 (`§2.6`).
async fn post_node_wake(State(s): State<AppState>, Json(req): Json<NodeWakeRequest>) -> Response {
    let wake_relay = s
        .node_meta
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .wake_relay;
    if !wake_relay {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "wake_relay_disabled" })),
        )
            .into_response();
    }
    match crate::node::send_wol_magic_packet(&req.mac, req.broadcast.as_deref()) {
        Ok(_) => (
            StatusCode::ACCEPTED,
            Json(serde_json::json!({ "sent": true })),
        )
            .into_response(),
        Err(msg) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid_mac", "message": msg })),
        )
            .into_response(),
    }
}

#[derive(Debug, Default, serde::Deserialize)]
struct SnapshotQuery {
    #[serde(default)]
    since_sha256: Option<String>,
}

async fn get_companion_snapshot(
    State(s): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<SnapshotQuery>,
) -> Response {
    let scoped = resolve_request_scoped_record(&s, &headers).await;
    let node_info = build_node_info_view(&s, scoped.as_ref()).await;
    let snap = match s
        .companion_sync
        .build_snapshot(
            node_info,
            &s.service,
            &s.launcher,
            &s.agents,
            &s.schedule_coordinator,
            &s.autofill,
            scoped.as_ref(),
        )
        .await
    {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };

    let if_none_match = headers
        .get(axum::http::header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim().trim_matches('"'));
    let since = q
        .since_sha256
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .or(if_none_match);
    let etag_val = format!("\"{}\"", snap.snapshot_sha256);
    if since == Some(snap.snapshot_sha256.as_str()) {
        return (
            StatusCode::NOT_MODIFIED,
            [(axum::http::header::ETAG, etag_val)],
        )
            .into_response();
    }

    (
        StatusCode::OK,
        [(axum::http::header::ETAG, etag_val)],
        Json(snap),
    )
        .into_response()
}

async fn drain_companion_queue(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<crate::companion_sync::DrainQueueRequest>,
) -> Response {
    let scoped = resolve_request_scoped_record(&s, &headers).await;
    let meta = s
        .node_meta
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let res = s
        .companion_sync
        .drain_actions(
            &meta.node_id,
            &meta.node_name,
            req.actions,
            &s.service,
            &s.launcher,
            &s.agents,
            scoped.as_ref(),
        )
        .await;
    Json(res).into_response()
}

#[derive(Debug, serde::Deserialize)]
struct StatelessCoherenceBody {
    profile: hollow_core::Profile,
    #[serde(default)]
    proxy: Option<crate::service::ProxyView>,
    #[serde(default)]
    identity: Option<hollow_core::GeoIdentity>,
    #[serde(default)]
    probed_egress: Option<hollow_proxy::Egress>,
    #[serde(default)]
    sibling_profiles: Vec<hollow_core::Profile>,
}

async fn evaluate_stateless_coherence_http(Json(body): Json<StatelessCoherenceBody>) -> Response {
    let report = crate::fingerprint::evaluate_stateless_coherence(
        &body.profile,
        body.proxy.as_ref(),
        body.identity.as_ref(),
        body.probed_egress.as_ref(),
        &body.sibling_profiles,
    );
    Json(report).into_response()
}

// ---- HTTPS Tunnel management (loopback root-token only) ----

async fn get_tunnel_status(State(s): State<AppState>) -> Response {
    (
        StatusCode::OK,
        [(axum::http::header::CACHE_CONTROL, "no-store")],
        Json(s.tunnel.status().await),
    )
        .into_response()
}

async fn start_tunnel(
    State(s): State<AppState>,
    body: Option<Json<crate::tunnel::StartTunnelRequest>>,
) -> Response {
    let req = body
        .map(|Json(v)| v)
        .unwrap_or(crate::tunnel::StartTunnelRequest {
            provider: crate::tunnel::TunnelProvider::CloudflaredQuick,
            public_url: None,
            tunnel_token: None,
        });
    match s.tunnel.start(req).await {
        Ok(status) => (
            StatusCode::OK,
            [(axum::http::header::CACHE_CONTROL, "no-store")],
            Json(status),
        )
            .into_response(),
        Err(e) => {
            let code = match e {
                crate::tunnel::TunnelError::InvalidInput(_) => StatusCode::BAD_REQUEST,
                crate::tunnel::TunnelError::Unavailable(_) => StatusCode::PRECONDITION_FAILED,
                crate::tunnel::TunnelError::StartupFailed(_) => StatusCode::BAD_GATEWAY,
            };
            (code, Json(serde_json::json!({ "error": e.to_string() }))).into_response()
        }
    }
}

async fn stop_tunnel(State(s): State<AppState>) -> Response {
    (
        StatusCode::OK,
        [(axum::http::header::CACHE_CONTROL, "no-store")],
        Json(s.tunnel.stop().await),
    )
        .into_response()
}

/// Captures a lightweight JPEG viewport snapshot from the active CDP tab of a
/// running profile so iOS Companion users can inspect or resolve CAPTCHA/2FA
/// prompts remotely.
async fn profile_viewport_frame(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let pid = match parse_id(&id) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    if let Err(e) = s.service.get_profile(&pid).await {
        return e.into_response();
    }
    let Some(port) = s.launcher.debug_port(&pid).await else {
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": "profile is not running" })),
        )
            .into_response();
    };
    let targets = match hollow_cdp::list_targets(port).await {
        Ok(t) => t,
        Err(e) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({ "error": format!("cdp target discovery failed: {e}") })),
            )
                .into_response()
        }
    };
    let target = match hollow_cdp::preferred_page(&targets) {
        Ok(t) => t,
        Err(e) => {
            return (
                StatusCode::CONFLICT,
                Json(serde_json::json!({ "error": format!("no active page tab: {e}") })),
            )
                .into_response()
        }
    };
    let client =
        match hollow_cdp::CdpClient::connect_with_timeout(&target.ws_url, Duration::from_secs(10))
            .await
        {
            Ok(c) => c,
            Err(e) => {
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(serde_json::json!({ "error": format!("cdp attach failed: {e}") })),
                )
                    .into_response()
            }
        };
    let shot = match client
        .screenshot(hollow_cdp::ScreenshotFormat::Jpeg, false)
        .await
    {
        Ok(s) => s,
        Err(e) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({ "error": format!("screenshot capture failed: {e}") })),
            )
                .into_response()
        }
    };
    let captured_at = time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default();
    Json(serde_json::json!({
        "profile_id": pid.to_string(),
        "target_id": target.info.id,
        "url": target.info.url,
        "title": target.info.title,
        "mime_type": shot.format.mime(),
        "image_base64": encode_standard_base64(&shot.data),
        "width": 1280,
        "height": 800,
        "captured_at": captured_at,
    }))
    .into_response()
}

fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn encode_standard_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

async fn record_profile_playbook(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<RecordPlaybookBody>,
) -> Response {
    let pid = match parse_id(&id) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    if let Err(e) = s.service.get_profile(&pid).await {
        return e.into_response();
    }
    if body.steps.is_empty() {
        return ApiError::BadRequest("recorded steps must not be empty".into()).into_response();
    }
    let compiled = crate::playbooks::compile_recorded_playbook(body.name, body.steps);
    match s.service.create_playbook(compiled).await {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn yield_task(
    State(s): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<YieldTaskRequest>>,
) -> Response {
    let tid = match parse_task_id(&id) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let req = body.map(|Json(v)| v).unwrap_or_default();
    match s.agents.yield_task(&tid, req.reason).await {
        Ok(view) => Json(view).into_response(),
        Err(e) => agent_error_response(&e),
    }
}

async fn nudge_task(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<NudgeTaskRequest>,
) -> Response {
    let tid = match parse_task_id(&id) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    match s.agents.nudge(&tid, req.message).await {
        Ok(view) => Json(view).into_response(),
        Err(e) => agent_error_response(&e),
    }
}

async fn stream_all_agent_events(State(s): State<AppState>) -> Response {
    let live_views: Vec<_> = s
        .agents
        .list()
        .await
        .into_iter()
        .filter(|t| t.state.is_live())
        .collect();
    let rx = s.agents.subscribe_all();
    let mut initial = std::collections::VecDeque::new();
    // Standard SSE comment prelude forces reverse proxies & Cloudflare Edge to
    // flush response headers and initial events immediately without buffering.
    initial.push_back(SseEvent::default().comment(" ".repeat(2048)));
    if let Ok(snap_json) = serde_json::to_string(&live_views) {
        initial.push_back(SseEvent::default().event("active_tasks").data(snap_json));
    }

    let stream = futures_util::stream::unfold((initial, rx), |(mut pending, mut rx)| async move {
        if let Some(ev) = pending.pop_front() {
            return Some((Ok::<SseEvent, Infallible>(ev), (pending, rx)));
        }
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    let data = serde_json::to_string(&ev).unwrap_or_default();
                    let sse = SseEvent::default()
                        .id(ev.seq.to_string())
                        .event(ev.kind)
                        .data(data);
                    return Some((Ok(sse), (pending, rx)));
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
            }
        }
    });

    sse_no_buffer(
        Sse::new(stream)
            .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
            .into_response(),
    )
}

/// Ensures reverse proxies and HTTPS tunnels (Cloudflare, Nginx, Tailscale)
/// flush SSE chunks immediately rather than buffering or compressing the stream.
fn sse_no_buffer(mut res: Response) -> Response {
    let headers = res.headers_mut();
    headers.insert(
        axum::http::HeaderName::from_static("x-accel-buffering"),
        axum::http::HeaderValue::from_static("no"),
    );
    headers.insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-cache, no-transform"),
    );
    headers.insert(
        axum::http::header::CONTENT_ENCODING,
        axum::http::HeaderValue::from_static("identity"),
    );
    res
}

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

    let mut initial_events: Vec<SseEvent> = vec![SseEvent::default().comment(" ".repeat(2048))];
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

    sse_no_buffer(
        Sse::new(stream)
            .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
            .into_response(),
    )
}

async fn list_batches(State(s): State<AppState>) -> Response {
    match s.agents.batches().list().await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn start_batch(State(s): State<AppState>, Json(spec): Json<BatchSpec>) -> Response {
    match s
        .agents
        .batches()
        .start(s.agents.harness().clone(), spec)
        .await
    {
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

#[derive(Debug, Default, serde::Deserialize)]
struct ExportBatchQuery {
    #[serde(default)]
    format: Option<String>,
}

async fn export_batch_http(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<ExportBatchQuery>,
) -> Response {
    let fmt = q.format.as_deref().unwrap_or("jsonl");
    match s.agents.batches().export(&id, fmt).await {
        Ok((content_type, body)) => (
            StatusCode::OK,
            [(axum::http::header::CONTENT_TYPE, content_type)],
            body,
        )
            .into_response(),
        Err(e) => e.into_response(),
    }
}

#[derive(Debug, Default, serde::Deserialize)]
struct ProfileAgentNotesBody {
    notes: String,
}

async fn get_profile_agent_notes_http(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    let pid = match parse_id(&id) {
        Ok(pid) => pid,
        Err(e) => return e.into_response(),
    };
    if let Err(e) = s.service.get_profile(&pid).await {
        return e.into_response();
    }
    let notes = crate::harness::read_profile_agent_notes(s.agents.data_root(), pid);
    Json(serde_json::json!({ "profile_id": pid, "notes": notes })).into_response()
}

async fn put_profile_agent_notes_http(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<ProfileAgentNotesBody>,
) -> Response {
    let pid = match parse_id(&id) {
        Ok(pid) => pid,
        Err(e) => return e.into_response(),
    };
    if let Err(e) = s.service.get_profile(&pid).await {
        return e.into_response();
    }
    match crate::harness::write_profile_agent_notes(s.agents.data_root(), pid, &body.notes) {
        Ok(saved) => Json(serde_json::json!({ "profile_id": pid, "notes": saved })).into_response(),
        Err(e) => ApiError::Internal(e.to_string()).into_response(),
    }
}

async fn pin_element_task_http(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<crate::harness::PinElementSteerRequest>,
) -> Response {
    match parse_task_id(&id) {
        Err(e) => e.into_response(),
        Ok(tid) => match s.agents.pin_element_steer(&tid, req).await {
            Ok(view) => Json(view).into_response(),
            Err(e) => agent_error_response(&e),
        },
    }
}

async fn compile_task_playbook_http(
    State(s): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<crate::harness::CompilePlaybookRequest>>,
) -> Response {
    let req = body.map(|Json(v)| v).unwrap_or_default();
    match parse_task_id(&id) {
        Err(e) => e.into_response(),
        Ok(tid) => match s.agents.compile_task_playbook(&tid, req).await {
            Ok(pb) => (StatusCode::CREATED, Json(pb)).into_response(),
            Err(e) => agent_error_response(&e),
        },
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
    initial.push_back(SseEvent::default().comment(" ".repeat(2048)));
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

    sse_no_buffer(
        Sse::new(stream)
            .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
            .into_response(),
    )
}

fn parse_task_id(s: &str) -> Result<TaskId, ApiError> {
    uuid::Uuid::parse_str(s)
        .map(TaskId::from)
        .map_err(|_| ApiError::BadRequest(format!("{s:?} is not a task id")))
}

async fn get_cloud_sync_status(State(s): State<AppState>) -> Response {
    Json(s.cloud_sync.status().await).into_response()
}

async fn generate_cloud_sync_key(State(s): State<AppState>) -> Response {
    Json(s.cloud_sync.generate_secret_key()).into_response()
}

async fn put_cloud_sync_config(
    State(s): State<AppState>,
    Json(input): Json<crate::cloud_sync::CloudSyncConfigInput>,
) -> Response {
    match s.cloud_sync.update_config(input).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn delete_cloud_sync_config(State(s): State<AppState>) -> Response {
    match s.cloud_sync.disconnect().await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn push_cloud_sync(State(s): State<AppState>) -> Response {
    match s.cloud_sync.push().await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn pull_cloud_sync(State(s): State<AppState>) -> Response {
    match s.cloud_sync.pull().await {
        Ok(v) => {
            sync_launcher_vault_aliases(&s.service, &s.launcher).await;
            Json(v).into_response()
        }
        Err(e) => e.into_response(),
    }
}

async fn list_cloud_sync_leases(State(s): State<AppState>) -> Response {
    match s.cloud_sync.list_leases().await {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn release_cloud_sync_lease(
    State(s): State<AppState>,
    Path(profile_id): Path<String>,
) -> Response {
    let pid = match parse_id(&profile_id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    match s.cloud_sync.force_release_lease(&pid).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

async fn enqueue_cloud_mailbox(
    State(s): State<AppState>,
    Json(mut req): Json<crate::cloud_sync::MailboxEnqueueRequest>,
) -> Response {
    if req.target_node.is_none() {
        let meta = s.node_meta.lock().unwrap_or_else(|e| e.into_inner());
        req.target_node = Some(meta.node_id.clone());
    }
    match s.cloud_sync.enqueue_mailbox_action(req).await {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn drain_cloud_mailbox(State(s): State<AppState>) -> Response {
    let meta = s
        .node_meta
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    match s
        .cloud_sync
        .drain_mailbox_for_node(
            &meta.node_id,
            &meta.node_name,
            &s.companion_sync,
            &s.launcher,
            &s.agents,
        )
        .await
    {
        Ok(res) => Json(res).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn get_cloud_mailbox_receipt(
    State(s): State<AppState>,
    Path(action_id): Path<String>,
) -> Response {
    match s.cloud_sync.read_mailbox_receipt(&action_id).await {
        Ok(Some(rcpt)) => Json(rcpt).into_response(),
        Ok(None) => ApiError::NotFound(format!("mailbox receipt {action_id}")).into_response(),
        Err(e) => e.into_response(),
    }
}

#[derive(Debug, Default, serde::Deserialize)]
struct SidepanelPresenceBody {
    #[serde(default)]
    open: bool,
    #[serde(default)]
    agent_presence: Option<hollow_core::AgentPresenceMode>,
}

async fn list_profile_trust(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let pid = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    if let Err(e) = s.service.get_profile(&pid).await {
        return e.into_response();
    }
    match s.service.list_profile_origin_trust(&pid).await {
        Ok(rows) => {
            let views: Vec<serde_json::Value> = rows
                .into_iter()
                .map(|r| {
                    serde_json::json!({
                        "profile_id": r.profile_id,
                        "origin": r.origin,
                        "autonomy_tier": r.trust_tier,
                        "clean_runs": r.clean_runs,
                        "undo_count": r.undo_or_yield_count,
                        "yield_count": 0,
                        "muted_triggers": r.muted_triggers,
                        "updated_at": r.updated_at,
                    })
                })
                .collect();
            Json(views).into_response()
        }
        Err(e) => e.into_response(),
    }
}

#[derive(Debug, Default, serde::Deserialize)]
struct ResetTrustQuery {
    #[serde(default)]
    origin: Option<String>,
}

async fn reset_profile_trust(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<ResetTrustQuery>,
) -> Response {
    let pid = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    let res = match q.origin.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(orig) => {
            s.service
                .delete_profile_origin_trust_entry(&pid, orig)
                .await
        }
        None => s.service.reset_profile_origin_trust(&pid).await,
    };
    match res {
        Ok(removed) => Json(serde_json::json!({ "removed": removed })).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn post_sidepanel_presence(
    State(s): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<SidepanelPresenceBody>>,
) -> Response {
    let pid = match parse_id(&id) {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    let (open, next_mode) = body
        .map(|Json(b)| (b.open, b.agent_presence))
        .unwrap_or((false, None));
    if let Some(mode) = next_mode {
        if let Ok(existing) = s.service.get_profile(&pid).await {
            let mut settings = existing.settings.clone();
            settings.agent_presence = mode;
            let spec = ProfileSpec {
                name: existing.name,
                color: None,
                geometry: None,
                settings: Some(settings),
                proxy_id: None,
                identity_id: None,
                proxy_required: Some(existing.proxy_required),
                engine: None,
                ..Default::default()
            };
            let _ = s.service.update_profile(&pid, spec).await;
        }
    }
    let mut payload = serde_json::json!({
        "type": "presence",
        "sidepanel_open": open,
    });
    if let Some(mode) = next_mode {
        payload["presence"] = serde_json::Value::String(mode.as_str().to_string());
    }
    s.launcher.push_copilot_to_profile(&pid, &payload).await;
    StatusCode::NO_CONTENT.into_response()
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

async fn get_profile_agent_mirror(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    let pid = match parse_id(&id) {
        Ok(p) => p,
        Err(e) => return e.into_response(),
    };
    match s.agents.capture_profile_mirror(&pid).await {
        Ok(view) => Json(view).into_response(),
        Err(crate::agent::AgentError::NoSuchProfile) => {
            ApiError::NotFound(format!("profile {id}")).into_response()
        }
        Err(e) => ApiError::BadRequest(e.to_string()).into_response(),
    }
}

/// Path to the live loopback socket discovery file (`<data_root>/api.addr`)
/// read by `hollow-mcp` to share one unified session & task bus when `hollow-api` is running.
pub fn api_addr_path(data_root: &std::path::Path) -> std::path::PathBuf {
    data_root.join("api.addr")
}

/// A running server.
pub struct ServerHandle {
    local_addr: SocketAddr,
    addr_file: Option<std::path::PathBuf>,
    port_file: Option<std::path::PathBuf>,
    shutdown: tokio::sync::oneshot::Sender<()>,
    ticker_shutdown: tokio::sync::watch::Sender<bool>,
    /// Held so a test can read and write through the same service the routes
    /// use, rather than reaching into the store behind the server's back.
    service: Arc<Service>,
    /// Runtime HTTPS tunnel coordinator; stopped cleanly on server shutdown.
    tunnel: Arc<crate::tunnel::TunnelCoordinator>,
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

    /// The HTTPS tunnel coordinator bound to this server's loopback port.
    pub fn tunnel(&self) -> &Arc<crate::tunnel::TunnelCoordinator> {
        &self.tunnel
    }

    pub async fn shutdown(self) {
        let _ = self.tunnel.stop().await;
        if let Some(ref p) = self.addr_file {
            let _ = std::fs::remove_file(p);
        }
        if let Some(ref p) = self.port_file {
            let _ = std::fs::remove_file(p);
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
    serve_with_role(
        service,
        data_root,
        port,
        launcher,
        agents,
        crate::node::NodeRole::Desktop,
    )
    .await
}

/// Binds and serves on loopback with an explicit [`crate::node::NodeRole`]
/// (`Desktop` for `hollow-api` / `Hollow.app`, `Headless` for `hollow-node`).
pub async fn serve_with_role(
    service: Arc<Service>,
    data_root: &std::path::Path,
    port: u16,
    launcher: Arc<Launcher>,
    agents: Arc<AgentRunner>,
    default_role: crate::node::NodeRole,
) -> Result<ServerHandle, ServeError> {
    // Resolve the token before binding. A failure here should not leave a
    // half-started server for the caller to clean up.
    let token = crate::auth::load_or_create_token(data_root)?;

    let ip = IpAddr::from([127, 0, 0, 1]);
    let listener = tokio::net::TcpListener::bind(SocketAddr::new(ip, port)).await?;
    let local_addr = listener.local_addr()?;

    let addr_file = api_addr_path(data_root);
    let _ = std::fs::write(&addr_file, local_addr.to_string());
    let port_file = match crate::api_port::write_port(data_root, local_addr.port()) {
        Ok(()) => Some(crate::api_port::port_path(data_root)),
        Err(e) => {
            tracing::warn!(error = %e, "could not write api.port");
            None
        }
    };

    let companion_hosts: Vec<String> = std::env::var("HOLLOW_COMPANION_HOSTS")
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let auth = Arc::new(Auth::new(token, local_addr.port()).with_companion_hosts(companion_hosts));
    let schedules = Arc::new(crate::schedule::ScheduleCoordinator::new(
        service.clone(),
        agents.harness().clone(),
    ));
    let initial_node_meta = crate::node::NodeMetadata::load_or_init(data_root, default_role);
    let companion_sync = crate::companion_sync::CompanionSyncCoordinator::new(data_root);
    let (ticker_tx, ticker_rx) = tokio::sync::watch::channel(false);
    schedules.spawn_ticker_with_shutdown(15, ticker_rx.clone());
    agents.cloud_sync().spawn_mailbox_poller(
        initial_node_meta.node_id.clone(),
        initial_node_meta.node_name.clone(),
        companion_sync.clone(),
        launcher.clone(),
        agents.clone(),
        20,
        ticker_rx,
    );
    let node_meta = Arc::new(std::sync::Mutex::new(initial_node_meta));
    // Wire the launcher's overlay-run sender to a receiver and start draining it.
    let mut overlay_rx = None;
    crate::schedule::wire_overlay(&launcher, agents.harness(), &mut overlay_rx).await;
    if let Some(rx) = overlay_rx.take() {
        crate::schedule::serve_overlay(agents.harness(), rx);
    }

    // Wire the isolated-world browser Co-Pilot (`⌘K`, `⌥Click`, `⌘⇧E`, Yield/Approve, Recorder)
    // and Chrome Side Panel MV3 companion (`⌘⇧A` with a least-privilege scoped token).
    sync_launcher_vault_aliases(&service, &launcher).await;
    let (copilot_tx, copilot_rx) = tokio::sync::mpsc::unbounded_channel();
    launcher.set_copilot_sender(copilot_tx).await;
    agents.clone().serve_copilot_events(copilot_rx);

    if let Ok(existing_tokens) = service.list_scoped_tokens().await {
        for t in existing_tokens {
            if t.name == "hollow-sidepanel-companion" || t.name == "hollow-harness-worker" {
                let _ = service.revoke_scoped_token(&t.id).await;
            }
        }
    }
    if let Ok(worker_minted) = service
        .mint_scoped_token(ScopedTokenInput {
            name: "hollow-harness-worker".into(),
            capabilities: crate::vault::ScopedTokenCapabilitiesInput {
                observe: true,
                session_act: true,
                run_tasks: false,
                run_playbooks: true,
                fingerprint: true,
                ..Default::default()
            },
            allowed_profiles: Vec::new(),
            rate_limit_per_min: Some(600),
            ttl_seconds: Some(86_400 * 7),
        })
        .await
    {
        agents
            .bind_worker_endpoint(format!("http://{local_addr}"), worker_minted.token)
            .await;
    }
    if let Ok(minted) = service
        .mint_scoped_token(ScopedTokenInput {
            name: "hollow-sidepanel-companion".into(),
            capabilities: crate::vault::ScopedTokenCapabilitiesInput {
                observe: true,
                run_tasks: true,
                run_playbooks: true,
                ..Default::default()
            },
            allowed_profiles: Vec::new(),
            rate_limit_per_min: Some(240),
            ttl_seconds: Some(86_400 * 7),
        })
        .await
    {
        let sp_cfg = crate::sidepanel_extension::SidepanelRuntimeConfig {
            api_origin: format!("http://{local_addr}"),
            bearer_token: minted.token,
            default_profile_id: None,
            default_profile_name: None,
            default_presence: None,
        };
        let _ = crate::sidepanel_extension::write_sidepanel_extension(data_root, &sp_cfg);
        launcher.set_sidepanel_runtime(sp_cfg).await;
    }

    let tunnel = Arc::new(crate::tunnel::TunnelCoordinator::new(
        local_addr.port(),
        auth.clone(),
    ));
    let worker_node_id = node_meta
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .node_id
        .clone();
    let app = router_with_schedules(
        service.clone(),
        auth,
        launcher,
        agents.clone(),
        schedules,
        tunnel.clone(),
        node_meta,
        companion_sync,
    );
    let _ = crate::mailbox_worker::MailboxWorker::new(
        data_root.to_path_buf(),
        worker_node_id,
        service.clone(),
        agents.cloud_sync().clone(),
        app.clone(),
    )
    .spawn(ticker_tx.subscribe());

    let (tx, rx) = tokio::sync::oneshot::channel();
    let cleanup_addr_file = addr_file.clone();
    let cleanup_port_file = port_file.clone();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = rx.await;
            })
            .await;
        let _ = std::fs::remove_file(&cleanup_addr_file);
        if let Some(ref p) = cleanup_port_file {
            let _ = std::fs::remove_file(p);
        }
    });

    Ok(ServerHandle {
        local_addr,
        addr_file: Some(addr_file),
        port_file,
        service: service.clone(),
        shutdown: tx,
        ticker_shutdown: ticker_tx,
        tunnel,
    })
}

#[derive(Debug, thiserror::Error)]
pub enum ServeError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[cfg(test)]
mod agent_route_tests;
#[cfg(test)]
mod archive_route_tests;
#[cfg(test)]
mod autofill_route_tests;
#[cfg(test)]
mod companion_route_tests;
#[cfg(test)]
mod cookie_route_tests;
#[cfg(test)]
mod delete_profile_tests;
#[cfg(test)]
mod launch_route_tests;
#[cfg(test)]
mod tests;
