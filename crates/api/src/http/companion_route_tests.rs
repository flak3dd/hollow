use super::tests::{boot, get};
use super::*;
use crate::service::Service;
use hollow_store::{MasterKey, SecretBox};

async fn post_json(
    addr: SocketAddr,
    headers: &[(&str, &str)],
    path: &str,
    body: &str,
) -> (u16, String) {
    let client = reqwest::Client::new();
    let mut req = client
        .post(format!("http://{addr}{path}"))
        .header("Content-Type", "application/json")
        .body(body.to_string());
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let res = req.send().await.unwrap();
    let status = res.status().as_u16();
    let text = res.text().await.unwrap_or_default();
    (status, text)
}

#[tokio::test]
async fn companion_pair_mints_least_privilege_token_and_blocks_re_pairing() {
    let (handle, root_token, _dir) = boot().await;
    let addr = handle.local_addr();
    let root_hdrs = [("Authorization", format!("Bearer {root_token}"))];
    let root_refs: Vec<(&str, &str)> = root_hdrs.iter().map(|(k, v)| (*k, v.as_str())).collect();

    // Root desktop client pairs an iPhone and receives a hollow://pair URI.
    let (status, body) = post_json(
        addr,
        &root_refs,
        "/companion/pair",
        r#"{"device_name":"Hayden iPhone 17 Pro","base_url":"https://mac-studio.tailnet.ts.net:8788","host_name":"Studio Mac"}"#,
    )
    .await;
    assert_eq!(status, 201, "pair body: {body}");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    let companion_tok = v["token"].as_str().unwrap().to_string();
    assert!(companion_tok.starts_with("hlw_tok_"));
    let pairing_uri = v["pairing_uri"].as_str().unwrap();
    assert!(pairing_uri.starts_with("hollow://pair?v=1&url="));
    assert!(pairing_uri.contains("Studio%20Mac"));

    let comp_hdrs = [("Authorization", format!("Bearer {companion_tok}"))];
    let comp_refs: Vec<(&str, &str)> = comp_hdrs.iter().map(|(k, v)| (*k, v.as_str())).collect();

    // Companion token can read profiles & healthz.
    assert_eq!(get(addr, &comp_refs, "/healthz").await.0, 200);
    assert_eq!(get(addr, &comp_refs, "/profiles").await.0, 200);

    // Companion token can NEVER pair another device, mint auth tokens, or delete profiles.
    let (re_pair_status, _) = post_json(
        addr,
        &comp_refs,
        "/companion/pair",
        r#"{"device_name":"Rogue Device"}"#,
    )
    .await;
    assert_eq!(re_pair_status, 403);
    assert_eq!(get(addr, &comp_refs, "/auth/tokens").await.0, 403);

    handle.shutdown().await;
}

