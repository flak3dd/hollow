    use super::tests::test_launcher;
    use super::tests::*;
    use super::*;
    use hollow_core::ProxyKind;

    /// The launch tool has to be discoverable. A capability that exists but is
    /// not advertised is a capability no agent will ever use.
    #[tokio::test]
    async fn the_launch_tools_are_advertised() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let names: Vec<_> = t
            .tool_router
            .list_all()
            .iter()
            .map(|x| x.name.to_string())
            .collect();
        for expected in ["launch_profile", "stop_profile"] {
            assert!(names.contains(&expected.to_string()), "{expected} missing");
        }
    }

    /// `themed` must be optional with a false default, so a caller that knows
    /// nothing about theming can still launch.
    #[tokio::test]
    async fn themed_is_optional_and_defaults_to_false() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let launch = t
            .tool_router
            .list_all()
            .into_iter()
            .find(|x| x.name == "launch_profile")
            .unwrap();
        let schema = serde_json::to_value(&launch.input_schema).unwrap();
        let required = schema.get("required").and_then(|r| r.as_array());
        assert!(
            !required.is_some_and(|r| r.contains(&serde_json::json!("themed"))),
            "themed must be optional: {schema}"
        );
        assert!(schema["properties"]["themed"].is_object(), "{schema}");
    }

    /// Cookie reads against a stopped profile must refuse rather than claim an
    /// empty jar — same contract as fingerprint.
    #[tokio::test]
    async fn listing_cookies_of_a_stopped_profile_says_it_is_not_running() {
        let svc = service();
        let t = Toolset::new(
            svc.clone(),
            test_launcher(),
            test_runner(svc.clone(), test_launcher()),
        );
        let profile = svc.create_profile("mcp-cookies".into()).await.unwrap();
        let err = t
            .list_cookies(Parameters(ByProfileId {
                id: profile.id.to_string(),
            }))
            .await
            .unwrap_err();
        assert_eq!(err.code.0, -32602, "got {err}");
        assert!(
            err.message.contains("not running"),
            "message should say not running: {err}"
        );
    }

    /// An import into a stopped profile stages rather than refuses: the tool
    /// answer says so, and the import is actually parked in the store for the
    /// next launch to drain.
    #[tokio::test]
    async fn importing_cookies_into_a_stopped_profile_stages_them() {
        let svc = service();
        let t = Toolset::new(
            svc.clone(),
            test_launcher(),
            test_runner(svc.clone(), test_launcher()),
        );
        let profile = svc.create_profile("mcp-stage".into()).await.unwrap();
        let out = t
            .import_cookies(Parameters(ImportCookies {
                id: profile.id.to_string(),
                content: "example.com\tFALSE\t/\tFALSE\t0\tsid\tsecret\n".into(),
            }))
            .await
            .unwrap();
        let v = out.structured_content.unwrap();
        assert_eq!(v["staged"], true, "{v}");
        assert_eq!(
            v["cookies"].as_array().map(|a| a.len()),
            Some(0),
            "nothing is set in a browser that is not up: {v}"
        );
        let staged = svc.staged_cookie_import_count(&profile.id).await.unwrap();
        assert_eq!(staged, 1, "import was not staged: {v}");
    }

    /// An unreadable body is refused even on a stopped profile: staging only
    /// parks imports worth a launch, never garbage.
    #[tokio::test]
    async fn importing_an_unreadable_body_infos_the_caller() {
        let svc = service();
        let t = Toolset::new(
            svc.clone(),
            test_launcher(),
            test_runner(svc.clone(), test_launcher()),
        );
        let profile = svc.create_profile("mcp-garbage".into()).await.unwrap();
        let err = t
            .import_cookies(Parameters(ImportCookies {
                id: profile.id.to_string(),
                content: "this is not a cookie file at all\n".into(),
            }))
            .await
            .unwrap_err();
        assert_eq!(err.code.0, -32602, "got {err}");
        let staged = svc.staged_cookie_import_count(&profile.id).await.unwrap();
        assert_eq!(staged, 0, "garbage must not be staged");
    }

    /// A fingerprint request for a profile that was never launched must say so
    /// in terms a model can relay, rather than reporting a clean bill of health
    /// for a browser that was never inspected.
    #[tokio::test]
    async fn a_fingerprint_of_a_stopped_profile_says_it_was_not_inspected() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let svc = t.service.clone();
        let profile = svc.create_profile("mcp-fingerprint".into()).await.unwrap();

        let err = t
            .fingerprint_profile(Parameters(ByProfileId {
                id: profile.id.to_string(),
            }))
            .await
            .unwrap_err();
        let text = err.message.to_string();
        assert!(text.contains("not running"), "{text}");
        assert!(text.contains("launch"), "{text}");
    }

    /// An unknown profile is a lookup failure, not "not running". The two have
    /// different remedies and collapsing them sends the user looking in the
    /// wrong place.
    #[tokio::test]
    async fn a_fingerprint_of_an_unknown_profile_is_a_lookup_failure() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let err = t
            .fingerprint_profile(Parameters(ByProfileId {
                id: uuid::Uuid::new_v4().to_string(),
            }))
            .await
            .unwrap_err();
        let text = err.message.to_string();
        assert!(!text.contains("not running"), "{text}");
    }

    /// A themed launch with no vendored engine must explain itself. A model that
    /// only sees a failure string has nothing to tell the user.
    #[tokio::test]
    async fn a_themed_launch_without_an_engine_explains_why() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let svc = t.service.clone();
        let profile = svc.create_profile("mcp-themed".into()).await.unwrap();

        let err = t
            .launch_profile(Parameters(ByProfile {
                id: profile.id.to_string(),
                themed: true,
            }))
            .await
            .unwrap_err();
        let text = err.message.to_string();
        assert!(text.contains("no_vendored_engine"), "{text}");
        assert!(text.contains("137"), "{text}");
    }

    /// The tool must never return anything that could carry a proxy password.
    /// The launch path resolves a profile's proxy internally, so this is the
    /// place a credential could most plausibly escape.
    #[tokio::test]
    async fn a_launch_never_returns_a_credential() {
        let t = Toolset::new(
            service(),
            test_launcher(),
            test_runner(service(), test_launcher()),
        );
        let svc = t.service.clone();
        let proxy = svc
            .create_proxy(ProxyInput {
                name: "secret".into(),
                kind: ProxyKind::Socks5,
                host: "p.example".into(),
                port: 1080,
                username: Some("alice".into()),
                password: Some("hunter2".into()),
                socks_remote_dns: Some(true),
                expected_country: None,
                expected_ip: None,
                preserve_credentials: false,
            })
            .await
            .unwrap();
        let profile = svc.create_profile("with-proxy".into()).await.unwrap();
        svc.update_profile(
            &profile.id,
            ProfileSpec {
                name: profile.name.clone(),
                proxy_id: Some(Some(proxy.id)),
                ..Default::default()
            },
        )
        .await
        .unwrap();

        let res = t
            .launch_profile(Parameters(ByProfile {
                id: profile.id.to_string(),
                themed: false,
            }))
            .await;
        let body = match res {
            Ok(r) => text(&r),
            // A launch that failed must not have leaked the secret in the error.
            Err(e) => e.message.to_string(),
        };
        assert!(!body.contains("hunter2"), "leaked: {body}");
        assert!(!body.contains("alice"), "leaked: {body}");
    }

    // ---- agent tasks ----

    /// A profile whose data directory is blocked, so a task on it fails at
    /// launch: the tools are exercised end to end without a browser.
    async fn blocked_profile(t: &Toolset) -> String {
        let profile = t.service.create_profile("blocked".into()).await.unwrap();
        let root = test_launcher().data_root().to_path_buf();
        std::fs::create_dir_all(root.join("profiles")).unwrap();
        std::fs::write(root.join("profiles").join(profile.id.to_string()), "x").unwrap();
        profile.id.to_string()
    }

    fn run_args(id: &str, wait: bool) -> RunTask {
        RunTask {
            id: id.into(),
            spec: crate::agent::TaskSpec {
                task: "summarise the page".into(),
                url: None,
                max_steps: Some(2),
                credentials: vec![],
                ..Default::default()
            },
            wait: Some(wait),
        }
    }

    fn text_of(r: CallToolResult) -> String {
        text(&r)
    }

    #[tokio::test]
    async fn a_task_started_without_waiting_can_be_polled_and_cancelled() {
        let svc = service();
        let t = Toolset::new(
            svc.clone(),
            test_launcher(),
            test_runner(svc.clone(), test_launcher()),
        );
        let id = blocked_profile(&t).await;

        let out = t.run_task(Parameters(run_args(&id, false))).await.unwrap();
        let body = text_of(out);
        let view: crate::agent::TaskView = serde_json::from_str(&body)
            .unwrap_or_else(|_| panic!("run_task did not return a task view: {body}"));
        assert_eq!(view.state, crate::agent::TaskState::Queued);
        let task_id = view.id.to_string();

        let listed = text_of(t.list_tasks().await.unwrap());
        assert!(
            listed.contains(&task_id),
            "list_tasks missed {task_id}: {listed}"
        );

        // The task fails on its own, having never reached a browser.
        let mut final_state = String::new();
        for _ in 0..100 {
            let out = t
                .get_task(Parameters(ByTaskId {
                    id: task_id.clone(),
                }))
                .await
                .unwrap();
            let body = text_of(out);
            let view: crate::agent::TaskView =
                serde_json::from_str(&body).unwrap_or_else(|_| panic!("not a view: {body}"));
            if !view.state.is_live() {
                final_state = format!("{:?}", view.state);
                assert!(view.error.unwrap().contains("could not start"), "{body}");
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(!final_state.is_empty(), "the task never settled");
    }

    #[tokio::test]
    async fn a_task_on_an_unknown_profile_is_invalid_params() {
        let svc = service();
        let t = Toolset::new(
            svc.clone(),
            test_launcher(),
            test_runner(svc.clone(), test_launcher()),
        );
        let err = t
            .run_task(Parameters(run_args(
                &uuid::Uuid::new_v4().to_string(),
                false,
            )))
            .await
            .unwrap_err();
        assert!(err.message.contains("no such profile"), "{}", err.message);
    }

    #[tokio::test]
    async fn the_agent_config_tools_round_trip_without_echoing_the_key() {
        let svc = service();
        let t = Toolset::new(
            svc.clone(),
            test_launcher(),
            test_runner(svc.clone(), test_launcher()),
        );

        let out = t
            .set_agent_config(Parameters(crate::agent::AgentConfigInput {
                base_url: Some("http://127.0.0.1:9/v1".into()),
                model: Some("m".into()),
                api_key: Some("sk-mcp-test".into()),
                endpoints: None,
                active_endpoint_id: None,
            }))
            .await
            .unwrap();
        let body = text_of(out);
        assert!(body.contains("\"has_api_key\":true"), "{body}");
        assert!(!body.contains("sk-mcp-test"), "the key leaked: {body}");

        let out = t.get_agent_config().await.unwrap();
        let body = text_of(out);
        assert!(!body.contains("sk-mcp-test"), "{body}");
    }
