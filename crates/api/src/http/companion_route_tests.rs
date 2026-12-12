use super::tests::{boot, get, TempDir};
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
    let agents = Arc::new(crate::runtime::Runtime::new(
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

    // 1. Mint a Full Operator companion token with custom node_name & default scopes.
    let (st, pair_body) = post_json(
        addr,
        &root_hdrs,
        "/companion/pair",
        r#"{"device_name":"Carry iPhone","node_name":"Mini-PC Node"}"#,
    )
    .await;
    assert_eq!(st, 201, "pair: {pair_body}");
    let pair_json: serde_json::Value = serde_json::from_str(&pair_body).unwrap();
    let node_id = pair_json["node_id"].as_str().unwrap().to_string();
    assert!(!node_id.is_empty() && !node_id.starts_with("n-"));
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
        r#"{"device_name":"ReadOnly iPad","scopes":["observe","fingerprint"]}"#,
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
        r#"{"device_name":"iPhone 16 Pro","node_name":"Home Mini"}"#,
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

    let (_, list_body) = get(addr, &[("Authorization", comp_auth.as_str())], "/profiles").await;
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

// ===========================================================================
// `docs/hollow-server-spec.md` §6 — All 8 Required Server & Vector Tests
// ===========================================================================

#[test]
fn spec_test_1_mailbox_key_derivation_and_golden_vectors() {
    let raw = include_str!("../../../../docs/mailbox-vectors.json");
    let vec: serde_json::Value = serde_json::from_str(raw).unwrap();

    let master =
        hollow_store::MasterKey::from_hex(vec["master_key_hex"].as_str().unwrap()).unwrap();
    let mbx_key = hollow_store::derive_mailbox_key(&master);
    assert_eq!(mbx_key.to_hex(), vec["mailbox_key_hex"].as_str().unwrap());

    let box_ = hollow_store::SecretBox::new(&mbx_key);

    let msg_aad = vec["message"]["aad"].as_str().unwrap();
    let msg_ct = vec["message"]["ciphertext"].as_str().unwrap();
    let msg_pt = vec["message"]["plaintext"].as_str().unwrap();
    assert_eq!(box_.open(msg_aad, msg_ct).unwrap(), msg_pt);
    assert!(box_
        .open("hollow-mailbox-v1|t_demo|node_mini|ph_7f3a|2", msg_ct)
        .is_err());
    assert!(box_
        .open("hollow-mailbox-v1|t_other|node_mini|ph_7f3a|1", msg_ct)
        .is_err());

    let rcpt_aad = vec["receipts"]["aad"].as_str().unwrap();
    let rcpt_ct = vec["receipts"]["ciphertext"].as_str().unwrap();
    let rcpt_pt = vec["receipts"]["plaintext"].as_str().unwrap();
    assert_eq!(box_.open(rcpt_aad, rcpt_ct).unwrap(), rcpt_pt);
    assert!(box_
        .open(
            "hollow-mailbox-v1|t_demo|phone|ph_7f3a|other_node|receipts",
            rcpt_ct
        )
        .is_err());
}

#[tokio::test]
async fn spec_test_2_pair_request_scopes_and_mailbox_uri() {
    let (handle, root_token, dir) = boot().await;
    let addr = handle.local_addr();
    let root_auth = format!("Bearer {root_token}");
    let root_hdrs = [("Authorization", root_auth.as_str())];

    // 1. `scopes` absent -> today's 8-scope default set, plus `mailbox: false, mailbox_reason: "cloud_not_configured"`.
    let (st_def, def_body) = post_json(
        addr,
        &root_hdrs,
        "/companion/pair",
        r#"{"device_name":"Default Phone"}"#,
    )
    .await;
    assert_eq!(st_def, 201, "{def_body}");
    let def_json: serde_json::Value = serde_json::from_str(&def_body).unwrap();
    let def_scopes: Vec<String> = serde_json::from_value(def_json["scopes"].clone()).unwrap();
    assert_eq!(
        def_scopes,
        vec![
            "observe",
            "session_act",
            "run_tasks",
            "run_playbooks",
            "run_batches",
            "manage_profiles",
            "manage_proxies",
            "fingerprint"
        ]
    );
    assert_eq!(def_json["mailbox"], false);
    assert_eq!(def_json["mailbox_reason"], "cloud_not_configured");

    // 2. `["run_tasks"]` -> `observe` + `run_tasks`, and URI `scopes=` equals minted token capabilities!
    let (st_sub, sub_body) = post_json(
        addr,
        &root_hdrs,
        "/companion/pair",
        r#"{"device_name":"Tasks Phone","scopes":["run_tasks"]}"#,
    )
    .await;
    assert_eq!(st_sub, 201, "{sub_body}");
    let sub_json: serde_json::Value = serde_json::from_str(&sub_body).unwrap();
    let sub_scopes: Vec<String> = serde_json::from_value(sub_json["scopes"].clone()).unwrap();
    assert_eq!(sub_scopes, vec!["observe", "run_tasks"]);

    let uri = sub_json["pairing_uri"].as_str().unwrap();
    let uri_scopes_raw = uri
        .split('?')
        .nth(1)
        .unwrap()
        .split('&')
        .find_map(|kv| kv.strip_prefix("scopes="))
        .unwrap()
        .replace("%2C", ",");
    assert_eq!(uri_scopes_raw, sub_scopes.join(","));

    // Verify against actual minted ScopedTokenRecord in `/auth/tokens`.
    let (_, tokens_body) = get(addr, &root_hdrs, "/auth/tokens").await;
    let tokens: Vec<serde_json::Value> = serde_json::from_str(&tokens_body).unwrap();
    let tok_id = sub_json["token_id"].as_str().unwrap();
    let rec = tokens.iter().find(|t| t["id"] == tok_id).unwrap();
    assert_eq!(rec["capabilities"]["observe"], true);
    assert_eq!(rec["capabilities"]["run_tasks"], true);
    assert_eq!(rec["capabilities"]["manage_profiles"], false);
    assert_eq!(rec["capabilities"]["session_act"], false);

    // 3. `["bogus"]` -> 400 `unknown_scope`.
    let (st_bogus, bogus_body) = post_json(
        addr,
        &root_hdrs,
        "/companion/pair",
        r#"{"device_name":"Bad Phone","scopes":["bogus"]}"#,
    )
    .await;
    assert_eq!(st_bogus, 400);
    let bogus_json: serde_json::Value = serde_json::from_str(&bogus_body).unwrap();
    assert_eq!(bogus_json["error"], "unknown_scope");
    assert_eq!(bogus_json["scope"], "bogus");

    // 4. `[]` -> 400 `empty_scopes`.
    let (st_empty, empty_body) = post_json(
        addr,
        &root_hdrs,
        "/companion/pair",
        r#"{"device_name":"Empty Phone","scopes":[]}"#,
    )
    .await;
    assert_eq!(st_empty, 400);
    let empty_json: serde_json::Value = serde_json::from_str(&empty_body).unwrap();
    assert_eq!(empty_json["error"], "empty_scopes");

    // 5. Configure Cloud Vault (`local_folder`) -> `mailbox: true` and `&mailbox=<base64url>` included!
    let vault_dir = dir.path().join("vault_cloud");
    std::fs::create_dir_all(&vault_dir).unwrap();
    let (_, gen_key_body) = post_json(addr, &root_hdrs, "/cloud-sync/generate-key", "{}").await;
    let vk = serde_json::from_str::<serde_json::Value>(&gen_key_body).unwrap()["secret_key"]
        .as_str()
        .unwrap()
        .to_string();
    let cfg_payload = serde_json::json!({
        "enabled": true,
        "provider": "local_folder",
        "tenant_id": "t_spec_demo",
        "local_folder_path": vault_dir.to_string_lossy(),
        "vault_secret_key": vk,
        "passphrase": "spec-test-passphrase-123",
    })
    .to_string();
    let (st_cfg, cfg_resp) =
        put_json_req(addr, &root_hdrs, "/cloud-sync/config", &cfg_payload).await;
    assert_eq!(st_cfg, 200, "{cfg_resp}");

    let (st_mbx, mbx_body) = post_json(
        addr,
        &root_hdrs,
        "/companion/pair",
        r#"{"device_name":"Cloud Phone","scopes":["observe","manage_profiles"]}"#,
    )
    .await;
    assert_eq!(st_mbx, 201, "{mbx_body}");
    let mbx_json: serde_json::Value = serde_json::from_str(&mbx_body).unwrap();
    assert_eq!(mbx_json["mailbox"], true);
    let mbx_uri = mbx_json["pairing_uri"].as_str().unwrap();
    let mbx_b64 = mbx_uri
        .split('&')
        .find_map(|kv| kv.strip_prefix("mailbox="))
        .expect("mailbox= query param present");
    let mbx_decoded: serde_json::Value =
        serde_json::from_slice(&super::idempotency::base64url_decode(mbx_b64).unwrap()).unwrap();
    assert_eq!(mbx_decoded["v"], 1);
    assert_eq!(mbx_decoded["tenant"], "t_spec_demo");
    assert_eq!(mbx_decoded["node"], mbx_json["node_id"]);
    assert_eq!(mbx_decoded["device"], mbx_json["device_id"]);
    assert_eq!(mbx_decoded["key"].as_str().unwrap().len(), 64);
    assert!(mbx_decoded["endpoint"]
        .as_str()
        .unwrap()
        .starts_with("https://"));

    handle.shutdown().await;
}

#[test]
fn spec_test_3_node_json_created_once_adopts_cloud_device_id_and_survives_restart() {
    let dir = TempDir::new();
    let cloud_cfg = serde_json::json!({
        "enabled": true,
        "tenant_id": "t_adopt",
        "device_id": "5b0d2c8e-0f6a-4c1e-9d55-3e2a7b1c9f00",
        "device_name": "Mini Server"
    });
    std::fs::write(
        dir.path().join("cloud-sync.json"),
        serde_json::to_vec(&cloud_cfg).unwrap(),
    )
    .unwrap();

    let meta1 =
        crate::node::NodeMetadata::load_or_init(dir.path(), crate::node::NodeRole::Headless);
    assert_eq!(meta1.v, 1);
    assert_eq!(meta1.node_id, "5b0d2c8e-0f6a-4c1e-9d55-3e2a7b1c9f00");
    assert!(meta1.always_on);
    assert!(!meta1.node_id.starts_with("n-"));

    // Restart with a completely different tunnel URL -> `node.json` `node_id` is unchanged!
    std::env::set_var(
        "HOLLOW_TUNNEL_URL",
        "https://new-quick-url.trycloudflare.com",
    );
    let meta2 =
        crate::node::NodeMetadata::load_or_init(dir.path(), crate::node::NodeRole::Headless);
    std::env::remove_var("HOLLOW_TUNNEL_URL");
    assert_eq!(meta2.node_id, meta1.node_id);
}

#[test]
fn spec_test_4_worker_start_cursor_matches_pairing_vectors() {
    let raw = include_str!("../../../../docs/pairing-vectors.json");
    let vec: serde_json::Value = serde_json::from_str(raw).unwrap();
    let cases = vec["worker_start_cursor"].as_array().unwrap();
    assert!(!cases.is_empty());

    for c in cases {
        let label = c["case"].as_str().unwrap();
        let lc = c["local_cursor"].as_i64();
        let ra = c["receipts_acked"].as_i64();
        let expected_start = c["start"].as_i64().unwrap();
        let reads_desc = c["reads"].as_str().unwrap();

        let (start, needs_rewrite) = crate::mailbox_worker::compute_worker_start_cursor(lc, ra);
        assert_eq!(start, expected_start, "case `{label}` start mismatch");
        assert!(
            reads_desc.starts_with(&format!("seq {}", start + 1)),
            "case `{label}` reads mismatch: {reads_desc}"
        );
        assert_eq!(
            needs_rewrite,
            reads_desc.contains("rewrite receipts"),
            "case `{label}` rewrite flag mismatch"
        );
    }
}

struct MailboxTestHarness {
    _dir: TempDir,
    vault_dir: std::path::PathBuf,
    service: Arc<Service>,
    cloud_sync: Arc<crate::cloud_sync::CloudSyncCoordinator>,
    router: axum::Router,
    tenant_id: String,
    node_id: String,
    device_id: String,
    token_str: String,
    mbx_box: hollow_store::SecretBox,
}

impl MailboxTestHarness {
    async fn setup(_tag: &str) -> Self {
        let dir = TempDir::new();
        let vault_dir = dir.path().join("cloud_vault");
        std::fs::create_dir_all(&vault_dir).unwrap();

        let key = hollow_store::MasterKey::generate();
        let secrets = Arc::new(hollow_store::SecretBox::new(&key));
        let conn = hollow_store::open(&dir.path().join("hollow.db"), &secrets).unwrap();
        let appearance = Arc::new(crate::appearance::Appearance::load(dir.path()));
        let service = Arc::new(Service::new(conn, secrets, appearance));
        let launcher = Arc::new(Launcher::new(dir.path()));
        let agents = Arc::new(crate::runtime::Runtime::new(
            launcher.clone(),
            service.clone(),
            dir.path(),
        ));
        let auth = Arc::new(crate::auth::Auth::new("test-root-token".into(), 8787));
        let router = super::router(service.clone(), auth, launcher, agents.clone());

        let meta =
            crate::node::NodeMetadata::load_or_init(dir.path(), crate::node::NodeRole::Headless);
        let node_id = meta.node_id.clone();

        let cloud_sync = agents.cloud_sync().clone();
        let vk = cloud_sync.generate_secret_key().secret_key;
        let tenant_id = "t_worker_test".to_string();
        cloud_sync
            .update_config(crate::cloud_sync::CloudSyncConfigInput {
                enabled: true,
                provider: crate::cloud_sync::CloudSyncProvider::LocalFolder,
                tenant_id: tenant_id.clone(),
                local_folder_path: Some(vault_dir.to_string_lossy().to_string()),
                vault_secret_key: Some(vk),
                passphrase: Some("worker-spec-passphrase-123".into()),
                ..Default::default()
            })
            .await
            .unwrap();

        let (_, mbx_box) = cloud_sync.unlock_worker_mailbox().unwrap().unwrap();

        let device_id = "ph_test01".to_string();
        let caps = crate::node::parse_strict_companion_scopes(None).unwrap();
        let minted = service
            .mint_companion_device_token(
                &device_id,
                "Test iPhone",
                ScopedTokenInput {
                    name: "ios-companion:Test iPhone".into(),
                    capabilities: caps,
                    allowed_profiles: Vec::new(),
                    rate_limit_per_min: Some(180),
                    ttl_seconds: Some(86_400),
                },
            )
            .await
            .unwrap();

        Self {
            _dir: dir,
            vault_dir,
            service,
            cloud_sync,
            router,
            tenant_id,
            node_id,
            device_id,
            token_str: minted.token,
            mbx_box,
        }
    }

    fn new_worker(&self) -> Arc<crate::mailbox_worker::MailboxWorker> {
        crate::mailbox_worker::MailboxWorker::new(
            self._dir.path().to_path_buf(),
            self.node_id.clone(),
            self.service.clone(),
            self.cloud_sync.clone(),
            self.router.clone(),
        )
    }

    async fn put_phone_message(
        &self,
        seq: i64,
        action_id: &str,
        idempotency_key: &str,
        method: &str,
        path: &str,
        json_body: Option<&str>,
    ) {
        let body_b64 = json_body.map(|b| super::idempotency::base64url_encode(b.as_bytes()));
        let msg = crate::mailbox_worker::SpecMailboxMessage {
            v: 1,
            action_id: action_id.to_string(),
            idempotency_key: idempotency_key.to_string(),
            kind: "profile_op".into(),
            method: method.to_string(),
            path: path.to_string(),
            body: body_b64,
            created_at: hollow_store::now_rfc3339(),
            device: self.device_id.clone(),
            seq,
        };
        let pt = serde_json::to_string(&msg).unwrap();
        let aad = crate::mailbox_worker::message_aad(
            &self.tenant_id,
            &self.node_id,
            &self.device_id,
            seq,
        );
        let ct = self.mbx_box.seal(&aad, &pt).unwrap();
        let env = crate::mailbox_worker::SpecMailboxEnvelope {
            format: "hollow-mailbox-v1".into(),
            tenant_id: self.tenant_id.clone(),
            node_id: self.node_id.clone(),
            device_id: self.device_id.clone(),
            seq: Some(seq),
            sent_at: hollow_store::now_rfc3339(),
            ciphertext: ct,
        };
        let key = crate::mailbox_worker::message_object_key(&self.node_id, &self.device_id, seq);
        self.cloud_sync
            .write_mailbox_raw(&key, &serde_json::to_vec(&env).unwrap())
            .await
            .unwrap();
    }

    async fn read_decrypted_receipts(&self) -> crate::mailbox_worker::SpecMailboxReceipts {
        let key = crate::mailbox_worker::receipts_object_key(&self.device_id, &self.node_id);
        let raw = self
            .cloud_sync
            .read_mailbox_raw(&key)
            .await
            .unwrap()
            .expect("receipts object must exist");
        let env: crate::mailbox_worker::SpecMailboxEnvelope = serde_json::from_slice(&raw).unwrap();
        let aad =
            crate::mailbox_worker::receipts_aad(&self.tenant_id, &self.device_id, &self.node_id);
        let pt = self.mbx_box.open(&aad, &env.ciphertext).unwrap();
        serde_json::from_str(&pt).unwrap()
    }
}

#[tokio::test]
async fn spec_test_5_worker_crash_points_after_step_3_4_and_5_run_once_with_single_receipt() {
    use crate::mailbox_worker::CrashStopPoint;
    let h = MailboxTestHarness::setup("mbx-crash-points").await;

    // Case A: Crash right after Step 3 (handler ran + mailbox_done written, before receipts PUT).
    h.put_phone_message(
        1,
        "act_crash_step3",
        "idem_crash_step3",
        "POST",
        "/profiles",
        Some(r#"{"name":"Profile Crash 3"}"#),
    )
    .await;
    let w1 = h.new_worker();
    w1.poll_once_with_fault(Some(CrashStopPoint::AfterStep3HandlerRun))
        .await
        .unwrap();
    drop(w1);

    let w2 = h.new_worker();
    w2.poll_once().await.unwrap();

    // Case B: Crash right after Step 4 (receipts PUT with acked_seq=2, before local cursor saved).
    h.put_phone_message(
        2,
        "act_crash_step4",
        "idem_crash_step4",
        "POST",
        "/profiles",
        Some(r#"{"name":"Profile Crash 4"}"#),
    )
    .await;
    w2.poll_once_with_fault(Some(CrashStopPoint::AfterStep4ReceiptsPut))
        .await
        .unwrap();
    drop(w2);

    let w3 = h.new_worker();
    w3.poll_once().await.unwrap();

    // Case C: Crash right after Step 5 (local cursor=3 saved, before message DELETE).
    h.put_phone_message(
        3,
        "act_crash_step5",
        "idem_crash_step5",
        "POST",
        "/profiles",
        Some(r#"{"name":"Profile Crash 5"}"#),
    )
    .await;
    w3.poll_once_with_fault(Some(CrashStopPoint::AfterStep5LocalCursorSave))
        .await
        .unwrap();
    drop(w3);

    let w4 = h.new_worker();
    w4.poll_once().await.unwrap();

    // Verify each of the 3 actions ran AT MOST ONCE (3 profiles total, never 4/5/6).
    let profiles = h.service.list_profiles().await.unwrap();
    assert_eq!(profiles.len(), 3, "each action must execute exactly once");

    // Verify receipts end up with `acked_seq == 3` and exactly one receipt per `(action_id, seq)`.
    let receipts = h.read_decrypted_receipts().await;
    assert_eq!(receipts.acked_seq, 3);
    assert_eq!(receipts.receipts.len(), 3);
    assert_eq!(receipts.receipts[0].action_id, "act_crash_step3");
    assert_eq!(receipts.receipts[0].seq, 1);
    assert_eq!(receipts.receipts[1].action_id, "act_crash_step4");
    assert_eq!(receipts.receipts[1].seq, 2);
    assert_eq!(receipts.receipts[2].action_id, "act_crash_step5");
    assert_eq!(receipts.receipts[2].seq, 3);

    // Verify all 3 message objects were cleaned up from cloud storage.
    for seq in 1..=3 {
        let key = crate::mailbox_worker::message_object_key(&h.node_id, &h.device_id, seq);
        assert!(
            h.cloud_sync.read_mailbox_raw(&key).await.unwrap().is_none(),
            "message {seq} should have been deleted"
        );
    }
    let _ = &h.vault_dir;
}

#[tokio::test]
async fn spec_test_6_replay_mapping_stored_2xx_is_duplicate_and_stored_422_is_failed() {
    use tower::ServiceExt;
    let h = MailboxTestHarness::setup("mbx-replay-map").await;

    // Pre-seed IdempotencyStore under this companion token:
    // 1) A stored 201 Created response for `idem_pre_201`.
    let req_201 = axum::http::Request::builder()
        .method("POST")
        .uri("/profiles")
        .header("Host", "127.0.0.1:8787")
        .header("Authorization", format!("Bearer {}", h.token_str))
        .header("Content-Type", "application/json")
        .header("Idempotency-Key", "idem_pre_201")
        .body(axum::body::Body::from(
            r#"{"name":"Already Created Online"}"#,
        ))
        .unwrap();
    let resp_201 = h.router.clone().oneshot(req_201).await.unwrap();
    assert_eq!(resp_201.status().as_u16(), 201);

    // 2) A stored 422 Unprocessable Entity response for `idem_pre_422`.
    let req_422 = axum::http::Request::builder()
        .method("POST")
        .uri("/profiles")
        .header("Host", "127.0.0.1:8787")
        .header("Authorization", format!("Bearer {}", h.token_str))
        .header("Content-Type", "application/json")
        .header("Idempotency-Key", "idem_pre_422")
        .body(axum::body::Body::from(r#"{"name":12345}"#))
        .unwrap();
    let resp_422 = h.router.clone().oneshot(req_422).await.unwrap();
    assert_eq!(resp_422.status().as_u16(), 422);

    // Now send both through the Encrypted Mailbox with unseen `action_id`s:
    h.put_phone_message(
        1,
        "act_replay_201",
        "idem_pre_201",
        "POST",
        "/profiles",
        Some(r#"{"name":"Already Created Online"}"#),
    )
    .await;
    h.put_phone_message(
        2,
        "act_replay_422",
        "idem_pre_422",
        "POST",
        "/profiles",
        Some(r#"{"name":12345}"#),
    )
    .await;

    let worker = h.new_worker();
    worker.poll_once().await.unwrap();

    let receipts = h.read_decrypted_receipts().await;
    assert_eq!(receipts.receipts.len(), 2);
    // Stored 2xx replay -> `duplicate`
    assert_eq!(receipts.receipts[0].action_id, "act_replay_201");
    assert_eq!(receipts.receipts[0].status, "duplicate");
    assert_eq!(receipts.receipts[0].http_status, Some(201));
    // Stored 422 replay -> `failed` (NEVER `duplicate`!)
    assert_eq!(receipts.receipts[1].action_id, "act_replay_422");
    assert_eq!(receipts.receipts[1].status, "failed");
    assert_eq!(receipts.receipts[1].http_status, Some(422));

    assert_eq!(h.service.list_profiles().await.unwrap().len(), 1);
}

#[tokio::test]
async fn spec_test_7_manual_retry_same_action_id_with_new_idempotency_key_after_failed_runs_again()
{
    let h = MailboxTestHarness::setup("mbx-manual-retry").await;

    // seq=1 fails (422 invalid JSON type) -> NOT recorded in `mailbox_done`.
    h.put_phone_message(
        1,
        "act_manual_retry",
        "idem_try_1",
        "POST",
        "/profiles",
        Some(r#"{"name":false}"#),
    )
    .await;
    let worker = h.new_worker();
    worker.poll_once().await.unwrap();

    let r1 = h.read_decrypted_receipts().await;
    assert_eq!(r1.receipts.len(), 1);
    assert_eq!(r1.receipts[0].status, "failed");

    // seq=2 reuses the SAME `action_id` with a NEW `idempotency_key` -> runs again and succeeds!
    h.put_phone_message(
        2,
        "act_manual_retry",
        "idem_try_2",
        "POST",
        "/profiles",
        Some(r#"{"name":"Recovered On Manual Retry"}"#),
    )
    .await;
    worker.poll_once().await.unwrap();

    let r2 = h.read_decrypted_receipts().await;
    assert_eq!(r2.acked_seq, 2);
    assert_eq!(r2.receipts.len(), 2);
    assert_eq!(r2.receipts[1].action_id, "act_manual_retry");
    assert_eq!(r2.receipts[1].seq, 2);
    assert_eq!(r2.receipts[1].status, "done");
    assert_eq!(r2.receipts[1].http_status, Some(201));

    let profiles = h.service.list_profiles().await.unwrap();
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].name, "Recovered On Manual Retry");
}

#[tokio::test]
async fn spec_test_8_node_wake_404_when_disabled_and_102_byte_magic_packet_when_enabled() {
    // 1. Verify exact 102-byte Wake-on-LAN magic packet layout (`6 × 0xFF` + `16 × MAC`).
    let mac = crate::node::parse_mac_bytes("a4:83:e7:12:34:56").unwrap();
    assert_eq!(mac, [0xa4, 0x83, 0xe7, 0x12, 0x34, 0x56]);
    let pkt = crate::node::build_wol_magic_packet(&mac);
    assert_eq!(pkt.len(), 102);
    assert_eq!(&pkt[..6], &[0xFF; 6]);
    for i in 0..16 {
        assert_eq!(&pkt[6 + i * 6..6 + (i + 1) * 6], &mac);
    }

    // 2. Boot with `HOLLOW_WAKE_RELAY=off` -> `/node/wake` answers 404 `wake_relay_disabled`.
    std::env::set_var("HOLLOW_WAKE_RELAY", "off");
    let (handle, root_token, _dir) = boot().await;
    std::env::remove_var("HOLLOW_WAKE_RELAY");

    let addr = handle.local_addr();
    let root_auth = format!("Bearer {root_token}");
    let root_hdrs = [("Authorization", root_auth.as_str())];

    let (_, pair_body) = post_json(
        addr,
        &root_hdrs,
        "/companion/pair",
        r#"{"device_name":"Wake Phone","scopes":["session_act"]}"#,
    )
    .await;
    let comp_tok = serde_json::from_str::<serde_json::Value>(&pair_body).unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();
    let comp_auth = format!("Bearer {comp_tok}");
    let comp_hdrs = [("Authorization", comp_auth.as_str())];

    let (st_off, off_body) = post_json(
        addr,
        &comp_hdrs,
        "/node/wake",
        r#"{"mac":"a4:83:e7:12:34:56","broadcast":"127.0.0.1"}"#,
    )
    .await;
    assert_eq!(st_off, 404, "{off_body}");
    let off_json: serde_json::Value = serde_json::from_str(&off_body).unwrap();
    assert_eq!(off_json["error"], "wake_relay_disabled");

    // 3. Enable `wake_relay` via `PUT /node/info` -> `/node/wake` validates MAC & returns 202 `{"sent":true}`!
    let (st_put, _) = put_json_req(addr, &root_hdrs, "/node/info", r#"{"wake_relay":true}"#).await;
    assert_eq!(st_put, 200);

    let (st_bad, _) = post_json(addr, &comp_hdrs, "/node/wake", r#"{"mac":"not-a-mac"}"#).await;
    assert_eq!(st_bad, 400);

    let (st_ok, ok_body) = post_json(
        addr,
        &comp_hdrs,
        "/node/wake",
        r#"{"mac":"a4:83:e7:12:34:56","broadcast":"127.0.0.1"}"#,
    )
    .await;
    assert_eq!(st_ok, 202, "{ok_body}");
    let ok_json: serde_json::Value = serde_json::from_str(&ok_body).unwrap();
    assert_eq!(ok_json["sent"], true);

    handle.shutdown().await;
}

async fn put_json_req(
    addr: std::net::SocketAddr,
    headers: &[(&str, &str)],
    path: &str,
    body: &str,
) -> (u16, String) {
    let client = reqwest::Client::new();
    let mut req = client
        .put(format!("http://{addr}{path}"))
        .header("Content-Type", "application/json")
        .body(body.to_string());
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let res = req.send().await.unwrap();
    (res.status().as_u16(), res.text().await.unwrap())
}
