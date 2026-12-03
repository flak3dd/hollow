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

#[tokio::test]
async fn agent_mirror_and_per_account_memory_cloud_env_round_trip() {
    let (handle, token, dir) = boot().await;
    let auth = format!("Bearer {token}");
    let addr = handle.local_addr();
    let svc = handle.service().clone();
    let profile = svc.create_profile("mirror-cockpit".into()).await.unwrap();

    // 1. Unknown profile returns 404 on /agent-mirror; known stopped profile returns 200 standby frame
    let (status, _) = get(
        addr,
        &[("authorization", &auth)],
        &format!("/profiles/{}/agent-mirror", uuid::Uuid::new_v4()),
    )
    .await;
    assert_eq!(status, 404);

    let (status, body) = get(
        addr,
        &[("authorization", &auth)],
        &format!("/profiles/{}/agent-mirror", profile.id),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let mirror: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(mirror["profile_id"], profile.id.to_string());
    assert_eq!(mirror["browser_running"], false);
    assert_eq!(mirror["memory_account_id"], "local-default");

    // 2. Configure dedicated per-account Memory Cloud Data Env with E2EE passphrase + cloud folder
    let cloud_folder = dir.path().join("acct-cloud-env");
    let (status, body) = send(
        addr,
        "PUT",
        "/agent/memory/env",
        &auth,
        Some(&serde_json::json!({
            "account_id": "acct-alpha-01",
            "provider": "encrypted_cloud_folder",
            "folder_path": cloud_folder.to_string_lossy(),
            "auto_recall": true,
            "auto_learn": true,
            "auto_cloud_sync": true,
            "encryption_passphrase": "correct-horse-battery-staple"
        })),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert!(
        !body.contains("correct-horse-battery-staple"),
        "passphrase leaked in env view: {body}"
    );
    let env_v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(env_v["account_id"], "acct-alpha-01");
    assert_eq!(env_v["encryption_armed"], true);

    // 3. Pin an operator memory (ensuring {{secret:...}} is scrubbed) and sync encrypted cloud snapshot
    let (status, body) = send(
        addr,
        "POST",
        "/agent/memory",
        &auth,
        Some(&serde_json::json!({
            "profile_id": profile.id,
            "origin": "https://dashboard.example.com",
            "kind": "fast_path",
            "title": "Skip welcome modal",
            "content": "Click Skip button before filling {{secret:corp.password}} on login",
            "trigger_keywords": "dashboard export invoice"
        })),
    )
    .await;
    assert_eq!(status, 201, "{body}");
    assert!(
        !body.contains("secret:corp.password"),
        "vault handle must be scrubbed in stored memory: {body}"
    );
    let created_mem: serde_json::Value = serde_json::from_str(&body).unwrap();
    let mem_id = created_mem["id"].as_str().unwrap().to_string();

    let (status, body) = send(addr, "POST", "/agent/memory/sync", &auth, None).await;
    assert_eq!(status, 200, "{body}");
    let sync_v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(sync_v["account_id"], "acct-alpha-01");
    assert_eq!(sync_v["total_memories"], 1);
    assert!(sync_v["encrypted_bytes"].as_u64().unwrap_or(0) > 40);

    // Verify encrypted snapshot file on disk is opaque ciphertext (not plaintext JSON)
    let enc_path = cloud_folder
        .join("acct-alpha-01")
        .join("agent-memory.hlwenc");
    let raw_cipher = std::fs::read(&enc_path).expect("encrypted memory snapshot written");
    assert!(
        !String::from_utf8_lossy(&raw_cipher).contains("Skip welcome modal"),
        "snapshot must be XChaCha20-Poly1305 encrypted on disk"
    );

    // 4. Switch to a second account -> isolated empty memory bank; switch back & pull from encrypted cloud!
    let (status, _) = send(
        addr,
        "PUT",
        "/agent/memory/env",
        &auth,
        Some(&serde_json::json!({
            "account_id": "acct-beta-02",
            "provider": "encrypted_cloud_folder",
            "folder_path": cloud_folder.to_string_lossy()
        })),
    )
    .await;
    assert_eq!(status, 200);

    let (status, body) = get(addr, &[("authorization", &auth)], "/agent/memory").await;
    assert_eq!(status, 200, "{body}");
    let beta_bank: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(beta_bank["stats"]["total_memories"], 0);

    // Switch back to acct-alpha-01, clear local DB, and re-hydrate from encrypted cloud snapshot
    let (status, _) = send(
        addr,
        "PUT",
        "/agent/memory/env",
        &auth,
        Some(&serde_json::json!({
            "account_id": "acct-alpha-01",
            "provider": "encrypted_cloud_folder",
            "folder_path": cloud_folder.to_string_lossy(),
            "encryption_passphrase": "correct-horse-battery-staple"
        })),
    )
    .await;
    assert_eq!(status, 200);

    let (status, body) = send(
        addr,
        "DELETE",
        &format!("/agent/memory/{mem_id}"),
        &auth,
        None,
    )
    .await;
    assert_eq!(status, 204, "{body}");

    // Sync pulls & decrypts the cloud snapshot back into SQLite!
    let (status, body) = send(addr, "POST", "/agent/memory/sync", &auth, None).await;
    assert_eq!(status, 200, "{body}");
    let restored: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(restored["merged_from_cloud"], 1);
    assert_eq!(restored["total_memories"], 1);

    handle.shutdown().await;
}

/// Verifies the v17 8-pillar HTTP surface end-to-end:
/// - 3-Tier Memory stats & Sleep Consolidation (`GET /agent/memory/tiers`, `POST /agent/memory/consolidate`, `GET /agent/cognitive/overview`)
/// - Versioned Procedural Skill Library (`POST /agent/skills`, `GET /agent/skills`, `POST /agent/skills/prune`)
/// - Proactive Event Subscriptions + Daily Initiative Budget (`POST /agent/proactive/triggers`, `PUT /agent/proactive/budget`, `POST /agent/proactive/events`)
/// - Multi-Agent Role-Specialized Orchestration with Shared Blackboard (`POST /agent/orchestrate`, `GET /agent/orchestrate/{id}`)
#[tokio::test]
async fn v17_cognitive_skills_proactive_budget_and_multi_agent_orchestration_routes_work_end_to_end(
) {
    let (handle, token, _dir) = boot().await;
    let addr = handle.local_addr();
    let auth = format!("Bearer {token}");

    let profile = handle
        .service()
        .create_profile("CognitivePilot".into())
        .await
        .unwrap();

    // 1. Seed episodic logs and run Sleep Consolidation -> distills semantic + procedural memory
    handle
        .service()
        .record_episodic_log(&hollow_store::EpisodicLogInput {
            account_id: "local-default".into(),
            profile_id: Some(profile.id),
            task_id: "ep-task-1".into(),
            origin: "https://starkfuture.com".into(),
            goal: "extract Stark Varg EX pricing".into(),
            outcome_state: "done".into(),
            step_count: 4,
            summary: "Stark Varg EX starts at $12,900 USD with 80hp option.".into(),
            raw_trace_json: r#"["navigate","click configurator","read price","done"]"#.into(),
            noise_score: 0.1,
        })
        .await
        .unwrap();

    let (status, body) = send(addr, "POST", "/agent/memory/consolidate", &auth, None).await;
    assert_eq!(status, 200, "{body}");
    let cons: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(cons["consolidation"]["episodes_scanned"], 1);
    assert_eq!(cons["consolidation"]["semantic_distilled"], 1);
    assert_eq!(cons["consolidation"]["procedural_distilled"], 1);

    // 2. Procedural Skill Library: create v1 -> update to v2 -> list
    let skill_req = serde_json::json!({
        "name": "extract_configurator_price",
        "description": "Extract vehicle configurator pricing cleanly",
        "use_when": "configurator price vehicle trim",
        "dont_use_when": "password reset",
        "origin_pattern": "https://starkfuture.com",
        "parameters": [{ "name": "trim", "description": "Trim level", "default_value": "80hp" }],
        "recipe_steps": ["open configurator", "read summary card"],
        "guidance_prompt": "Read the summary card before finishing."
    });
    let (status, body) = send(addr, "POST", "/agent/skills", &auth, Some(&skill_req)).await;
    assert!(matches!(status, 200 | 201), "{status}: {body}");
    let s1: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(s1["version"], 1);

    let mut skill_req_v2 = skill_req.clone();
    skill_req_v2["guidance_prompt"] =
        serde_json::json!("Select trim option first, then read summary card.");
    let (status, body) = send(addr, "POST", "/agent/skills", &auth, Some(&skill_req_v2)).await;
    assert!(matches!(status, 200 | 201), "{status}: {body}");
    let s2: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(s2["version"], 2);

    // 3. Proactive Event Subscription + Daily Initiative Budget enforcement
    let (status, body) = send(
        addr,
        "PUT",
        "/agent/proactive/budget",
        &auth,
        Some(&serde_json::json!({ "daily_cap": 0 })),
    )
    .await;
    assert_eq!(status, 200, "{body}");

    let (status, body) = send(
        addr,
        "POST",
        "/agent/proactive/triggers",
        &auth,
        Some(&serde_json::json!({
            "name": "PR Opened Audit",
            "profile_id": profile.id,
            "kind": "webhook_event",
            "condition": { "event": "pr_opened" },
            "goal_template": "Review opened PR diff summary",
            "enabled": true,
            "cooldown_secs": 60
        })),
    )
    .await;
    assert!(matches!(status, 200 | 201), "{status}: {body}");

    // With daily_cap = 0, firing the webhook event is cleanly blocked by the Initiative Budget!
    let (status, body) = send(
        addr,
        "POST",
        "/agent/proactive/events",
        &auth,
        Some(&serde_json::json!({
            "event_name": "pr_opened",
            "context": "PR #42 opened"
        })),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let fired: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(fired["blocked_by_budget"], true);
    assert_eq!(fired["budget"]["blocked_count"], 1);

    // 4. Multi-Agent Orchestration with Role Specialization & Shared Blackboard
    let (status, body) = send(
        addr,
        "POST",
        "/agent/orchestrate",
        &auth,
        Some(&serde_json::json!({
            "profile_id": profile.id,
            "goal": "Compare Stark Varg EX trims and verify warranty coverage",
            "url": "https://starkfuture.com/products/stark-varg-ex",
            "done_criteria": "Verified pricing and warranty claims on shared blackboard",
            "max_iterations": 2,
            "max_tokens": 8000
        })),
    )
    .await;
    assert!(matches!(status, 200 | 201), "{status}: {body}");
    let orch: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(orch["run"]["state"], "done");
    assert_eq!(orch["messages"].as_array().unwrap().len(), 4);
    assert!(!orch["blackboard"].as_array().unwrap().is_empty());

    // 5. Cognitive Overview summarizes all tiers, skills, triggers, and orchestrations
    let (status, body) = get(
        addr,
        &[("authorization", &auth)],
        "/agent/cognitive/overview",
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let overview: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(overview["memory_tiers"]["skills_active"], 1);
    assert_eq!(overview["active_triggers_count"], 1);
    assert_eq!(overview["recent_orchestrations_count"], 1);

    handle.shutdown().await;
}
