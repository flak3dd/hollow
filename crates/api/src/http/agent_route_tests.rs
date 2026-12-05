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
async fn agent_mirror_and_harness_status_routes_round_trip() {
    let (handle, token, _dir) = boot().await;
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

    // 2. GET /harnesses/status reports the 4-tier fallback status cleanly
    let (status, body) = get(addr, &[("authorization", &auth)], "/harnesses/status").await;
    assert_eq!(status, 200, "{body}");
    let hs: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(hs["installed"].is_boolean(), "{body}");
    assert!(hs["active_tier"].is_string(), "{body}");

    handle.shutdown().await;
}
