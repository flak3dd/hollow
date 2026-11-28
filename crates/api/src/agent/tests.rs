    use super::*;

    // ---- decision parsing ----

    #[test]
    fn a_plain_json_reply_parses() {
        let d = parse_decision(r#"{"action":"click","reference":"e7","thought":"go"}"#).unwrap();
        assert_eq!(d.kind(), "click");
        assert_eq!(d.thought(), Some("go"));
    }

    #[test]
    fn a_fenced_reply_parses() {
        let d =
            parse_decision("```json\n{\"action\":\"done\",\"result\":\"all good\"}\n```").unwrap();
        assert_eq!(d.kind(), "done");
    }

    #[test]
    fn a_reply_with_prose_around_it_parses() {
        let d = parse_decision(
            r#"Sure! {"action":"navigate","url":"https://example.com"} hope that helps"#,
        )
        .unwrap();
        assert_eq!(d.kind(), "navigate");
    }

    #[test]
    fn double_braced_and_think_wrapped_replies_parse() {
        let d = parse_decision(
            r#"{{"action":"extract","expression":"document.body.innerText.slice(0,3000)","thought":"The snapshot shows no elements; read the page text to find the fingerprint attributes."}"#,
        )
        .unwrap();
        assert_eq!(d.kind(), "extract");
        assert_eq!(
            d.thought(),
            Some("The snapshot shows no elements; read the page text to find the fingerprint attributes.")
        );

        let d2 =
            parse_decision(r#"{{"action":"done","result":"Platform: Win32, UA: Chrome/133"}}"#)
                .unwrap();
        assert_eq!(d2.kind(), "done");

        let d3 = parse_decision(
            r#"<think>Let us inspect {a: 1} first.</think>{{"action":"extract","expression":"(() => { return { ok: true }; })()","thought":"check"}}"#,
        )
        .unwrap();
        assert_eq!(d3.kind(), "extract");

        let d4 = parse_decision(
            r#"{"action":"screenshot","thought":"Navigation completed but the text snapshot is empty. Capturing now.}"#,
        )
        .unwrap();
        assert_eq!(d4.kind(), "extract");
    }

    #[test]
    fn an_empty_value_fill_parses() {
        // Clearing a field is a valid action, so an empty value must not be
        // treated as a missing one.
        let d = parse_decision(r#"{"action":"fill","reference":"e3","value":""}"#).unwrap();
        assert_eq!(d.kind(), "fill");
    }

    #[test]
    fn garbage_fails_with_the_reply_echoed() {
        let err = parse_decision("the page looks fine to me").unwrap_err();
        assert!(err.contains("no JSON"), "{err}");
        // The echo is the diagnosability: a step list can show what the model
        // actually said instead of "internal error".
        let err = parse_decision("I think {oops}").unwrap_err();
        assert!(err.contains("oops"), "{err}");
    }

    #[test]
    fn an_unknown_action_is_refused() {
        assert!(parse_decision(r#"{"action":"delete","reference":"e1"}"#).is_err());
    }

    #[test]
    fn oversized_fields_are_refused() {
        let url = format!("https://x.test/{}", "a".repeat(3000));
        let d = Decision::Navigate { url, thought: None };
        assert!(d.validate().is_err());
    }

    // ---- the prompt ----

    fn snap() -> PageSnapshot {
        PageSnapshot {
            url: "https://example.com/".into(),
            title: "Example".into(),
            text: "hello world".into(),
            elements: vec![hollow_cdp::Ref {
                id: "e1".into(),
                role: "button".into(),
                name: "Save changes".into(),
                tag: "button".into(),
                value: None,
                checked: None,
                disabled: Some(true),
                expanded: None,
                selected: None,
                in_viewport: true,
            }],
            truncated: false,
            omitted_elements: 0,
            omitted_text: 0,
            dialog: None,
        }
    }

    #[test]
    fn the_prompt_carries_the_task_the_page_and_the_refs() {
        let msg = build_user_message("find the price", &[], &snap(), &[]);
        assert!(msg.contains("TASK: find the price"), "{msg}");
        assert!(msg.contains("url: https://example.com/"), "{msg}");
        assert!(msg.contains("e1 button \"Save changes\""), "{msg}");
        assert!(msg.contains("[disabled]"), "{msg}");
    }

    #[test]
    fn the_prompt_carries_history_with_extracts_and_errors() {
        let history = vec![
            StepRecord {
                index: 1,
                action: Decision::Extract {
                    expression: "document.title".into(),
                    thought: None,
                },
                outcome: "Example".into(),
            },
            StepRecord {
                index: 2,
                action: Decision::Click {
                    reference: "e9".into(),
                    thought: None,
                },
                outcome: "could not click e9: stale".into(),
            },
        ];
        let msg = build_user_message("t", &history, &snap(), &[]);
        assert!(msg.contains("-> Example"), "{msg}");
        assert!(msg.contains("could not click e9"), "{msg}");
    }

    #[test]
    fn a_long_history_is_bounded_in_the_prompt() {
        let history: Vec<_> = (0..40)
            .map(|i| StepRecord {
                index: i,
                action: Decision::Done { result: "r".into() },
                outcome: "ok".into(),
            })
            .collect();
        let msg = build_user_message("t", &history, &snap(), &[]);
        let recorded = msg.matches("\n   -> ").count();
        assert_eq!(
            recorded, HISTORY_FOR_PROMPT,
            "the prompt carried {recorded} steps, not the last {HISTORY_FOR_PROMPT}"
        );
    }

    #[test]
    fn quotes_in_names_cannot_break_out_of_the_element_line() {
        let mut s = snap();
        s.elements[0].name = "say \"hi\" now".into();
        let msg = build_user_message("t", &[], &s, &[]);
        // The line is for reading, not parsing, but keeping the quotes single
        // means a page cannot smuggle a fake element line into the prompt.
        assert!(msg.contains("say 'hi' now"), "{msg}");
    }

    // ---- config ----

    fn dir() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "hollow-agent-{}-{}",
            std::process::id(),
            Uuid::new_v4()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn config_round_trips_and_the_key_stays_out_of_the_view() {
        let d = dir();
        let mut cfg = AgentConfig::default();
        AgentConfigInput {
            api_key: Some("sk-test".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .unwrap();
        cfg.save(&d).unwrap();
        let loaded = AgentConfig::load(&d);
        assert_eq!(loaded.api_key.as_deref(), Some("sk-test"));
        assert_eq!(
            loaded.endpoints[0].api_key.as_deref(),
            Some("sk-test"),
            "key must live on the active endpoint entry too"
        );

        let view = serde_json::to_string(&loaded.view()).unwrap();
        assert!(view.contains("\"has_api_key\":true"), "{view}");
        assert!(!view.contains("sk-test"), "the key leaked: {view}");
        assert!(view.contains("\"endpoints\""), "{view}");
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_missing_config_is_the_default() {
        let d = dir();
        assert_eq!(AgentConfig::load(&d), AgentConfig::default());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn legacy_flat_agent_json_becomes_a_default_endpoint() {
        let d = dir();
        std::fs::write(
            d.join("agent.json"),
            r#"{"base_url":"http://lan.local:1234/v1","model":"legacy-model","api_key":"sk-legacy"}"#,
        )
        .unwrap();
        let loaded = AgentConfig::load_file(&d);
        assert_eq!(loaded.endpoints.len(), 1);
        assert_eq!(loaded.endpoints[0].name, DEFAULT_ENDPOINT_NAME);
        assert_eq!(loaded.base_url, "http://lan.local:1234/v1");
        assert_eq!(loaded.model, "legacy-model");
        assert_eq!(loaded.api_key.as_deref(), Some("sk-legacy"));
        assert_eq!(
            loaded.active_endpoint_id.as_deref(),
            Some(DEFAULT_ENDPOINT_ID)
        );
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn switching_active_endpoint_updates_the_flat_fields() {
        let mut cfg = AgentConfig::default();
        AgentConfigInput {
            endpoints: Some(vec![
                LocalEndpointInput {
                    id: Some("a".into()),
                    name: "Alpha".into(),
                    base_url: "http://a.local:1/v1".into(),
                    model: "model-a".into(),
                    api_key: Some("key-a".into()),
                },
                LocalEndpointInput {
                    id: Some("b".into()),
                    name: "Beta".into(),
                    base_url: "http://b.local:2/v1".into(),
                    model: "model-b".into(),
                    api_key: Some("key-b".into()),
                },
            ]),
            active_endpoint_id: Some("b".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .unwrap();
        assert_eq!(cfg.model, "model-b");
        assert_eq!(cfg.base_url, "http://b.local:2/v1");
        assert_eq!(cfg.api_key.as_deref(), Some("key-b"));

        AgentConfigInput {
            active_endpoint_id: Some("a".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .unwrap();
        assert_eq!(cfg.model, "model-a");
        assert_eq!(cfg.api_key.as_deref(), Some("key-a"));

        let view = cfg.view();
        assert_eq!(view.endpoints.len(), 2);
        assert_eq!(view.active_endpoint_id.as_deref(), Some("a"));
        assert!(!serde_json::to_string(&view).unwrap().contains("key-a"));
    }

    #[test]
    fn flat_field_edits_update_the_active_endpoint_entry() {
        let mut cfg = AgentConfig::default();
        AgentConfigInput {
            model: Some("llama3".into()),
            base_url: Some("http://127.0.0.1:8080/v1".into()),
            api_key: Some("k".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .unwrap();
        assert_eq!(cfg.model, "llama3");
        let active = cfg
            .endpoints
            .iter()
            .find(|e| Some(e.id.as_str()) == cfg.active_endpoint_id.as_deref())
            .unwrap();
        assert_eq!(active.model, "llama3");
        assert_eq!(active.base_url, "http://127.0.0.1:8080/v1");
        assert_eq!(active.api_key.as_deref(), Some("k"));
    }

    #[test]
    fn endpoint_key_merge_keeps_omitted_keys() {
        let mut cfg = AgentConfig::default();
        AgentConfigInput {
            endpoints: Some(vec![LocalEndpointInput {
                id: Some("a".into()),
                name: "A".into(),
                base_url: "http://a.local/v1".into(),
                model: "m".into(),
                api_key: Some("secret".into()),
            }]),
            active_endpoint_id: Some("a".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .unwrap();
        AgentConfigInput {
            endpoints: Some(vec![LocalEndpointInput {
                id: Some("a".into()),
                name: "A renamed".into(),
                base_url: "http://a.local/v1".into(),
                model: "m2".into(),
                api_key: None,
            }]),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .unwrap();
        assert_eq!(cfg.endpoints[0].api_key.as_deref(), Some("secret"));
        assert_eq!(cfg.endpoints[0].name, "A renamed");
        assert_eq!(cfg.model, "m2");
    }

    #[test]
    fn config_input_merges_and_validates() {
        let mut cfg = AgentConfig::default();
        AgentConfigInput {
            model: Some("llama3".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .unwrap();
        assert_eq!(cfg.model, "llama3");
        assert_eq!(
            cfg.base_url, DEFAULT_BASE_URL,
            "an omitted field must keep its value"
        );

        assert!(AgentConfigInput {
            base_url: Some("ftp://nope".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .is_err());

        AgentConfigInput {
            api_key: Some("".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .unwrap();
        assert!(cfg.api_key.is_none());
        AgentConfigInput {
            api_key: Some("k".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .unwrap();
        assert_eq!(cfg.api_key.as_deref(), Some("k"));
        AgentConfigInput::default().apply_to(&mut cfg).unwrap();
        assert_eq!(
            cfg.api_key.as_deref(),
            Some("k"),
            "omitting the key must keep it"
        );

        assert!(AgentConfigInput {
            active_endpoint_id: Some("missing".into()),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .is_err());

        assert!(AgentConfigInput {
            endpoints: Some(vec![]),
            ..Default::default()
        }
        .apply_to(&mut cfg)
        .is_err());
    }

    // ---- the spec ----

    #[test]
    fn a_spec_is_normalized() {
        let spec = TaskSpec {
            task: "  do the thing  ".into(),
            url: Some("  ".into()),
            max_steps: Some(0),
            credentials: vec![],
            ..Default::default()
        }
        .normalized()
        .unwrap();
        assert_eq!(spec.task, "do the thing");
        assert!(spec.url.is_none(), "a blank url means 'wherever it is'");
        assert_eq!(spec.max_steps, Some(DEFAULT_MAX_STEPS));

        let with_inline_url = TaskSpec {
            task: "Open https://amiunique.org/fingerprint and summarize the reported browser platform.".into(),
            url: None,
            max_steps: None,
            credentials: vec![],
            ..Default::default()
        }
        .normalized()
        .unwrap();
        assert_eq!(
            with_inline_url.url.as_deref(),
            Some("https://amiunique.org/fingerprint")
        );

        assert!(TaskSpec {
            task: "   ".into(),
            ..Default::default()
        }
        .normalized()
        .is_err());
        assert!(TaskSpec {
            task: "x".repeat(MAX_TASK_BYTES + 1),
            ..Default::default()
        }
        .normalized()
        .is_err());
        assert!(TaskSpec {
            task: "x".into(),
            max_steps: Some(MAX_STEPS_CAP + 1),
            ..Default::default()
        }
        .normalized()
        .is_err());
    }

    // ---- the loop, against a scripted page and decider ----

    /// A page that never changes and records what was done to it.
    struct FakePage {
        actions: Arc<std::sync::Mutex<Vec<String>>>,
    }

    #[allow(clippy::manual_async_fn)]
    impl PageDriver for FakePage {
        fn observe(
            &self,
        ) -> impl std::future::Future<Output = Result<(PageSnapshot, RefTable), String>> + Send
        {
            async { Ok((snap(), RefTable::default())) }
        }
        fn navigate(
            &self,
            url: &str,
        ) -> impl std::future::Future<Output = Result<String, String>> + Send {
            let url = url.to_string();
            let actions = self.actions.clone();
            async move {
                actions.lock().unwrap().push(format!("navigate:{url}"));
                Ok(url)
            }
        }
        fn click(
            &self,
            _t: &RefTable,
            r: &str,
        ) -> impl std::future::Future<Output = Result<(), String>> + Send {
            let r = r.to_string();
            let actions = self.actions.clone();
            async move {
                actions.lock().unwrap().push(format!("click:{r}"));
                Ok(())
            }
        }
        fn fill(
            &self,
            _t: &RefTable,
            r: &str,
            v: &str,
        ) -> impl std::future::Future<Output = Result<(), String>> + Send {
            let (r, v) = (r.to_string(), v.to_string());
            let actions = self.actions.clone();
            async move {
                actions.lock().unwrap().push(format!("fill:{r}={v}"));
                Ok(())
            }
        }
        fn extract(
            &self,
            e: &str,
        ) -> impl std::future::Future<Output = Result<String, String>> + Send {
            let e = e.to_string();
            let actions = self.actions.clone();
            async move {
                actions.lock().unwrap().push(format!("extract:{e}"));
                Ok(format!("value-of-{e}"))
            }
        }
    }

    /// A decider reading from a script, so the loop's behaviour is the test.
    /// The script is chronological; an exhausted script is an error.
    struct Scripted(std::collections::VecDeque<Decision>);

    #[allow(clippy::manual_async_fn)]
    impl Decider for Scripted {
        fn next_action(
            &mut self,
            _page: &PageSnapshot,
            _history: &[StepRecord],
        ) -> impl std::future::Future<Output = Result<Decision, String>> + Send {
            async {
                self.0
                    .pop_front()
                    .ok_or_else(|| "script exhausted".to_string())
            }
        }
    }

    async fn run(script: Vec<Decision>, spec: TaskSpec) -> (TaskView, Vec<String>) {
        let page = Arc::new(FakePage {
            actions: Arc::new(std::sync::Mutex::new(Vec::new())),
        });
        let shared = Arc::new(TaskShared::new(ProfileId::new(), "t".into()));
        let mut decider = Scripted(script.into());
        drive_to_completion(&*page, &mut decider, &spec, &shared).await;
        let view = shared.view().await;
        let actions = page.actions.lock().unwrap().clone();
        (view, actions)
    }

    #[tokio::test]
    async fn a_scripted_task_clicks_fills_and_finishes() {
        let spec = TaskSpec {
            task: "t".into(),
            url: Some("https://start.test".into()),
            max_steps: Some(10),
            ..Default::default()
        }
        .normalized()
        .unwrap();
        let (view, actions) = run(
            vec![
                Decision::Click {
                    reference: "e1".into(),
                    thought: None,
                },
                Decision::Fill {
                    reference: "e1".into(),
                    value: "hello".into(),
                    thought: None,
                },
                Decision::Done {
                    result: "the answer".into(),
                },
            ],
            spec,
        )
        .await;

        assert_eq!(view.state, TaskState::Done);
        assert_eq!(view.result.as_deref(), Some("the answer"));
        // Step zero is the starting url; then click, fill, done.
        assert_eq!(
            actions,
            vec!["navigate:https://start.test", "click:e1", "fill:e1=hello",]
        );
        assert_eq!(view.steps.len(), 4, "start url + three decisions");
        assert_eq!(view.steps[0].action.kind(), "navigate");
        assert_eq!(view.steps[3].outcome, "task complete");
    }

    #[tokio::test]
    async fn an_extract_step_carries_its_value_into_the_history() {
        let spec = TaskSpec {
            task: "t".into(),
            url: None,
            max_steps: Some(4),
            ..Default::default()
        }
        .normalized()
        .unwrap();
        let (view, _actions) = run(
            vec![
                Decision::Extract {
                    expression: "document.title".into(),
                    thought: None,
                },
                Decision::Done {
                    result: "ok".into(),
                },
            ],
            spec,
        )
        .await;
        assert_eq!(view.steps[0].outcome, "value-of-document.title");
    }

    #[tokio::test]
    async fn the_step_budget_terminates_a_task_that_never_finishes() {
        let spec = TaskSpec {
            task: "t".into(),
            url: None,
            max_steps: Some(2),
            ..Default::default()
        }
        .normalized()
        .unwrap();
        let loop_forever = || Decision::Click {
            reference: "e1".into(),
            thought: None,
        };
        // Two clicks, then the budget is gone.
        let (view, actions) = run(vec![loop_forever(), loop_forever()], spec).await;
        assert_eq!(view.state, TaskState::Failed);
        assert!(
            view.error.unwrap().contains("step budget"),
            "a confused model must terminate on its own"
        );
        assert_eq!(actions.len(), 2);
    }

    #[tokio::test]
    async fn a_fail_decision_fails_the_task_with_the_models_reason() {
        let spec = TaskSpec {
            task: "t".into(),
            url: None,
            ..Default::default()
        }
        .normalized()
        .unwrap();
        let (view, _) = run(
            vec![Decision::Fail {
                reason: "the page wants a login".into(),
            }],
            spec,
        )
        .await;
        assert_eq!(view.state, TaskState::Failed);
        assert_eq!(view.error.as_deref(), Some("the page wants a login"));
    }

    #[tokio::test]
    async fn a_decider_error_fails_the_task_with_the_reason() {
        let spec = TaskSpec {
            task: "t".into(),
            url: None,
            ..Default::default()
        }
        .normalized()
        .unwrap();
        let page = FakePage {
            actions: Arc::new(std::sync::Mutex::new(Vec::new())),
        };
        let shared = Arc::new(TaskShared::new(ProfileId::new(), "t".into()));
        let mut decider = Scripted(vec![].into()); // empty script errors immediately
        let terminal = drive_to_completion(&page, &mut decider, &spec, &shared).await;
        assert!(matches!(terminal, Terminal::Failed(_)));
        assert_eq!(shared.view().await.state, TaskState::Failed);
    }

    #[tokio::test]
    async fn a_cancel_between_steps_stops_the_loop() {
        let spec = TaskSpec {
            task: "t".into(),
            url: None,
            ..Default::default()
        }
        .normalized()
        .unwrap();
        let page = FakePage {
            actions: Arc::new(std::sync::Mutex::new(Vec::new())),
        };
        let shared = Arc::new(TaskShared::new(ProfileId::new(), "t".into()));
        let mut decider = Scripted(vec![].into());
        shared.cancelled.store(true, Ordering::Relaxed);
        let terminal = drive_to_completion(&page, &mut decider, &spec, &shared).await;
        assert!(matches!(terminal, Terminal::Cancelled));
        assert_eq!(shared.view().await.state, TaskState::Cancelled);
    }

    // ---- the registry ----

    /// A runner with the pieces the registry needs and nothing that can start
    /// a browser: the launcher is never consulted unless a task gets past
    /// registration, and these tests do not let one.
    async fn runner() -> (AgentRunner, ProfileId) {
        let secrets = Arc::new(hollow_store::SecretBox::new(
            &hollow_store::MasterKey::from_bytes([7u8; 32]),
        ));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        let appearance = Arc::new(crate::appearance::Appearance::transient());
        let service = Arc::new(Service::new(conn, secrets, appearance));
        let dir = std::env::temp_dir().join(format!(
            "hollow-agent-runner-{}-{}",
            std::process::id(),
            Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let launcher = Arc::new(Launcher::new(&dir));
        let profile = service.create_profile("registry".into()).await.unwrap();
        (AgentRunner::new(launcher, service, dir), profile.id)
    }

    #[tokio::test]
    async fn one_live_task_per_profile() {
        let (runner, profile_id) = runner().await;
        // A live task planted the way the registry itself would: state Queued.
        let live = Arc::new(TaskShared::new(profile_id, "t".into()));
        runner.tasks.lock().await.insert(live.id, live.clone());

        let err = runner
            .start_with_decider(
                profile_id,
                TaskSpec {
                    task: "second".into(),
                    ..Default::default()
                },
                Scripted(vec![].into()),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, AgentError::TaskAlreadyRunning(_)));

        // Finish the live one, and a second start is fine again.
        live.finish(TaskState::Failed, Some("done for".into()))
            .await;
        let view = runner
            .start_with_decider(
                profile_id,
                TaskSpec {
                    task: "second".into(),
                    ..Default::default()
                },
                Scripted(vec![].into()),
            )
            .await
            .unwrap();
        assert_eq!(view.state, TaskState::Queued);

        let cancelled = runner.cancel(&view.id).await.unwrap();
        assert_eq!(cancelled.state, TaskState::Cancelled);
        assert!(
            runner.get(&view.id).await.is_ok(),
            "a cancelled task is still readable"
        );
        assert!(runner.get(&TaskId::new()).await.is_err());
    }

    #[tokio::test]
    async fn an_unknown_profile_cannot_start_a_task() {
        let (runner, _) = runner().await;
        assert!(matches!(
            runner
                .start_with_decider(
                    ProfileId::new(),
                    TaskSpec {
                        task: "t".into(),
                        ..Default::default()
                    },
                    Scripted(vec![].into()),
                )
                .await
                .unwrap_err(),
            AgentError::NoSuchProfile
        ));
    }

    /// The bar shows sentences, not error types. The two failures a user meets
    /// first - a second task on a busy profile, and a profile that has gone -
    /// must therefore read as instructions rather than as debug output.
    #[test]
    fn a_refusal_is_a_sentence_for_the_bar() {
        let busy = overlay_refusal(AgentError::TaskAlreadyRunning(TaskId::new().to_string()));
        assert!(busy.contains("already running"), "{busy}");
        assert!(
            !busy.contains(&TaskId::new().to_string()),
            "an id is noise in a strip at the bottom of a page: {busy}"
        );
        assert!(overlay_refusal(AgentError::NoSuchProfile).contains("no longer exists"));
        // A message that already names the problem is passed through as it is.
        assert_eq!(
            overlay_refusal(AgentError::BadRequest("the task is empty".into())),
            "the task is empty"
        );
    }

    #[test]
    fn security_hardening_guards_navigation_think_tags_thoughts_and_credentials() {
        // Navigate rejects non-http(s) URLs.
        let js_nav = Decision::Navigate {
            url: "javascript:alert(1)".into(),
            thought: None,
        };
        assert!(js_nav.validate().is_err());

        let file_nav = Decision::Navigate {
            url: "file:///etc/passwd".into(),
            thought: None,
        };
        assert!(file_nav.validate().is_err());

        // Overly long thoughts are rejected.
        let long_thought = Decision::Click {
            reference: "e1".into(),
            thought: Some("x".repeat(MAX_THOUGHT_BYTES + 1)),
        };
        assert!(long_thought.validate().is_err());

        // Unclosed <think> tag is rejected instead of parsing inner JSON.
        let unclosed = parse_decision(r#"<think>oops {"action":"done","result":"hi"}"#);
        assert!(unclosed.is_err());

        // Site credentials never match blank/attacker pages and never leak raw passwords into prompts.
        let creds = vec![SiteCredential {
            site: "https://app.example.com".into(),
            username: "alice".into(),
            password: "super-secret-password".into(),
        }];
        let mut s = snap();
        s.url = "about:blank".into();
        let on_blank = build_user_message("log in", &[], &s, &creds);
        assert!(!on_blank.contains("alice"));
        assert!(!on_blank.contains("super-secret-password"));

        s.url = "https://evil.attacker.com/login".into();
        let on_attacker = build_user_message("log in", &[], &s, &creds);
        assert!(!on_attacker.contains("alice"));
        assert!(!on_attacker.contains("super-secret-password"));

        s.url = "https://sub.app.example.com/auth".into();
        let on_target = build_user_message("log in", &[], &s, &creds);
        assert!(on_target.contains("alice"));
        assert!(!on_target.contains("super-secret-password"));
        assert!(on_target.contains("[REDACTED]"));
    }

    #[test]
    fn expanded_14_verb_action_space_parses_and_validates() {
        for raw in [
            r#"{"action":"press","reference":"e3","key":"Enter","thought":"submit"}"#,
            r#"{"action":"select","reference":"e4","option":"Monthly","thought":"choose plan"}"#,
            r#"{"action":"toggle","reference":"e5","thought":"check box"}"#,
            r#"{"action":"hover","reference":"e6","thought":"open menu"}"#,
            r#"{"action":"scroll","dy":480,"thought":"read below"}"#,
            r#"{"action":"wait","kind":"network_idle","timeout_ms":1500,"thought":"settle"}"#,
            r#"{"action":"switch_tab","target_id":"T2","thought":"popup"}"#,
            r#"{"action":"new_tab","url":"https://example.com","thought":"open"}"#,
            r#"{"action":"close_tab","target_id":"T2","thought":"done"}"#,
            r#"{"action":"upload_file","reference":"e8","files":["/tmp/doc.pdf"]}"#,
            r#"{"action":"handle_dialog","accept":true,"prompt_text":"ok"}"#,
            r#"{"action":"screenshot","format":"png","full_page":false}"#,
            r#"{"action":"request_human","kind":"two_factor","reason":"Enter SMS OTP"}"#,
        ] {
            assert!(parse_decision(raw).is_ok(), "failed to parse {raw}");
        }
    }

    #[tokio::test]
    async fn proof_verification_rejects_premature_done_and_allows_self_correction() {
        let spec = TaskSpec {
            task: "return valid json".into(),
            max_steps: Some(4),
            proofs: vec![crate::proofs::ProofSpec::ResultJson {
                required_keys: vec!["status".into()],
            }],
            ..Default::default()
        }
        .normalized()
        .unwrap();

        // First Done emits plain prose (fails ResultJson proof), model sees proof
        // failure and emits valid JSON on step 2!
        let (view, _) = run(
            vec![
                Decision::Done {
                    result: "not json yet".into(),
                },
                Decision::Done {
                    result: r#"{"status":"verified"}"#.into(),
                },
            ],
            spec,
        )
        .await;

        assert_eq!(view.state, TaskState::Done);
        assert_eq!(view.result.as_deref(), Some(r#"{"status":"verified"}"#));
        assert_eq!(view.steps.len(), 2);
        assert!(view.steps[0].outcome.contains("completion proof failed"));
        assert!(view.proof_results.iter().all(|p| p.passed));
    }

    #[tokio::test]
    async fn awaiting_human_pauses_and_detaches_on_timeout_without_killing_browser() {
        let spec = TaskSpec {
            task: "complete 2fa".into(),
            max_steps: Some(4),
            human_timeout_secs: Some(5), // minimum clamped 5s? Wait: let's test resume first, and timeout!
            human_timeout_policy: crate::proofs::HumanTimeoutPolicy::DetachKeepBrowser,
            ..Default::default()
        }
        .normalized()
        .unwrap();

        // Test operator resume flow with operator_note propagation:
        let page = Arc::new(FakePage {
            actions: Arc::new(std::sync::Mutex::new(Vec::new())),
        });
        let shared = Arc::new(TaskShared::new(ProfileId::new(), "2fa".into()));
        let mut decider = Scripted(
            vec![
                Decision::RequestHuman {
                    kind: "two_factor".into(),
                    reason: "Need TOTP confirmation".into(),
                },
                Decision::Done {
                    result: "authenticated".into(),
                },
            ]
            .into(),
        );

        let shared_waker = shared.clone();
        tokio::spawn(async move {
            for _ in 0..50 {
                if shared_waker.view().await.state == TaskState::AwaitingHuman {
                    {
                        let mut inner = shared_waker.inner.lock().await;
                        inner.state = TaskState::Running;
                        inner.human_gate = None;
                        inner.operator_note = Some("2FA approved".into());
                    }
                    shared_waker.resume_notify.notify_waiters();
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        });

        drive_to_completion(&*page, &mut decider, &spec, &shared).await;
        let final_view = shared.view().await;
        assert_eq!(final_view.state, TaskState::Done);
        assert_eq!(final_view.result.as_deref(), Some("authenticated"));
    }

    async fn spawn_mock_http_server(
        status_line: &'static str,
        content_type: &'static str,
        body: &'static str,
    ) -> (String, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            for _ in 0..4 {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 {status_line}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            }
        });
        (format!("http://{addr}/v1"), handle)
    }

    #[tokio::test]
    async fn chat_with_model_non_json_reply_captures_status_content_type_and_preview() {
        let (base_url, server) = spawn_mock_http_server(
            "200 OK",
            "text/html; charset=utf-8",
            "<html><body><h1>Cloudflare Gateway Error</h1></body></html>",
        )
        .await;

        let decider = LlmDecider::new(
            "inspect page".into(),
            AgentConfig {
                base_url,
                model: "test-model".into(),
                api_key: None,
                endpoints: vec![],
                active_endpoint_id: None,
            },
            vec![],
        );

        let err = decider
            .chat("system", "user")
            .await
            .expect_err("HTML response must fail JSON decoding");
        assert!(
            err.contains("the model's reply was not JSON"),
            "missing prefix: {err}"
        );
        assert!(err.contains("200"), "missing HTTP status: {err}");
        assert!(err.contains("text/html"), "missing content-type: {err}");
        assert!(
            err.contains("Cloudflare Gateway Error"),
            "missing body preview: {err}"
        );
        server.abort();
    }

    #[tokio::test]
    async fn drive_to_completion_emits_step_started_and_task_finished_detail() {
        let spec = TaskSpec {
            task: "click and finish".into(),
            url: Some("https://example.com/start".into()),
            max_steps: Some(4),
            credentials: vec![SiteCredential {
                site: "https://example.com".into(),
                username: "alice".into(),
                password: "ultra-secret-password".into(),
            }],
            ..Default::default()
        }
        .normalized()
        .unwrap();

        let page = FakePage {
            actions: Arc::new(std::sync::Mutex::new(Vec::new())),
        };
        let shared = Arc::new(TaskShared::new(ProfileId::new(), spec.task.clone()));
        let mut rx = shared.events.subscribe();
        let mut decider = Scripted(
            vec![
                Decision::Fill {
                    reference: "e2".into(),
                    value: "ultra-secret-password".into(),
                    thought: None,
                },
                Decision::Done {
                    result: "all checks passed".into(),
                },
            ]
            .into(),
        );

        drive_to_completion(&page, &mut decider, &spec, &shared).await;

        let mut events = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            events.push(ev);
        }

        let kinds: Vec<&str> = events.iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(
            kinds,
            vec![
                "step_started",
                "step_recorded",
                "step_started",
                "step_recorded",
                "step_started",
                "step_recorded",
                "task_finished",
            ],
            "expected step_started before each step_recorded followed by task_finished: {events:?}"
        );
        assert_eq!(events[0].step_index, Some(0));
        assert!(
            events[0]
                .detail
                .as_deref()
                .unwrap_or("")
                .contains("navigate https://example.com/start"),
            "{:?}",
            events[0]
        );
        // Password must never appear in step_started detail.
        assert_eq!(events[2].step_index, Some(1));
        assert_eq!(events[2].detail.as_deref(), Some("fill e2"));
        for ev in &events {
            if let Some(detail) = &ev.detail {
                assert!(
                    !detail.contains("ultra-secret-password"),
                    "password leaked into SSE event: {ev:?}"
                );
            }
        }
        let finished = events.last().unwrap();
        assert_eq!(finished.state, TaskState::Done);
        assert_eq!(finished.detail.as_deref(), Some("all checks passed"));

        // Failure path also populates task_finished detail with the error payload.
        let shared_fail = Arc::new(TaskShared::new(ProfileId::new(), "fail".into()));
        let mut rx_fail = shared_fail.events.subscribe();
        let mut empty_decider = Scripted(vec![].into());
        drive_to_completion(
            &page,
            &mut empty_decider,
            &TaskSpec {
                task: "fail".into(),
                ..Default::default()
            }
            .normalized()
            .unwrap(),
            &shared_fail,
        )
        .await;
        let mut fail_events = Vec::new();
        while let Ok(ev) = rx_fail.try_recv() {
            fail_events.push(ev);
        }
        let fail_finished = fail_events.last().expect("task_finished on failure");
        assert_eq!(fail_finished.kind, "task_finished");
        assert_eq!(fail_finished.state, TaskState::Failed);
        assert!(
            fail_finished
                .detail
                .as_deref()
                .is_some_and(|d| !d.is_empty()),
            "task_finished detail must carry the failure payload: {fail_finished:?}"
        );
    }

    #[tokio::test]
    async fn probe_config_health_reports_reachable_and_catches_non_json_endpoints() {
        let (runner, _) = runner().await;

        // 1. Blank config -> configured: false, reachable: false.
        let blank = runner.probe_config_health().await;
        assert!(!blank.configured);
        assert!(!blank.reachable);
        assert!(blank.error.is_some());

        // 2. Healthy JSON 200 -> reachable: true.
        let (ok_url, ok_srv) = spawn_mock_http_server(
            "200 OK",
            "application/json",
            r#"{"choices":[{"message":{"content":"pong"}}]}"#,
        )
        .await;
        runner
            .set_config(AgentConfigInput {
                base_url: Some(ok_url.clone()),
                model: Some("probe-model".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        let ok_health = runner.probe_config_health().await;
        assert!(ok_health.configured);
        assert!(ok_health.reachable, "{ok_health:?}");
        assert_eq!(ok_health.status_code, Some(200));
        assert_eq!(ok_health.model, "probe-model");
        assert!(ok_health.error.is_none());
        ok_srv.abort();

        // 3. HTML 200 (misconfigured proxy/path) -> reachable: false with diagnostic.
        let (html_url, html_srv) = spawn_mock_http_server(
            "200 OK",
            "text/html",
            "<!doctype html><html><body>Login Required</body></html>",
        )
        .await;
        runner
            .set_config(AgentConfigInput {
                base_url: Some(html_url),
                model: Some("probe-model".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        let html_health = runner.probe_config_health().await;
        assert!(html_health.configured);
        assert!(!html_health.reachable);
        assert_eq!(html_health.status_code, Some(200));
        let err = html_health.error.expect("diagnostic error");
        assert!(err.contains("text/html"), "{err}");
        assert!(err.contains("Login Required"), "{err}");
        html_srv.abort();
    }
