use super::*;
use crate::service::Service;
use hollow_store::{MasterKey, SecretBox};

pub(super) struct TempDir(std::path::PathBuf);

impl TempDir {
    pub(super) fn new() -> Self {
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
    assert_eq!(unauth_status, 403);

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
    assert!(panel.1.contains(&format!(
        "--bg:{}",
        hollow_core::design_tokens::BG_BASE.dark
    )));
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
pub(super) async fn get(addr: SocketAddr, headers: &[(&str, &str)], path: &str) -> (u16, String) {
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

#[tokio::test]
async fn partial_profile_patch_tags_folder_mcp_tools_ttl_zero_and_recipes_work() {
    let (handle, token, dir) = boot().await;
    let addr = handle.local_addr();
    let auth = format!("Bearer {token}");

    // 1. api.port is written on serve().
    assert_eq!(crate::api_port::read_port(dir.path()), Some(addr.port()));

    // 2. GET /mcp/tools and GET /mcp/clients return valid payloads.
    let tools = get(addr, &[("authorization", &auth)], "/mcp/tools").await;
    assert_eq!(tools.0, 200, "{}", tools.1);
    let tools_json: serde_json::Value = serde_json::from_str(&tools.1).unwrap();
    assert!(tools_json["count"].as_u64().unwrap_or(0) >= 68);

    let clients = get(addr, &[("authorization", &auth)], "/mcp/clients").await;
    assert_eq!(clients.0, 200, "{}", clients.1);

    // 3. POST /auth/tokens rejects ttl_seconds: 0 with 400.
    let ttl_zero = send(
        addr,
        "POST",
        "/auth/tokens",
        &auth,
        Some(&serde_json::json!({
            "name": "zero-ttl",
            "ttl_seconds": 0
        })),
    )
    .await;
    assert_eq!(ttl_zero.0, 400, "{}", ttl_zero.1);

    // 4. Create profile with tags & folder, then PATCH without name, clear folder, reject typo key.
    let created = send(
        addr,
        "POST",
        "/profiles",
        &auth,
        Some(&serde_json::json!({
            "name": "tagged-prof",
            "tags": ["  Shop ", "shop", "VIP"],
            "folder": "  Retail  "
        })),
    )
    .await;
    assert_eq!(created.0, 201, "{}", created.1);
    let prof_json: serde_json::Value = serde_json::from_str(&created.1).unwrap();
    let pid = prof_json["id"].as_str().unwrap().to_string();
    assert_eq!(prof_json["tags"], serde_json::json!(["Shop", "VIP"]));
    assert_eq!(prof_json["folder"], serde_json::json!("Retail"));

    let patched = send(
        addr,
        "PATCH",
        &format!("/profiles/{pid}"),
        &auth,
        Some(&serde_json::json!({
            "tags": ["Checkout"]
        })),
    )
    .await;
    assert_eq!(patched.0, 200, "{}", patched.1);
    let patched_json: serde_json::Value = serde_json::from_str(&patched.1).unwrap();
    assert_eq!(patched_json["name"], "tagged-prof");
    assert_eq!(patched_json["tags"], serde_json::json!(["Checkout"]));
    assert_eq!(patched_json["folder"], serde_json::json!("Retail"));

    let cleared = send(
        addr,
        "PATCH",
        &format!("/profiles/{pid}"),
        &auth,
        Some(&serde_json::json!({
            "folder": null
        })),
    )
    .await;
    assert_eq!(cleared.0, 200, "{}", cleared.1);
    let cleared_json: serde_json::Value = serde_json::from_str(&cleared.1).unwrap();
    assert!(cleared_json.get("folder").is_none() || cleared_json["folder"].is_null());

    let bad_patch = send(
        addr,
        "PATCH",
        &format!("/profiles/{pid}"),
        &auth,
        Some(&serde_json::json!({
            "proxyId": "typo"
        })),
    )
    .await;
    assert_eq!(bad_patch.0, 400, "{}", bad_patch.1);

    // 5. GET /harnesses/status reports the active harness tier.
    let harnesses = get(addr, &[("authorization", &auth)], "/harnesses/status").await;
    assert_eq!(harnesses.0, 200, "{}", harnesses.1);
    let harnesses_json: serde_json::Value = serde_json::from_str(&harnesses.1).unwrap();
    assert!(harnesses_json["active_tier"].is_string());

    handle.shutdown().await;
    assert_eq!(crate::api_port::read_port(dir.path()), None);
}
