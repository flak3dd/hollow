use super::tests::*;

#[tokio::test]
async fn cognitive_memory_consolidation_and_skill_library_routes_work_end_to_end() {
    let (handle, token, _dir) = boot().await;
    let auth = format!("Bearer {token}");
    let addr = handle.local_addr();

    // Seed two episodic logs (one noisy 0-step cancellation, one clean 4-step success)
    handle
        .service()
        .record_episodic_log(&hollow_store::EpisodicLogInput {
            account_id: "local-default".into(),
            profile_id: None,
            task_id: "ep-noise".into(),
            origin: "https://starkfuture.com".into(),
            goal: "aborted check".into(),
            outcome_state: "cancelled".into(),
            step_count: 0,
            summary: "cancelled".into(),
            raw_trace_json: "[]".into(),
            noise_score: 0.95,
        })
        .await
        .unwrap();
    handle
        .service()
        .record_episodic_log(&hollow_store::EpisodicLogInput {
            account_id: "local-default".into(),
            profile_id: None,
            task_id: "ep-clean".into(),
            origin: "https://starkfuture.com".into(),
            goal: "check Stark Varg EX pricing".into(),
            outcome_state: "done".into(),
            step_count: 4,
            summary: "Stark Varg EX starts at $12,900 USD.".into(),
            raw_trace_json: r#"["navigate","read","done"]"#.into(),
            noise_score: 0.1,
        })
        .await
        .unwrap();

    // Trigger sleep consolidation via HTTP
    let (status, body) = send(
        addr,
        "POST",
        "/agent/memory/consolidate",
        &auth,
        Some(&serde_json::json!({ "retention_limit": 100 })),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let cons: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(cons["consolidation"]["episodes_scanned"], 2);
    assert_eq!(cons["consolidation"]["noise_discarded"], 1);
    assert_eq!(cons["consolidation"]["semantic_distilled"], 1);
    assert_eq!(cons["memory_tiers"]["episodic_unconsolidated"], 0);
    assert_eq!(cons["memory_tiers"]["semantic_facts"], 1);

    // Create & version a Procedural Skill via HTTP
    let (status, body) = send(
        addr,
        "POST",
        "/agent/skills",
        &auth,
        Some(&serde_json::json!({
            "name": "stark_price_lookup",
            "description": "Extract configurator base price",
            "use_when": "price lookup configurator",
            "dont_use_when": "checkout payment",
            "origin_pattern": "https://starkfuture.com",
            "parameters": [{"name": "currency", "description": "Currency", "default_value": "USD"}],
            "recipe_steps": ["open configurator", "read price block"],
            "guidance_prompt": "Read price container directly before done."
        })),
    )
    .await;
    assert!(matches!(status, 200 | 201), "{status}: {body}");
    let skill: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(skill["version"], 1);

    // Overview endpoint reflects skills & tiers
    let (status, overview_body) = get(
        addr,
        &[("authorization", &auth)],
        "/agent/cognitive/overview",
    )
    .await;
    assert_eq!(status, 200, "{overview_body}");
    let ov: serde_json::Value = serde_json::from_str(&overview_body).unwrap();
    assert_eq!(ov["memory_tiers"]["skills_active"], 1);

    handle.shutdown().await;
}

#[tokio::test]
async fn proactive_event_subscriptions_respect_daily_initiative_budget_cap() {
    let (handle, token, _dir) = boot().await;
    let auth = format!("Bearer {token}");
    let addr = handle.local_addr();

    let profile = handle
        .service()
        .create_profile("ProactiveWatcher".into())
        .await
        .unwrap();

    // Set daily initiative cap to 0 so unprompted triggers are strictly blocked!
    let (status, body) = send(
        addr,
        "PUT",
        "/agent/proactive/budget",
        &auth,
        Some(&serde_json::json!({ "daily_cap": 0 })),
    )
    .await;
    assert_eq!(status, 200, "{body}");

    let (status, trig_body) = send(
        addr,
        "POST",
        "/agent/proactive/triggers",
        &auth,
        Some(&serde_json::json!({
            "name": "PR Opened Audit",
            "profile_id": profile.id,
            "kind": "webhook_event",
            "condition": { "event": "pr_opened" },
            "goal_template": "Review opened PR summary",
            "enabled": true,
            "cooldown_secs": 60
        })),
    )
    .await;
    assert!(matches!(status, 200 | 201), "{status}: {trig_body}");

    // Firing the webhook event hits the 0/0 daily cap and blocks unprompted launch!
    let (status, fire_body) = send(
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
    assert_eq!(status, 200, "{fire_body}");
    let fired: serde_json::Value = serde_json::from_str(&fire_body).unwrap();
    assert_eq!(fired["blocked_by_budget"], true);
    assert_eq!(fired["budget"]["blocked_count"], 1);

    handle.shutdown().await;
}

#[tokio::test]
async fn multi_agent_orchestrator_runs_specialists_resolves_conflicts_via_arbiter_and_converges() {
    use axum::{routing::post, Json, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    // Mock LLM server where Researcher and Operator post conflicting claims on `shipping_fee`
    // so the Arbiter is triggered automatically, then Critic converges!
    let turn = Arc::new(AtomicUsize::new(0));
    let turn_clone = turn.clone();
    let llm_app = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(_req): Json<serde_json::Value>| {
            let step = turn_clone.fetch_add(1, Ordering::SeqCst);
            let reply = match step {
                // 0: Researcher
                0 => r#"{"status":"completed","summary":"Found shipping fee","claims":[{"key":"shipping_fee","value":"$15.00"}],"confidence":0.80,"blockers":[]}"#,
                // 1: Builder
                1 => r#"{"status":"completed","summary":"Built verification plan","claims":[{"key":"plan_ready","value":true}],"confidence":0.88,"blockers":[]}"#,
                // 2: Operator writes conflicting value to `shipping_fee` -> triggers Arbiter!
                2 => r#"{"status":"completed","summary":"Observed free shipping promo","claims":[{"key":"shipping_fee","value":"$0.00 (promo)"}],"confidence":0.91,"blockers":[]}"#,
                // 3: Arbiter resolves conflict between Researcher and Operator
                3 => r#"{"chosen":"b","rationale":"Operator verified active free-shipping promo banner on checkout."}"#,
                // 4: Critic verifies done_criteria and converges
                _ => r#"{"status":"converged","summary":"All done criteria satisfied and conflict resolved","claims":[{"key":"verified","value":true}],"confidence":0.95,"blockers":[]}"#,
            };
            async move {
                Json(serde_json::json!({
                    "choices": [{ "message": { "role": "assistant", "content": reply } }],
                    "usage": { "prompt_tokens": 30, "completion_tokens": 20, "total_tokens": 50 }
                }))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let llm_addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, llm_app).await;
    });

    let (handle, token, _dir) = boot().await;
    let auth = format!("Bearer {token}");
    let addr = handle.local_addr();

    let (status, _) = send(
        addr,
        "PUT",
        "/agent/config",
        &auth,
        Some(&serde_json::json!({
            "base_url": format!("http://{llm_addr}/v1"),
            "model": "mock-specialist",
            "structured_outputs": false
        })),
    )
    .await;
    assert_eq!(status, 200);

    let (status, orch_body) = send(
        addr,
        "POST",
        "/agent/orchestrate",
        &auth,
        Some(&serde_json::json!({
            "goal": "Verify checkout shipping fee",
            "done_criteria": "Determine authoritative shipping_fee",
            "max_iterations": 3,
            "max_tokens": 4000
        })),
    )
    .await;
    assert!(matches!(status, 200 | 201), "{status}: {orch_body}");
    let detail: serde_json::Value = serde_json::from_str(&orch_body).unwrap();
    assert_eq!(detail["run"]["state"], "done", "{orch_body}");
    assert_eq!(detail["run"]["iterations_used"], 1);
    assert_eq!(
        detail["run"]["arbiter_notes"].as_array().unwrap().len(),
        1,
        "Arbiter should resolve shipping_fee conflict: {orch_body}"
    );
    let bb = detail["blackboard"].as_array().unwrap();
    let shipping_entry = bb
        .iter()
        .find(|e| e["key"] == "shipping_fee")
        .expect("shipping_fee on blackboard");
    assert_eq!(shipping_entry["author_role"], "arbiter");
    assert_eq!(shipping_entry["value"], "$0.00 (promo)");

    // Steer the orchestration run and verify operator_directive + worker message + audit log
    let (steer_status, steer_body) = send(
        addr,
        "POST",
        &format!("/agent/orchestrate/{}/steer", detail["run"]["id"].as_str().unwrap()),
        &auth,
        Some(&serde_json::json!({ "note": "Double check promo end date" })),
    )
    .await;
    assert_eq!(steer_status, 200, "{steer_body}");
    let steered: serde_json::Value = serde_json::from_str(&steer_body).unwrap();
    assert!(steered["blackboard"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["key"] == "operator_directive"));

    // Launch a parallel_profiles run and verify delete cascade endpoint
    let (p1_st, p1_body) = send(
        addr,
        "POST",
        "/profiles",
        &auth,
        Some(&serde_json::json!({ "name": "parallel-a" })),
    )
    .await;
    assert!(matches!(p1_st, 200 | 201), "{p1_body}");
    let p1_id = serde_json::from_str::<serde_json::Value>(&p1_body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let (p2_st, p2_body) = send(
        addr,
        "POST",
        "/profiles",
        &auth,
        Some(&serde_json::json!({ "name": "parallel-b" })),
    )
    .await;
    assert!(matches!(p2_st, 200 | 201), "{p2_body}");
    let p2_id = serde_json::from_str::<serde_json::Value>(&p2_body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let (par_status, par_body) = send(
        addr,
        "POST",
        "/agent/orchestrate",
        &auth,
        Some(&serde_json::json!({
            "profile_ids": [p1_id, p2_id],
            "topology": "parallel_profiles",
            "goal": "Compare storefront pricing across two profiles",
            "max_iterations": 1,
            "max_tokens": 8000
        })),
    )
    .await;
    assert!(matches!(par_status, 200 | 201), "{par_status}: {par_body}");
    let par_detail: serde_json::Value = serde_json::from_str(&par_body).unwrap();
    let par_id = par_detail["run"]["id"].as_str().unwrap();
    assert!(par_detail["blackboard"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["key"] == "cross_profile_synthesis"));

    let (del_status, del_body) = send(
        addr,
        "DELETE",
        &format!("/agent/orchestrate/{par_id}"),
        &auth,
        None,
    )
    .await;
    assert_eq!(del_status, 200, "{del_body}");
    let (get_after_del, _) = get(
        addr,
        &[("authorization", &auth)],
        &format!("/agent/orchestrate/{par_id}"),
    )
    .await;
    assert_eq!(get_after_del, 404);

    handle.shutdown().await;
}
