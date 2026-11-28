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
