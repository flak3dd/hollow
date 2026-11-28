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
            serde_json::from_str::<serde_json::Value>(&blocked_launch.1).unwrap()["error"],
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

        // 4. POST /proxies/{id}/test must refuse preserve_credentials when host or port changes
        //    so sealed write-only credentials cannot be redirected to another endpoint.
        let redirected = send(
            addr,
            "POST",
            &format!("/proxies/{proxy_id}/test"),
            &auth,
            Some(&serde_json::json!({
                "name": "joefortune",
                "kind": "http",
                "host": "127.0.0.1",
                "port": proxy_port.wrapping_add(1).max(1),
                "preserve_credentials": true
            })),
        )
        .await;
        assert_eq!(redirected.0, 400, "{}", redirected.1);
        assert!(
            redirected.1.contains("different host or port"),
            "expected endpoint-mismatch rejection, got: {}",
            redirected.1
        );

        // 5. POST /proxies/test probes an unsaved draft without storing it.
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

        // 6. GET /proxies/probes returns the persisted latest probe for saved proxies only.
        let probes = send(addr, "GET", "/proxies/probes", &auth, None).await;
        assert_eq!(probes.0, 200, "{}", probes.1);
        let probes_json: serde_json::Value = serde_json::from_str(&probes.1).unwrap();
        assert_eq!(probes_json[&proxy_id]["stage"], "auth");
        assert!(probes_json.get("unsaved").is_none());

        handle.shutdown().await;
    }

    #[tokio::test]
    async fn diagnostics_lifecycle_and_cookie_grading_routes_round_trip() {
        let (handle, token, _dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");

        let created = send(
            addr,
            "POST",
            "/profiles",
            &auth,
            Some(&serde_json::json!({ "name": "lifecycle-audit" })),
        )
        .await;
        assert_eq!(created.0, 201, "{}", created.1);
        let created_json: serde_json::Value = serde_json::from_str(&created.1).unwrap();
        let pid = created_json["id"].as_str().unwrap().to_string();
        assert_eq!(created_json["lifecycle_state"], "quarantined");

        // Running a coherence audit persists a matrix_runs row readable via /coherence/history.
        let audit = send(
            addr,
            "GET",
            &format!("/profiles/{pid}/coherence"),
            &auth,
            None,
        )
        .await;
        assert_eq!(audit.0, 200, "{}", audit.1);

        let history = send(
            addr,
            "GET",
            &format!("/profiles/{pid}/coherence/history?limit=5"),
            &auth,
            None,
        )
        .await;
        assert_eq!(history.0, 200, "{}", history.1);
        let history_rows: serde_json::Value = serde_json::from_str(&history.1).unwrap();
        assert_eq!(history_rows.as_array().unwrap().len(), 1);
        assert_eq!(history_rows[0]["profile_id"], pid);

        // Transition lifecycle to cooldown (30m) and then burned.
        let cooldown = send(
            addr,
            "POST",
            &format!("/profiles/{pid}/lifecycle"),
            &auth,
            Some(&serde_json::json!({
                "state": "cooldown",
                "cooldown_minutes": 30
            })),
        )
        .await;
        assert_eq!(cooldown.0, 200, "{}", cooldown.1);
        let cooldown_json: serde_json::Value = serde_json::from_str(&cooldown.1).unwrap();
        assert_eq!(cooldown_json["lifecycle_state"], "cooldown");
        assert!(cooldown_json["cooldown_until"].is_string());

        let burned = send(
            addr,
            "POST",
            &format!("/profiles/{pid}/lifecycle"),
            &auth,
            Some(&serde_json::json!({ "state": "burned" })),
        )
        .await;
        assert_eq!(burned.0, 200, "{}", burned.1);

        let burned_audit = send(
            addr,
            "GET",
            &format!("/profiles/{pid}/coherence"),
            &auth,
            None,
        )
        .await;
        assert_eq!(burned_audit.0, 200, "{}", burned_audit.1);
        let burned_report: serde_json::Value = serde_json::from_str(&burned_audit.1).unwrap();
        assert_eq!(burned_report["card_term"].as_f64(), Some(0.0));
        assert_eq!(burned_report["score"].as_f64(), Some(0.0));

        // Pre-import cookie jar grader returns readiness grade + sanitized Netscape text.
        let future_exp = (std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 86_400 * 7) as i64;
        let graded = send(
            addr,
            "POST",
            "/cookies/inspect?strip_waf=true",
            &auth,
            Some(&serde_json::json!([
                {
                    "name": "theme_pref",
                    "value": "dark",
                    "domain": "example.com",
                    "path": "/",
                    "expirationDate": future_exp,
                    "session": false,
                    "hostOnly": true,
                    "httpOnly": false,
                    "secure": true,
                    "sameSite": "lax"
                },
                {
                    "name": "cf_clearance",
                    "value": "old_clearance",
                    "domain": ".example.com",
                    "path": "/",
                    "expirationDate": future_exp,
                    "session": false,
                    "hostOnly": false,
                    "httpOnly": true,
                    "secure": true,
                    "sameSite": "no_restriction"
                }
            ])),
        )
        .await;
        assert_eq!(graded.0, 200, "{}", graded.1);
        let graded_json: serde_json::Value = serde_json::from_str(&graded.1).unwrap();
        assert_eq!(graded_json["validCookies"], 2);
        assert_eq!(graded_json["wafTokens"].as_array().unwrap().len(), 1);
        let sanitized = graded_json["sanitizedNetscape"].as_str().unwrap();
        assert!(sanitized.contains("theme_pref"));
        assert!(!sanitized.contains("cf_clearance"));

        handle.shutdown().await;
    }