#[tokio::test]
async fn viewport_frame_returns_409_when_profile_is_stopped() {
    let (handle, root_token, _dir) = boot().await;
    let addr = handle.local_addr();
    let auth_val = format!("Bearer {root_token}");
    let hdrs = [("Authorization", auth_val.as_str())];

    let (status, created) = post_json(addr, &hdrs, "/profiles", r#"{"name":"iOS Test"}"#).await;
    assert_eq!(status, 201, "create profile: {created}");
    let pid = serde_json::from_str::<serde_json::Value>(&created).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let (frame_status, frame_body) =
        get(addr, &hdrs, &format!("/profiles/{pid}/viewport/frame")).await;
    assert_eq!(frame_status, 409, "stopped profile frame: {frame_body}");

    handle.shutdown().await;
}

#[tokio::test]
async fn companion_host_blocks_panel_and_root_token_but_allows_scoped_token() {
    let dir = std::env::temp_dir().join(format!(
        "hollow-companion-host-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let secrets = Arc::new(SecretBox::new(&MasterKey::from_bytes([7u8; 32])));
    let conn = hollow_store::open_in_memory(&secrets).unwrap();
    let appearance = Arc::new(crate::appearance::Appearance::load(&dir));
    let service = Arc::new(Service::new(conn, secrets, appearance));
    let launcher = Arc::new(Launcher::new(&dir));
    let agents = Arc::new(crate::agent::AgentRunner::new(
        launcher.clone(),
        service.clone(),
        &dir,
    ));

    let root_token = "a".repeat(64);
    let auth = Arc::new(
        Auth::new(root_token.clone(), 8787)
            .with_companion_hosts(["studio.tailnet.ts.net:8787".to_string()]),
    );
    let minted = service
        .mint_scoped_token(ScopedTokenInput {
            name: "ios-companion:test".into(),
            capabilities: crate::vault::ScopedTokenCapabilitiesInput {
                observe: true,
                ..Default::default()
            },
            allowed_profiles: Vec::new(),
            rate_limit_per_min: Some(60),
            ttl_seconds: Some(3600),
        })
        .await
        .unwrap();

    let app = router(service, auth, launcher, agents);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = rx.await;
            })
            .await;
    });

    let client = reqwest::Client::new();
    // 1. Companion Host on /panel is strictly forbidden (403).
    let panel_res = client
        .get(format!("http://{addr}/"))
        .header("Host", "studio.tailnet.ts.net:8787")
        .send()
        .await
        .unwrap();
    assert_eq!(panel_res.status(), 403);

    // 2. Companion Host with root api.token is strictly forbidden (403).
    let root_res = client
        .get(format!("http://{addr}/profiles"))
        .header("Host", "studio.tailnet.ts.net:8787")
        .header("Authorization", format!("Bearer {root_token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(root_res.status(), 403);

    // 3. Companion Host with scoped hlw_tok_ succeeds (200).
    let scoped_res = client
        .get(format!("http://{addr}/profiles"))
        .header("Host", "studio.tailnet.ts.net:8787")
        .header("Authorization", format!("Bearer {}", minted.token))
        .send()
        .await
        .unwrap();
    assert_eq!(scoped_res.status(), 200);

    let _ = tx.send(());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn https_tunnel_lifecycle_admits_scoped_host_autofills_pair_and_revokes_on_stop() {
    let (handle, root_token, _dir) = boot().await;
    let addr = handle.local_addr();
    let root_auth = format!("Bearer {root_token}");
    let root_refs = [("Authorization", root_auth.as_str())];

    // 1. Tunnel starts inactive and reports available providers.
    let (status, body) = get(addr, &root_refs, "/tunnel/status").await;
    assert_eq!(status, 200, "status body: {body}");
    let st: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(st["active"], false);
    assert!(st["available_providers"].as_array().unwrap().len() >= 3);

    // 2. Start custom_https tunnel dynamically.
    let (start_status, start_body) = post_json(
        addr,
        &root_refs,
        "/tunnel/start",
        r#"{"provider":"custom_https","public_url":"https://iphone-bridge.hollow.test"}"#,
    )
    .await;
    assert_eq!(start_status, 200, "start body: {start_body}");
    let started: serde_json::Value = serde_json::from_str(&start_body).unwrap();
    assert_eq!(started["active"], true);
    assert_eq!(started["public_url"], "https://iphone-bridge.hollow.test");
    assert_eq!(started["host"], "iphone-bridge.hollow.test");

    // 3. POST /companion/pair WITHOUT base_url auto-populates the active HTTPS tunnel URL!
    let (pair_status, pair_body) = post_json(
        addr,
        &root_refs,
        "/companion/pair",
        r#"{"device_name":"Field iPhone","host_name":"Mac Studio"}"#,
    )
    .await;
    assert_eq!(pair_status, 201, "pair body: {pair_body}");
    let paired: serde_json::Value = serde_json::from_str(&pair_body).unwrap();
    assert_eq!(paired["base_url"], "https://iphone-bridge.hollow.test");
    assert_eq!(paired["tunnel_active"], true);
    let comp_tok = paired["token"].as_str().unwrap().to_string();
    assert!(paired["pairing_uri"]
        .as_str()
        .unwrap()
        .contains("https%3A%2F%2Fiphone-bridge.hollow.test"));

    let client = reqwest::Client::new();

    // 4. Over the tunnel Host, scoped hlw_tok_ succeeds on /healthz and /profiles (both bare and :443).
    for host_hdr in ["iphone-bridge.hollow.test", "iphone-bridge.hollow.test:443"] {
        let res = client
            .get(format!("http://{addr}/profiles"))
            .header("Host", host_hdr)
            .header("Authorization", format!("Bearer {comp_tok}"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 200, "scoped request on {host_hdr}");
    }

    // 5. Over the tunnel Host, root api.token and /panel remain strictly FORBIDDEN (403).
    let root_over_tunnel = client
        .get(format!("http://{addr}/profiles"))
        .header("Host", "iphone-bridge.hollow.test")
        .header("Authorization", format!("Bearer {root_token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(root_over_tunnel.status(), 403);

    let panel_over_tunnel = client
        .get(format!("http://{addr}/"))
        .header("Host", "iphone-bridge.hollow.test")
        .send()
        .await
        .unwrap();
    assert_eq!(panel_over_tunnel.status(), 403);

    // 6. Scoped companion tokens can NEVER read or control /tunnel/* routes (even over loopback).
    let comp_auth = format!("Bearer {comp_tok}");
    let comp_refs = [("Authorization", comp_auth.as_str())];
    assert_eq!(get(addr, &comp_refs, "/tunnel/status").await.0, 403);
    assert_eq!(
        post_json(addr, &comp_refs, "/tunnel/stop", "{}").await.0,
        403
    );

    // 7. Stopping the tunnel immediately revokes the tunnel Host back to 403.
    let (stop_status, stop_body) = post_json(addr, &root_refs, "/tunnel/stop", "{}").await;
    assert_eq!(stop_status, 200, "stop body: {stop_body}");
    let stopped: serde_json::Value = serde_json::from_str(&stop_body).unwrap();
    assert_eq!(stopped["active"], false);

    let after_stop = client
        .get(format!("http://{addr}/profiles"))
        .header("Host", "iphone-bridge.hollow.test")
        .header("Authorization", format!("Bearer {comp_tok}"))
        .send()
        .await
        .unwrap();
    assert_eq!(after_stop.status(), 403);

    handle.shutdown().await;
}

#[tokio::test]
async fn paired_iphone_can_manage_proxies_waf_purge_and_archives_but_cannot_delete_profiles_or_export_cookies(
) {
    let (handle, root_token, _dir) = boot().await;
    let addr = handle.local_addr();
    let root_auth = format!("Bearer {root_token}");
    let root_hdrs = [("Authorization", root_auth.as_str())];

    let (st, pair_body) = post_json(
        addr,
        &root_hdrs,
        "/companion/pair",
        r#"{"device_name":"Hayden iPhone","host_name":"Studio Mac"}"#,
    )
    .await;
    assert_eq!(st, 201, "pair: {pair_body}");
    let comp_tok = serde_json::from_str::<serde_json::Value>(&pair_body).unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();
    let comp_auth = format!("Bearer {comp_tok}");
    let comp_hdrs = [("Authorization", comp_auth.as_str())];

    // 1. Companion iPhone can create a profile and create a proxy in Library.
    let (st, prof_body) =
        post_json(addr, &comp_hdrs, "/profiles", r#"{"name":"iOS Remote"}"#).await;
    assert_eq!(st, 201, "create profile: {prof_body}");
    let pid = serde_json::from_str::<serde_json::Value>(&prof_body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let (st, prx_body) = post_json(
        addr,
        &comp_hdrs,
        "/proxies",
        r#"{"name":"NYC SOCKS","kind":"socks5","host":"127.0.0.1","port":1080,"socks_remote_dns":true}"#,
    )
    .await;
    assert_eq!(st, 201, "create proxy: {prx_body}");

    // 2. Companion iPhone can run WAF token purge on a stopped profile without exposing login cookies.
    let (st, purge_body) = post_json(
        addr,
        &comp_hdrs,
        &format!("/profiles/{pid}/cookies/purge-waf"),
        "{}",
    )
    .await;
    assert_eq!(st, 200, "purge waf: {purge_body}");

    // 3. Companion iPhone is admitted to /archives/inspect (400/404 for bad path, NOT 403).
    let (st, _) = post_json(
        addr,
        &comp_hdrs,
        "/archives/inspect",
        r#"{"path":"missing.zip"}"#,
    )
    .await;
    assert_ne!(
        st, 403,
        "archives/inspect must be admitted for paired iPhone"
    );

    // 4. Companion iPhone is STILL strictly blocked (403) from deleting profiles or exporting raw cookies!
    let client = reqwest::Client::new();
    let del_res = client
        .delete(format!("http://{addr}/profiles/{pid}"))
        .header("Authorization", &comp_auth)
        .send()
        .await
        .unwrap();
    assert_eq!(del_res.status(), 403);

    let export_cookies_res = client
        .get(format!("http://{addr}/profiles/{pid}/cookies/export"))
        .header("Authorization", &comp_auth)
        .send()
        .await
        .unwrap();
    assert_eq!(export_cookies_res.status(), 403);

    handle.shutdown().await;
}

#[tokio::test]
async fn multi_node_scoped_pairing_snapshot_etag_idempotent_queue_and_stateless_diagnostics() {
    let (handle, root_token, _dir) = boot().await;
    let addr = handle.local_addr();
    let root_auth = format!("Bearer {root_token}");
    let root_hdrs = [("Authorization", root_auth.as_str())];

    // 1. Mint a Full Operator companion token with custom node_name & scopes.
    let (st, pair_body) = post_json(
        addr,
        &root_hdrs,
        "/companion/pair",
        r#"{"device_name":"Carry iPhone","node_name":"Mini-PC Node","scopes":["full"]}"#,
    )
    .await;
    assert_eq!(st, 201, "pair: {pair_body}");
    let pair_json: serde_json::Value = serde_json::from_str(&pair_body).unwrap();
    let node_id = pair_json["node_id"].as_str().unwrap().to_string();
    assert!(node_id.starts_with("node_"));
    assert_eq!(pair_json["node_name"], "Mini-PC Node");
    let full_tok = pair_json["token"].as_str().unwrap().to_string();
    let uri = pair_json["pairing_uri"].as_str().unwrap();
    assert!(uri.contains(&format!("node_id={node_id}")));
    assert!(uri.contains("scopes="));

    let full_auth = format!("Bearer {full_tok}");
    let full_hdrs = [("Authorization", full_auth.as_str())];

    // 2. GET /node/info returns node identity + granted scopes.
    let (st, info_body) = get(addr, &full_hdrs, "/node/info").await;
    assert_eq!(st, 200, "node info: {info_body}");
    let info_json: serde_json::Value = serde_json::from_str(&info_body).unwrap();
    assert_eq!(info_json["node_id"], node_id);
    assert_eq!(info_json["node_name"], "Mini-PC Node");

    // 3. POST /companion/queue/drain applies CreateProfile once and deduplicates retries!
    let drain_payload = r##"{
        "actions": [
            {
                "action_id": "carry_act_1001",
                "kind": "create_profile",
                "spec": { "name": "Queued On Subway", "color": "#7496FF" }
            }
        ]
    }"##;
    let (st1, drain1) = post_json(addr, &full_hdrs, "/companion/queue/drain", drain_payload).await;
    assert_eq!(st1, 200, "drain1: {drain1}");
    let d1: serde_json::Value = serde_json::from_str(&drain1).unwrap();
    assert_eq!(d1["applied_count"], 1);
    assert_eq!(d1["outcomes"][0]["status"], "applied");

    let (st2, drain2) = post_json(addr, &full_hdrs, "/companion/queue/drain", drain_payload).await;
    assert_eq!(st2, 200, "drain2: {drain2}");
    let d2: serde_json::Value = serde_json::from_str(&drain2).unwrap();
    assert_eq!(d2["deduped_count"], 1);
    assert_eq!(d2["outcomes"][0]["status"], "deduped_replay");

    // 4. GET /companion/snapshot returns full workspace + 304 Not Modified on matching since_sha256.
    let (st_snap, snap_body) = get(addr, &full_hdrs, "/companion/snapshot").await;
    assert_eq!(st_snap, 200, "snapshot: {snap_body}");
    let snap: serde_json::Value = serde_json::from_str(&snap_body).unwrap();
    assert_eq!(snap["profiles"].as_array().unwrap().len(), 1);
    let sha = snap["snapshot_sha256"].as_str().unwrap();

    let (st_304, _) = get(
        addr,
        &full_hdrs,
        &format!("/companion/snapshot?since_sha256={sha}"),
    )
    .await;
    assert_eq!(st_304, 304);

    // 5. Mint a `readonly` companion token and verify it can read snapshot & run stateless
    //    coherence diagnostics, but is strictly forbidden from mutating profiles via queue drain!
    let (st_ro, ro_pair) = post_json(
        addr,
        &root_hdrs,
        "/companion/pair",
        r#"{"device_name":"ReadOnly iPad","scopes":["readonly"]}"#,
    )
    .await;
    assert_eq!(st_ro, 201);
    let ro_tok = serde_json::from_str::<serde_json::Value>(&ro_pair).unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();
    let ro_auth = format!("Bearer {ro_tok}");
    let ro_hdrs = [("Authorization", ro_auth.as_str())];

    let (_, ro_drain) = post_json(
        addr,
        &ro_hdrs,
        "/companion/queue/drain",
        r#"{"actions":[{"action_id":"ro_attempt_1","kind":"create_profile","spec":{"name":"Blocked"}}]}"#,
    )
    .await;
    let ro_d: serde_json::Value = serde_json::from_str(&ro_drain).unwrap();
    assert_eq!(ro_d["outcomes"][0]["status"], "forbidden");

    let profile_json = &snap["profiles"][0];
    let diag_req = serde_json::json!({ "profile": profile_json }).to_string();
    let (st_diag, diag_body) =
        post_json(addr, &ro_hdrs, "/diagnostics/coherence/evaluate", &diag_req).await;
    assert_eq!(st_diag, 200, "stateless coherence: {diag_body}");
    let diag_val: serde_json::Value = serde_json::from_str(&diag_body).unwrap();
    assert!(diag_val["score"].as_f64().is_some());

    handle.shutdown().await;
}

#[tokio::test]
async fn http_idempotency_key_replays_once_rejects_reuse_and_isolates_principals() {
    let (handle, root_token, dir) = boot().await;
    let addr = handle.local_addr();
    let root_auth = format!("Bearer {root_token}");
    let root_hdrs = [("Authorization", root_auth.as_str())];

    let (st, pair_body) = post_json(
        addr,
        &root_hdrs,
        "/companion/pair",
        r#"{"device_name":"iPhone 16 Pro","node_name":"Home Mini","scopes":["full"]}"#,
    )
    .await;
    assert_eq!(st, 201);
    let pair_json: serde_json::Value = serde_json::from_str(&pair_body).unwrap();
    assert!(pair_json["pairing_uri"]
        .as_str()
        .unwrap()
        .contains("node_name=Home%20Mini"));
    let comp_tok = pair_json["token"].as_str().unwrap().to_string();
    let comp_auth = format!("Bearer {comp_tok}");

    let client = reqwest::Client::new();
    let idem_key = "6F1C2A4E-9B0D-4C55-8E1F-2D7A3B9C0E11";

    // 1. First write with Idempotency-Key runs handler (201 Created, no Idempotent-Replay header).
    let res1 = client
        .post(format!("http://{addr}/profiles"))
        .header("Authorization", &comp_auth)
        .header("Content-Type", "application/json")
        .header("Idempotency-Key", idem_key)
        .body(r#"{"name":"Subway Replay Profile"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(res1.status(), 201);
    assert!(res1.headers().get("idempotent-replay").is_none());
    let body1 = res1.text().await.unwrap();
    let prof1_id = serde_json::from_str::<serde_json::Value>(&body1).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // 2. Duplicate replay with same Idempotency-Key returns stored 201 + body + Idempotent-Replay: true
    //    WITHOUT creating a second profile!
    let res2 = client
        .post(format!("http://{addr}/profiles"))
        .header("Authorization", &comp_auth)
        .header("Content-Type", "application/json")
        .header("Idempotency-Key", idem_key)
        .body(r#"{"name":"Subway Replay Profile"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(res2.status(), 201);
    assert_eq!(
        res2.headers()
            .get("idempotent-replay")
            .unwrap()
            .to_str()
            .unwrap(),
        "true"
    );
    let body2 = res2.text().await.unwrap();
    assert_eq!(body1, body2);

    let (_, list_body) = get(
        addr,
        &[("Authorization", comp_auth.as_str())],
        "/profiles",
    )
    .await;
    let profiles: Vec<serde_json::Value> = serde_json::from_str(&list_body).unwrap();
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0]["id"].as_str().unwrap(), prof1_id);

    // 3. Reusing the same Idempotency-Key on a different path or method returns 422 idempotency_key_reused.
    let res_reused = client
        .patch(format!("http://{addr}/profiles/{prof1_id}"))
        .header("Authorization", &comp_auth)
        .header("Content-Type", "application/json")
        .header("Idempotency-Key", idem_key)
        .body(r#"{"name":"Wrong Reuse"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(res_reused.status(), 422);
    let err_reused: serde_json::Value = res_reused.json().await.unwrap();
    assert_eq!(err_reused["error"], "idempotency_key_reused");

    // 4. In-flight guard returns 409 idempotency_in_flight while active, and persists to disk on completion.
    let reloaded = super::idempotency::IdempotencyStore::new(dir.path());
    let token_id = pair_json["token_id"].as_str().unwrap();
    match reloaded.begin(&format!("tok:{token_id}"), idem_key, "POST", "/profiles") {
        super::idempotency::BeginOutcome::Replay(stored) => {
            assert_eq!(stored.status.as_u16(), 201);
        }
        _ => panic!("expected persisted replay entry after reload"),
    }
    let guard = match reloaded.begin("root", "inflight-k1", "POST", "/profiles") {
        super::idempotency::BeginOutcome::Proceed(g) => g,
        _ => panic!("expected Proceed"),
    };
    assert!(matches!(
        reloaded.begin("root", "inflight-k1", "POST", "/profiles"),
        super::idempotency::BeginOutcome::InFlight
    ));
    drop(guard);
    assert!(matches!(
        reloaded.begin("root", "inflight-k1", "POST", "/profiles"),
        super::idempotency::BeginOutcome::Proceed(_)
    ));

    handle.shutdown().await;
}
