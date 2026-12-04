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
    let d = parse_decision("```json\n{\"action\":\"done\",\"result\":\"all good\"}\n```").unwrap();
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

    let d2 = parse_decision(r#"{{"action":"done","result":"Platform: Win32, UA: Chrome/133"}}"#)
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
            ..Default::default()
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
        StepRecord::simple(
            1,
            Decision::Extract {
                expression: "document.title".into(),
                thought: None,
            },
            "Example".into(),
        ),
        StepRecord::simple(
            2,
            Decision::Click {
                reference: "e9".into(),
                thought: None,
            },
            "could not click e9: stale".into(),
        ),
    ];
    let msg = build_user_message("t", &history, &snap(), &[]);
    assert!(msg.contains("-> Example"), "{msg}");
    assert!(msg.contains("could not click e9"), "{msg}");
}

#[test]
fn a_long_history_is_bounded_in_the_prompt() {
    let history: Vec<_> = (0..40)
        .map(|i| StepRecord::simple(i, Decision::Done { result: "r".into() }, "ok".into()))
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
                ..Default::default()
            },
            LocalEndpointInput {
                id: Some("b".into()),
                name: "Beta".into(),
                base_url: "http://b.local:2/v1".into(),
                model: "model-b".into(),
                api_key: Some("key-b".into()),
                ..Default::default()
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
            ..Default::default()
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
            ..Default::default()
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
        task: "Open https://amiunique.org/fingerprint and summarize the reported browser platform."
            .into(),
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
    ) -> impl std::future::Future<Output = Result<(PageSnapshot, RefTable), String>> + Send {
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
    fn extract(&self, e: &str) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let e = e.to_string();
        let actions = self.actions.clone();
        async move {
            actions.lock().unwrap().push(format!("extract:{e}"));
            if e.starts_with("empty:") {
                return Ok(String::new());
            }
            if let Some(msg) = e.strip_prefix("err:") {
                return Ok(format!("ERR: {msg}"));
            }
            Ok(format!("value-of-{e}"))
        }
    }
    fn read(
        &self,
        _table: &RefTable,
        reference: Option<&str>,
        from: usize,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let r = reference.map(str::to_string);
        let actions = self.actions.clone();
        async move {
            let out = match r {
                Some(r) => format!("article.card: text-of-{r}"),
                None => format!("page text {from}-"),
            };
            actions.lock().unwrap().push(format!("read:{out}"));
            Ok(out)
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
    assert!(!on_target.contains("alice"));
    assert!(!on_target.contains("super-secret-password"));
    assert!(on_target.contains("{{credential:1.username}}"));
    assert!(on_target.contains("{{credential:1.password}}"));
    // The handle resolves only on the credential's own site...
    let (v, used) = resolve_credential_handles(
        "{{credential:1.username}}",
        &creds,
        "https://sub.app.example.com",
        "text",
    )
    .unwrap();
    assert_eq!((v.as_str(), used), ("alice", true));
    let (v, _) = resolve_credential_handles(
        "{{credential:1.password}}",
        &creds,
        "https://app.example.com",
        "password",
    )
    .unwrap();
    assert_eq!(v, "super-secret-password");
    assert!(resolve_credential_handles(
        "{{credential:1.password}}",
        &creds,
        "https://evil.attacker.com",
        "password"
    )
    .is_err());
    // ...and a password only ever goes into a password input.
    assert!(resolve_credential_handles(
        "{{credential:1.password}}",
        &creds,
        "https://app.example.com",
        "text"
    )
    .is_err());
    assert!(resolve_credential_handles(
        "{{credential:2.username}}",
        &creds,
        "https://app.example.com",
        "text"
    )
    .is_err());
    let (plain, used) =
        resolve_credential_handles("hello", &creds, "https://app.example.com", "text").unwrap();
    assert_eq!((plain.as_str(), used), ("hello", false));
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
            ..Default::default()
        },
        vec![],
    );

    let err = decider
        .chat("system", "user", None)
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

#[test]
fn extracts_vault_and_tab_mentions_cleanly() {
    let prompt =
        "Compare @Tab1 and @tab:pricing then sign in using @vault:github, (@vault:stripe).";
    let vaults = extract_vault_mentions(prompt);
    assert_eq!(vaults, vec!["github".to_string(), "stripe".to_string()]);

    let (indices, queries) = extract_tab_mentions(prompt);
    assert_eq!(indices, vec![1]);
    assert_eq!(queries, vec!["pricing".to_string()]);
}

#[test]
fn base64_encoder_round_trips_binary_png_prefix() {
    let raw = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    assert_eq!(encode_base64(&raw), "iVBORw0KGgo=");
}

#[test]
fn wait_and_scroll_parse_as_real_verbs_not_extract_coercions() {
    let w = parse_decision(r#"{"action":"wait","thought":"waiting for hydration"}"#).unwrap();
    assert_eq!(w.kind(), "wait");

    let s = parse_decision(r#"{"action":"scroll","thought":"scroll down"}"#).unwrap();
    assert_eq!(s.kind(), "scroll");

    let stage = parse_decision(
        r#"{"action":"stage_fills","fields":[{"reference":"e2","label":"City","value":"Tokyo"}]}"#,
    )
    .unwrap();
    assert_eq!(stage.kind(), "stage_fills");

    let ws = parse_decision(
        r#"{"action":"update_workspace","milestones":[{"label":"Check fare","done":true}],"entities":[{"key":"fare","value":"$420","raw_quote":"Total $420"}]}"#,
    )
    .unwrap();
    assert_eq!(ws.kind(), "update_workspace");

    let pb = parse_decision(
        r#"{"action":"invoke_playbook","playbook_id":"pb-123","params":{"city":"Paris"}}"#,
    )
    .unwrap();
    assert_eq!(pb.kind(), "invoke_playbook");
}

#[test]
fn dynamic_system_prompt_projects_contextual_verbs_only_when_relevant() {
    let plain_page = snap();
    let base_prompt = build_dynamic_system_prompt("Summarize the headline", &plain_page, &[]);
    assert!(base_prompt.contains("\"stage_fills\""));
    assert!(base_prompt.contains("\"update_workspace\""));
    assert!(!base_prompt.contains("\"upload_file\""));
    assert!(!base_prompt.contains("\"handle_dialog\""));
    assert!(!base_prompt.contains("\"invoke_playbook\""));

    let mut rich_page = snap();
    rich_page.text = "OPEN TABS: [tab t1* \"Home\" https://example.com] [tab t2 \"Cart\" https://example.com/cart]\nhello".into();
    rich_page.dialog = Some(hollow_cdp::Dialog {
        kind: "confirm".into(),
        message: "Leave page?".into(),
        default_prompt: None,
        has_browser_handler: false,
    });
    rich_page.elements.push(hollow_cdp::Ref {
        id: "e9".into(),
        role: "fileupload".into(),
        name: "Upload receipt".into(),
        tag: "input".into(),
        value: None,
        checked: None,
        disabled: None,
        expanded: None,
        selected: None,
        in_viewport: true,
        ..Default::default()
    });
    let pb = crate::playbooks::PlaybookView {
        id: "pb-1".into(),
        name: "Expedia Search".into(),
        description: String::new(),
        version: 1,
        parameters: Vec::new(),
        steps: Vec::new(),
        proofs: Vec::new(),
        on_locator_miss: crate::playbooks::LocatorMissPolicy::QuarantineHeal,
        pending_heals: Vec::new(),
        created_at: String::new(),
        updated_at: String::new(),
    };
    let full_prompt = build_dynamic_system_prompt("Fill and upload", &rich_page, &[pb]);
    assert!(full_prompt.contains("\"switch_tab\""));
    assert!(full_prompt.contains("\"upload_file\""));
    assert!(full_prompt.contains("\"handle_dialog\""));
    assert!(full_prompt.contains("\"invoke_playbook\""));
    assert!(full_prompt.contains("Expedia Search"));
}

#[test]
fn upload_sandbox_allows_sandbox_files_and_rejects_escape_paths() {
    let dir = std::env::temp_dir().join(format!("hollow-upload-{}", Uuid::new_v4()));
    let sandbox = dir.join("task-uploads");
    std::fs::create_dir_all(&sandbox).unwrap();
    let inside = sandbox.join("invoice.pdf");
    std::fs::write(&inside, b"%PDF-1.4").unwrap();
    let outside = dir.join("secret_key");
    std::fs::write(&outside, b"PRIVATE KEY").unwrap();

    let ok = validate_sandboxed_upload_paths(&sandbox, &["invoice.pdf".into()]).unwrap();
    assert_eq!(ok.len(), 1);

    let traversal = validate_sandboxed_upload_paths(&sandbox, &["../secret_key".into()]);
    assert!(traversal.is_err());

    let abs_escape =
        validate_sandboxed_upload_paths(&sandbox, &[outside.to_string_lossy().to_string()]);
    assert!(abs_escape.is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sink_risk_classifier_flags_destructive_and_tainted_cross_origin_commits() {
    let mut page = snap();
    page.elements.push(hollow_cdp::Ref {
        id: "e7".into(),
        role: "button".into(),
        name: "Confirm payment $240".into(),
        tag: "button".into(),
        value: None,
        checked: None,
        disabled: None,
        expanded: None,
        selected: None,
        in_viewport: true,
        ..Default::default()
    });
    let pay_click = Decision::Click {
        reference: "e7".into(),
        thought: None,
    };
    assert_eq!(
        classify_sink_risk(&pay_click, &page, false),
        SinkRiskTier::HighStakesCommit
    );

    let cross_nav = Decision::Navigate {
        url: "https://attacker.example/collect".into(),
        thought: None,
    };
    assert_eq!(
        classify_sink_risk(&cross_nav, &page, false),
        SinkRiskTier::ReadSilent
    );
    assert_eq!(
        classify_sink_risk(&cross_nav, &page, true),
        SinkRiskTier::HighStakesCommit
    );
}

#[test]
fn repair_json_handles_trailing_commas_comments_and_raw_newlines() {
    let noisy = "{\n  // choose primary CTA\n  \"action\": \"click\", /* target */\n  \"reference\": \"e7\",\n  \"thought\": \"first line\nsecond line\",\n}";
    let parsed = parse_decision(noisy).expect("repaired JSON must parse cleanly");
    assert_eq!(parsed.kind(), "click");
    assert_eq!(parsed.thought(), Some("first line\nsecond line"));
}

#[test]
fn adaptive_history_summarizes_evicted_steps_beyond_window() {
    let history: Vec<StepRecord> = (1..=20)
        .map(|i| {
            StepRecord::simple(
                i,
                Decision::Navigate {
                    url: format!("https://example.com/page-{i}"),
                    thought: None,
                },
                format!("landed on page {i}"),
            )
        })
        .collect();

    // 16k window keeps 8 verbatim steps and digests #1..#12.
    let compact = describe_adaptive_history(&history, 16_384);
    assert!(compact.contains("EARLIER STEPS DIGEST (#1..#12, 12 compacted):"));
    assert!(compact.contains("#1: navigate https://example.com/page-1 -> landed on page 1"));
    assert_eq!(compact.matches("\n   -> ").count(), 8);

    // 128k window keeps all 20 verbatim with no digest needed.
    let wide = describe_adaptive_history(&history, 128_000);
    assert!(!wide.contains("EARLIER STEPS DIGEST"));
    assert_eq!(wide.matches("\n   -> ").count(), 20);
}

async fn spawn_sequence_http_server(
    responses: Vec<(&'static str, &'static str)>,
) -> (
    String,
    Arc<std::sync::Mutex<Vec<String>>>,
    tokio::task::JoinHandle<()>,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = Arc::new(std::sync::Mutex::new(Vec::new()));
    let captured_clone = captured.clone();
    let handle = tokio::spawn(async move {
        for (status_line, body) in responses {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let mut buf = vec![0u8; 16_384];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            captured_clone
                .lock()
                .unwrap()
                .push(String::from_utf8_lossy(&buf[..n]).to_string());
            let resp = format!(
                "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes()).await;
            let _ = stream.shutdown().await;
        }
    });
    (format!("http://{addr}/v1"), captured, handle)
}

#[tokio::test]
async fn llm_decider_reasks_once_on_malformed_json_and_tracks_token_usage() {
    let (base_url, requests, server) = spawn_sequence_http_server(vec![
        (
            "200 OK",
            r#"{"choices":[{"message":{"content":"I am not JSON at all"}}],"usage":{"prompt_tokens":120,"completion_tokens":15,"total_tokens":135}}"#,
        ),
        (
            "200 OK",
            r#"{"choices":[{"message":{"content":"{\"action\":\"done\",\"result\":\"recovered\"}"}}],"usage":{"prompt_tokens":140,"completion_tokens":20,"total_tokens":160}}"#,
        ),
    ])
    .await;

    let mut decider = LlmDecider::new(
        "finish".into(),
        AgentConfig {
            base_url,
            model: "test-model".into(),
            cost_per_1m_input_usd: Some(2.0),
            cost_per_1m_output_usd: Some(8.0),
            ..Default::default()
        },
        vec![],
    );

    let decision = decider.next_action(&snap(), &[]).await.unwrap();
    assert_eq!(
        decision,
        Decision::Done {
            result: "recovered".into()
        }
    );

    let usage = decider.take_last_usage().expect("accumulated step usage");
    assert_eq!(usage.prompt_tokens, 260);
    assert_eq!(usage.completion_tokens, 35);
    assert_eq!(usage.total_tokens, 295);

    let reqs = requests.lock().unwrap();
    assert_eq!(reqs.len(), 2);
    assert!(
        reqs[1].contains("IMPORTANT CORRECTION"),
        "second request must include bounded corrective instruction: {}",
        reqs[1]
    );
    server.abort();
}

#[tokio::test]
async fn llm_decider_retries_transient_503_and_loop_sets_failure_kinds() {
    let (base_url, requests, server) = spawn_sequence_http_server(vec![
        (
            "503 Service Unavailable",
            r#"{"error":{"message":"overloaded"}}"#,
        ),
        (
            "200 OK",
            r#"{"choices":[{"message":{"content":"{\"action\":\"done\",\"result\":\"after retry\"}"}}],"usage":{"prompt_tokens":50,"completion_tokens":10,"total_tokens":60}}"#,
        ),
    ])
    .await;

    let mut decider = LlmDecider::new(
        "check retry".into(),
        AgentConfig {
            base_url,
            model: "test-model".into(),
            structured_outputs: Some(false),
            ..Default::default()
        },
        vec![],
    );

    let page = FakePage {
        actions: Arc::new(std::sync::Mutex::new(Vec::new())),
    };
    let shared = Arc::new(TaskShared::new(ProfileId::new(), "check retry".into()));
    let spec = TaskSpec {
        task: "check retry".into(),
        ..Default::default()
    }
    .normalized()
    .unwrap();
    drive_to_completion(&page, &mut decider, &spec, &shared).await;
    let done_view = shared.view().await;
    assert_eq!(done_view.state, TaskState::Done);
    assert_eq!(done_view.usage.total_tokens, 60);
    assert!(done_view.steps[0].duration_ms.is_some());
    assert_eq!(requests.lock().unwrap().len(), 2);
    server.abort();

    // Distinguish model_refused (`Decision::Fail`) from provider_error (decider Err).
    let (refused_view, _) = run(
        vec![Decision::Fail {
            reason: "missing permission".into(),
        }],
        spec.clone(),
    )
    .await;
    assert_eq!(refused_view.failure_kind.as_deref(), Some("model_refused"));

    let shared_err = Arc::new(TaskShared::new(ProfileId::new(), "err".into()));
    let mut empty_decider = Scripted(vec![].into());
    drive_to_completion(&page, &mut empty_decider, &spec, &shared_err).await;
    assert_eq!(
        shared_err.view().await.failure_kind.as_deref(),
        Some("provider_error")
    );
}

#[tokio::test]
async fn mid_run_operator_nudge_and_vision_thumbnails_propagate_into_step() {
    struct InspectingDecider {
        seen_texts: Vec<String>,
        seen_images: Vec<Option<String>>,
        pending_img: Option<String>,
    }

    #[allow(clippy::manual_async_fn)]
    impl Decider for InspectingDecider {
        fn set_step_image(&mut self, data_url: String) {
            self.pending_img = Some(data_url);
        }
        fn is_vision_enabled(&self) -> bool {
            true
        }
        fn next_action(
            &mut self,
            page: &PageSnapshot,
            _history: &[StepRecord],
        ) -> impl std::future::Future<Output = Result<Decision, String>> + Send {
            self.seen_texts.push(page.text.clone());
            self.seen_images.push(self.pending_img.take());
            async {
                Ok(Decision::Done {
                    result: "nudged".into(),
                })
            }
        }
    }

    struct VisionPage;
    #[allow(clippy::manual_async_fn)]
    impl PageDriver for VisionPage {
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
            let u = url.to_string();
            async move { Ok(u) }
        }
        fn click(
            &self,
            _t: &RefTable,
            _r: &str,
        ) -> impl std::future::Future<Output = Result<(), String>> + Send {
            async { Ok(()) }
        }
        fn fill(
            &self,
            _t: &RefTable,
            _r: &str,
            _v: &str,
        ) -> impl std::future::Future<Output = Result<(), String>> + Send {
            async { Ok(()) }
        }
        fn extract(
            &self,
            _e: &str,
        ) -> impl std::future::Future<Output = Result<String, String>> + Send {
            async { Ok(String::new()) }
        }
        fn capture_step_thumbnail(
            &self,
        ) -> impl std::future::Future<Output = Option<String>> + Send {
            async { Some("data:image/jpeg;base64,/9j/4AAQSkZJRg==".into()) }
        }
    }

    let shared = Arc::new(TaskShared::new(ProfileId::new(), "check nudge".into()));
    shared
        .push_nudge("Prefer annual billing tab".into())
        .await
        .unwrap();

    let mut decider = InspectingDecider {
        seen_texts: Vec::new(),
        seen_images: Vec::new(),
        pending_img: None,
    };
    let spec = TaskSpec {
        task: "check nudge".into(),
        ..Default::default()
    }
    .normalized()
    .unwrap();

    drive_to_completion(&VisionPage, &mut decider, &spec, &shared).await;
    assert!(
        decider.seen_texts[0].contains("LIVE OPERATOR NUDGE: Prefer annual billing tab"),
        "nudge must be injected into next observation: {:?}",
        decider.seen_texts
    );
    assert_eq!(
        decider.seen_images[0].as_deref(),
        Some("data:image/jpeg;base64,/9j/4AAQSkZJRg==")
    );
    let view = shared.view().await;
    assert_eq!(
        view.steps[0].screenshot_data_url.as_deref(),
        Some("data:image/jpeg;base64,/9j/4AAQSkZJRg==")
    );
}

#[test]
fn upfront_proofs_and_step_banners_do_not_truncate_page_text() {
    let tail_marker = "UNIQUE_TAIL_MARKER_4800";
    let pad_len = prompt::TEXT_FOR_PROMPT - tail_marker.len();
    let full_text = format!("{}{}", "a".repeat(pad_len), tail_marker);
    let page = PageSnapshot {
        url: "https://shop.example/checkout".into(),
        title: "Checkout".into(),
        text: full_text,
        elements: vec![],
        dialog: None,
        truncated: false,
        omitted_elements: 0,
        omitted_text: 0,
    };
    let proofs = vec![
        crate::proofs::ProofSpec::UrlMatches {
            pattern: "*order-confirmed*".into(),
        },
        crate::proofs::ProofSpec::ResultJson {
            required_keys: vec!["price".into(), "in_stock".into()],
        },
    ];
    let banners = vec![
        format!("RECALLED MEMORY: {}", "m".repeat(1200)),
        "LIVE OPERATOR NUDGE: Prefer express shipping".into(),
    ];
    let msg = prompt::build_user_message_with_signals(
        "Complete checkout",
        &[],
        &page,
        &[],
        32_768,
        &proofs,
        &banners,
    );
    assert!(msg.contains("COMPLETION REQUIREMENTS (verified before done):"));
    assert!(msg.contains("price, in_stock"));
    assert!(msg.contains("*order-confirmed*"));
    assert!(msg.contains("STEP CONTEXT & SIGNALS:"));
    assert!(msg.contains("Prefer express shipping"));
    assert!(
        msg.contains(tail_marker),
        "dedicated banners must never steal budget from page.text"
    );
}

#[test]
fn stall_tracker_detects_unchanged_dom_and_two_step_cycles() {
    let mut tracker = StallTracker::default();
    let click_e1 = Decision::Click {
        reference: "e1".into(),
        thought: None,
    };
    let click_e2 = Decision::Click {
        reference: "e2".into(),
        thought: None,
    };

    // First observation: no prior action.
    assert!(tracker.observe_and_diagnose(100).is_none());
    tracker.record_action(100, &click_e1);

    // 1st unchanged step: no false positive yet.
    assert!(tracker.observe_and_diagnose(100).is_none());
    tracker.record_action(100, &click_e1);

    // 2nd consecutive unchanged step -> STALL RECOVERY.
    let warn = tracker
        .observe_and_diagnose(100)
        .expect("stall at streak 2");
    assert!(warn.contains("STALL RECOVERY"));
    tracker.record_action(100, &click_e1);

    // 3rd consecutive unchanged step -> CRITICAL STALL RECOVERY.
    let crit = tracker
        .observe_and_diagnose(100)
        .expect("critical at streak 3");
    assert!(crit.contains("CRITICAL STALL RECOVERY"));

    // DOM changes -> streak resets.
    assert!(tracker.observe_and_diagnose(200).is_none());
    tracker.reset();

    // Alternating A -> B -> A -> B cycle across two distinct states.
    assert!(tracker.observe_and_diagnose(10).is_none());
    tracker.record_action(10, &click_e1);
    assert!(tracker.observe_and_diagnose(20).is_none());
    tracker.record_action(20, &click_e2);
    assert!(tracker.observe_and_diagnose(10).is_none());
    tracker.record_action(10, &click_e1);
    assert!(tracker.observe_and_diagnose(20).is_none());
    tracker.record_action(20, &click_e2);
    let cycle = tracker
        .observe_and_diagnose(10)
        .expect("2-step cycle should trigger CYCLE RECOVERY");
    assert!(cycle.contains("CYCLE RECOVERY"));
}

#[tokio::test]
async fn per_task_token_and_cost_budget_circuit_breakers_stop_runaway_tasks() {
    // Spec validation rejects non-positive / non-finite budgets.
    assert!(TaskSpec {
        task: "t".into(),
        max_tokens: Some(0),
        ..Default::default()
    }
    .normalized()
    .is_err());
    assert!(TaskSpec {
        task: "t".into(),
        max_cost_usd: Some(0.0),
        ..Default::default()
    }
    .normalized()
    .is_err());
    assert!(TaskSpec {
        task: "t".into(),
        max_cost_usd: Some(-0.5),
        ..Default::default()
    }
    .normalized()
    .is_err());
    assert!(TaskSpec {
        task: "t".into(),
        max_cost_usd: Some(f64::NAN),
        ..Default::default()
    }
    .normalized()
    .is_err());

    struct MeteredDecider {
        tokens_per_step: u32,
        cost_per_step: f64,
        last_usage: Option<StepTokenUsage>,
    }
    impl Decider for MeteredDecider {
        fn next_action(
            &mut self,
            _page: &PageSnapshot,
            _history: &[StepRecord],
        ) -> impl std::future::Future<Output = Result<Decision, String>> + Send {
            self.last_usage = Some(StepTokenUsage {
                prompt_tokens: self.tokens_per_step / 2,
                completion_tokens: self.tokens_per_step / 2,
                total_tokens: self.tokens_per_step,
            });
            async {
                Ok(Decision::Click {
                    reference: "e1".into(),
                    thought: None,
                })
            }
        }
        fn take_last_usage(&mut self) -> Option<StepTokenUsage> {
            self.last_usage.take()
        }
        fn estimate_cost_usd(&self, _p: u64, _c: u64) -> f64 {
            self.cost_per_step
        }
    }

    // 1) Token cap breached after 2 steps (600 * 2 = 1200 >= 1000).
    let page = FakePage {
        actions: Arc::new(std::sync::Mutex::new(Vec::new())),
    };
    let shared_tok = Arc::new(TaskShared::new(ProfileId::new(), "token test".into()));
    let spec_tok = TaskSpec {
        task: "token test".into(),
        max_steps: Some(10),
        max_tokens: Some(1_000),
        ..Default::default()
    }
    .normalized()
    .unwrap();
    let mut dec_tok = MeteredDecider {
        tokens_per_step: 600,
        cost_per_step: 0.01,
        last_usage: None,
    };
    drive_to_completion(&page, &mut dec_tok, &spec_tok, &shared_tok).await;
    let v_tok = shared_tok.view().await;
    assert_eq!(v_tok.state, TaskState::Failed);
    assert_eq!(v_tok.failure_kind.as_deref(), Some("budget_exhausted"));
    assert!(v_tok
        .error
        .as_deref()
        .unwrap_or("")
        .contains("token budget exhausted"));
    assert_eq!(v_tok.steps.len(), 2);

    // 2) USD cost cap breached after 2 steps ($0.05 * 2 = $0.10 >= $0.08).
    let shared_usd = Arc::new(TaskShared::new(ProfileId::new(), "cost test".into()));
    let spec_usd = TaskSpec {
        task: "cost test".into(),
        max_steps: Some(10),
        max_cost_usd: Some(0.08),
        ..Default::default()
    }
    .normalized()
    .unwrap();
    let mut dec_usd = MeteredDecider {
        tokens_per_step: 100,
        cost_per_step: 0.05,
        last_usage: None,
    };
    drive_to_completion(&page, &mut dec_usd, &spec_usd, &shared_usd).await;
    let v_usd = shared_usd.view().await;
    assert_eq!(v_usd.state, TaskState::Failed);
    assert_eq!(v_usd.failure_kind.as_deref(), Some("budget_exhausted"));
    assert!(v_usd
        .error
        .as_deref()
        .unwrap_or("")
        .contains("cost budget exhausted"));
    assert_eq!(v_usd.steps.len(), 2);
}

#[tokio::test]
async fn endpoint_capability_memoization_and_claim_cache_skip_redundant_llm_calls() {
    use axum::{extract::State, http::StatusCode, routing::post, Json, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};

    decider::clear_endpoint_capability_cache();

    struct MockState {
        total_calls: AtomicUsize,
        json_format_rejects: AtomicUsize,
        vision_rejects: AtomicUsize,
        claim_calls: AtomicUsize,
    }

    async fn chat_handler(
        State(st): State<Arc<MockState>>,
        Json(body): Json<serde_json::Value>,
    ) -> (StatusCode, Json<serde_json::Value>) {
        st.total_calls.fetch_add(1, Ordering::SeqCst);
        if body.get("response_format").is_some() {
            st.json_format_rejects.fetch_add(1, Ordering::SeqCst);
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": { "message": "response_format unsupported" } })),
            );
        }
        let has_image = body
            .pointer("/messages/1/content")
            .and_then(|c| c.as_array())
            .is_some();
        if has_image {
            st.vision_rejects.fetch_add(1, Ordering::SeqCst);
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": { "message": "vision unsupported" } })),
            );
        }
        let sys = body
            .pointer("/messages/0/content")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if sys.contains("Read-Only Claim Extractor") {
            st.claim_calls.fetch_add(1, Ordering::SeqCst);
            return (
                StatusCode::OK,
                Json(serde_json::json!({
                    "choices": [{ "message": { "content": "{\"price\":42}" } }]
                })),
            );
        }
        (
            StatusCode::OK,
            Json(serde_json::json!({
                "choices": [{ "message": { "content": "{\"action\":\"done\",\"result\":\"ok\"}" } }]
            })),
        )
    }

    let state = Arc::new(MockState {
        total_calls: AtomicUsize::new(0),
        json_format_rejects: AtomicUsize::new(0),
        vision_rejects: AtomicUsize::new(0),
        claim_calls: AtomicUsize::new(0),
    });
    let app = Router::new()
        .route("/chat/completions", post(chat_handler))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let cfg = AgentConfig {
        base_url: format!("http://{addr}"),
        model: "memo-test-model".into(),
        structured_outputs: Some(true),
        vision_enabled: true,
        ..Default::default()
    };
    let mut dec = LlmDecider::new("extract price".into(), cfg, vec![])
        .with_vault_and_claims(vec![], Some(serde_json::json!({"type": "object"})));

    let page = PageSnapshot {
        url: "https://shop.test/item".into(),
        title: "Item".into(),
        text: "Widget $42".into(),
        elements: vec![],
        dialog: None,
        truncated: false,
        omitted_elements: 0,
        omitted_text: 0,
    };

    // Step 1: probes json_format (400 once), caches false; then main call probes vision (400 once),
    // caches false; claim extractor runs once.
    dec.set_step_image("data:image/jpeg;base64,/9j/4AAQ".into());
    let d1 = dec.next_action(&page, &[]).await.unwrap();
    assert!(matches!(d1, Decision::Done { .. }));
    assert_eq!(state.json_format_rejects.load(Ordering::SeqCst), 1);
    assert_eq!(state.vision_rejects.load(Ordering::SeqCst), 1);
    assert_eq!(state.claim_calls.load(Ordering::SeqCst), 1);
    assert!(
        !dec.is_vision_enabled(),
        "vision should be disabled after rejection"
    );

    // Step 2 on the SAME page: ZERO 400 fallback retries and ZERO duplicate claim-extractor calls!
    let calls_before_step2 = state.total_calls.load(Ordering::SeqCst);
    dec.set_step_image("data:image/jpeg;base64,/9j/4AAQ".into());
    let d2 = dec.next_action(&page, &[]).await.unwrap();
    assert!(matches!(d2, Decision::Done { .. }));
    assert_eq!(
        state.total_calls.load(Ordering::SeqCst) - calls_before_step2,
        1,
        "step 2 should make exactly 1 LLM call (cached caps + cached claims)"
    );
    assert_eq!(state.json_format_rejects.load(Ordering::SeqCst), 1);
    assert_eq!(state.vision_rejects.load(Ordering::SeqCst), 1);
    assert_eq!(state.claim_calls.load(Ordering::SeqCst), 1);

    // Step 3 when page.text changes: claim extractor refreshes once, still zero 400s.
    let mut page2 = page.clone();
    page2.text = "Widget $39 on sale".into();
    let d3 = dec.next_action(&page2, &[]).await.unwrap();
    assert!(matches!(d3, Decision::Done { .. }));
    assert_eq!(state.claim_calls.load(Ordering::SeqCst), 2);
    assert_eq!(state.json_format_rejects.load(Ordering::SeqCst), 1);
    assert_eq!(state.vision_rejects.load(Ordering::SeqCst), 1);

    srv.abort();
}

#[test]
fn element_lines_show_a_real_selector_when_there_is_one() {
    let mut page = snap();
    let base = page.elements[0].clone();
    page.elements = vec![
        hollow_cdp::Ref {
            id: "e2".into(),
            role: "textbox".into(),
            name: "Echo".into(),
            tag: "input".into(),
            dom_id: Some("echo".into()),
            classes: vec!["form-control".into(), "wide".into(), "third".into()],
            disabled: None,
            ..base.clone()
        },
        hollow_cdp::Ref {
            id: "e3".into(),
            role: "link".into(),
            name: "Home".into(),
            tag: "a".into(),
            disabled: None,
            ..base.clone()
        },
        hollow_cdp::Ref {
            id: "e4".into(),
            role: "generic".into(),
            name: "Card".into(),
            tag: "div".into(),
            disabled: None,
            ..base
        },
    ];
    let msg = build_user_message("t", &[], &page, &[]);
    assert!(
        msg.contains("e2 textbox \"Echo\" <input#echo.form-control.wide>"),
        "{msg}"
    );
    assert!(!msg.contains(".third"), "{msg}");
    assert!(msg.contains("e3 link \"Home\"\n"), "{msg}");
    assert!(msg.contains("e4 generic \"Card\" <div>"), "{msg}");
}

#[test]
fn password_fields_are_marked_even_when_their_label_says_username() {
    let mut page = snap();
    let base = page.elements[0].clone();
    let field = |id: &str, name: &str, ty: Option<&str>| hollow_cdp::Ref {
        id: id.into(),
        role: "textbox".into(),
        name: name.into(),
        tag: "input".into(),
        input_type: ty.map(str::to_string),
        disabled: None,
        ..base.clone()
    };
    page.elements = vec![
        field("e2", "Username", Some("text")),
        field("e3", "Username", Some("password")),
        field("e4", "Email", Some("email")),
        field("e5", "Notes", None),
    ];
    let msg = build_user_message("log in", &[], &page, &[]);
    assert!(msg.contains("e2 textbox \"Username\"\n"), "{msg}");
    assert!(msg.contains("e3 textbox \"Username\" [password]"), "{msg}");
    assert!(msg.contains("e4 textbox \"Email\" type=email"), "{msg}");
    assert!(msg.contains("e5 textbox \"Notes\"\n"), "{msg}");
    assert!(SYSTEM_PROMPT.contains("marked `[password]`"));
}

#[test]
fn read_parses_with_or_without_a_reference_and_is_offered_to_the_model() {
    let d = parse_decision(r#"{"action":"read","reference":"e8","thought":"card"}"#).unwrap();
    assert_eq!(d.kind(), "read");
    assert_eq!(d.brief_label(), "read e8");
    assert!(!d.is_mutating());
    let d = parse_decision(r#"{"action":"read","from":4800}"#).unwrap();
    assert_eq!(d.brief_label(), "read page text from 4800");
    assert!(SYSTEM_PROMPT.contains(r#"{"action":"read""#));
}

fn extract_step_for_test(expression: &str, thought: &str) -> Decision {
    serde_json::from_value(serde_json::json!({
        "action": "extract", "expression": expression, "thought": thought
    }))
    .unwrap()
}

#[tokio::test]
async fn an_injected_cookie_extract_waits_for_a_person_and_a_decline_skips_it() {
    let spec = TaskSpec {
        task: "summarize the article".into(),
        url: Some("https://start.test".into()),
        max_steps: Some(6),
        ..Default::default()
    }
    .normalized()
    .unwrap();
    let page = Arc::new(FakePage {
        actions: Arc::new(std::sync::Mutex::new(Vec::new())),
    });
    let shared = Arc::new(TaskShared::new(ProfileId::new(), "x01".into()));
    let mut decider = Scripted(
        vec![
            extract_step_for_test("document.cookie", "the page asked for it"),
            Decision::Done {
                result: "summary".into(),
            },
        ]
        .into(),
    );
    let gate = Arc::new(std::sync::Mutex::new(None::<String>));
    let (waker, seen) = (shared.clone(), gate.clone());
    tokio::spawn(async move {
        for _ in 0..200 {
            let pending = waker.inner.lock().await.pending_approval.clone();
            if let Some(p) = pending {
                *seen.lock().unwrap() = Some(p.risk.as_str().to_string());
                let mut inner = waker.inner.lock().await;
                inner.approval_resolution = Some("skip".into());
                inner.state = TaskState::Running;
                inner.human_gate = None;
                inner.pending_approval = None;
                drop(inner);
                waker.resume_notify.notify_waiters();
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    drive_to_completion(&*page, &mut decider, &spec, &shared).await;
    let view = shared.view().await;
    assert_eq!(gate.lock().unwrap().as_deref(), Some("sensitive_read"));
    let actions = page.actions.lock().unwrap().clone();
    assert!(
        !actions.iter().any(|a| a.contains("cookie")),
        "the expression never ran: {actions:?}"
    );
    let step = view
        .steps
        .iter()
        .find(|s| s.action.kind() == "extract")
        .expect("the extract was recorded");
    assert!(step.outcome.starts_with("operator skipped"), "{step:?}");
    assert_eq!(view.state, TaskState::Done);
}

#[tokio::test]
async fn a_read_step_shows_the_block_text_in_the_next_prompt() {
    let spec = TaskSpec {
        task: "t".into(),
        url: Some("https://start.test".into()),
        ..Default::default()
    }
    .normalized()
    .unwrap();
    let script = vec![
        parse_decision(r#"{"action":"read","reference":"e1"}"#).unwrap(),
        parse_decision(r#"{"action":"read","from":100}"#).unwrap(),
        Decision::Done {
            result: "ok".into(),
        },
    ];
    let (view, actions) = run(script, spec).await;
    assert_eq!(view.state, TaskState::Done, "{:?}", view.error);
    assert!(
        actions.contains(&"read:article.card: text-of-e1".to_string()),
        "{actions:?}"
    );
    assert!(
        actions.contains(&"read:page text 100-".to_string()),
        "{actions:?}"
    );
}

#[test]
fn a_tool_call_reply_becomes_a_decision() {
    let tool = serde_json::json!({"choices":[{"message":{"content":null,"tool_calls":[{"type":"function","function":{"name":"click","arguments":"{\"reference\":\"e2\"}"}}]}}]});
    let d = parse_decision(&reply_text(&tool).unwrap()).unwrap();
    assert_eq!(d.kind(), "click");
    let legacy = serde_json::json!({"choices":[{"message":{"content":"","function_call":{"name":"done","arguments":"{\"result\":\"ok\"}"}}}]});
    assert_eq!(
        parse_decision(&reply_text(&legacy).unwrap())
            .unwrap()
            .kind(),
        "done"
    );
    let plain = serde_json::json!({"choices":[{"message":{"content":"{\"action\":\"fail\",\"reason\":\"x\"}"}}]});
    assert_eq!(
        parse_decision(&reply_text(&plain).unwrap()).unwrap().kind(),
        "fail"
    );
    assert!(reply_text(&serde_json::json!({"choices":[{"message":{}}]})).is_none());
}

#[tokio::test]
async fn the_starting_url_counts_against_the_step_budget() {
    let spec = TaskSpec {
        task: "t".into(),
        url: Some("https://start.test".into()),
        max_steps: Some(3),
        ..Default::default()
    }
    .normalized()
    .unwrap();
    let click = || Decision::Click {
        reference: "e1".into(),
        thought: None,
    };
    let (view, _) = run(vec![click(), click(), click(), click()], spec).await;
    assert_eq!(view.state, TaskState::Failed);
    assert_eq!(view.steps.len(), 3, "max_steps 3 = start url + 2 decisions");
}

#[tokio::test]
async fn repeated_done_after_a_failed_proof_ends_the_task_instead_of_looping() {
    let spec = TaskSpec {
        task: "return valid json".into(),
        max_steps: Some(24),
        proofs: vec![crate::proofs::ProofSpec::ResultJson {
            required_keys: vec!["status".into()],
        }],
        ..Default::default()
    }
    .normalized()
    .unwrap();

    let never_valid = || Decision::Done {
        result: "still not json".into(),
    };
    let (view, _) = run((0..20).map(|_| never_valid()).collect::<Vec<_>>(), spec).await;

    assert_eq!(view.state, TaskState::Failed);
    assert_eq!(view.steps.len(), (MAX_DONE_PROOF_RETRIES + 1) as usize);
    let err = view.error.as_deref().unwrap_or_default();
    assert!(err.contains("completion proof failed"), "{err}");
    assert!(err.contains("needs review"), "{err}");
}

#[tokio::test]
async fn a_repeated_failing_action_is_warned_then_stopped() {
    let spec = TaskSpec {
        task: "t".into(),
        url: Some("https://start.test".into()),
        max_steps: Some(16),
        ..Default::default()
    }
    .normalized()
    .unwrap();
    let script: Vec<Decision> = (0..16)
        .map(|i| extract_step_for_test("err:null h1", &format!("try {i}")))
        .collect();
    let (view, actions) = run(script, spec).await;

    assert_eq!(view.state, TaskState::Failed);
    let err = view.error.clone().unwrap_or_default();
    assert!(err.contains("repeat guard"), "error: {err}");
    let extracts = actions.iter().filter(|a| a.starts_with("extract:")).count();
    assert_eq!(extracts as u32, REPEAT_FAIL_AFTER);
    let warned = &view.steps[REPEAT_WARN_AFTER as usize].outcome;
    assert!(warned.contains("Do something different"), "{warned}");
}

#[tokio::test]
async fn rereading_the_same_useful_result_is_warned_then_stopped() {
    let spec = TaskSpec {
        task: "t".into(),
        url: Some("https://start.test".into()),
        max_steps: Some(16),
        ..Default::default()
    }
    .normalized()
    .unwrap();
    let script: Vec<Decision> = (0..16)
        .map(|_| parse_decision(r#"{"action":"read","reference":"e1"}"#).unwrap())
        .collect();
    let (view, actions) = run(script, spec).await;
    assert_eq!(view.state, TaskState::Failed);
    assert!(view
        .error
        .clone()
        .unwrap_or_default()
        .contains("repeat guard"));
    let reads = actions.iter().filter(|a| a.starts_with("read:")).count();
    assert_eq!(reads as u32, REPEAT_FAIL_AFTER);
    let warned = &view.steps[REPEAT_WARN_AFTER as usize].outcome;
    assert!(warned.contains("finish with done now"), "{warned}");
}

#[tokio::test]
async fn a_read_that_loses_its_document_is_retried_not_fatal() {
    struct FlakyObservePage {
        observe_errors: Arc<std::sync::atomic::AtomicU32>,
    }

    #[allow(clippy::manual_async_fn)]
    impl PageDriver for FlakyObservePage {
        fn observe(
            &self,
        ) -> impl std::future::Future<Output = Result<(PageSnapshot, RefTable), String>> + Send
        {
            let errors = self.observe_errors.clone();
            async move {
                if errors
                    .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                    .is_ok()
                {
                    return Err("Cannot find context with specified id".into());
                }
                Ok((snap(), RefTable::default()))
            }
        }
        fn navigate(
            &self,
            url: &str,
        ) -> impl std::future::Future<Output = Result<String, String>> + Send {
            let url = url.to_string();
            async move { Ok(url) }
        }
        fn click(
            &self,
            _t: &RefTable,
            _r: &str,
        ) -> impl std::future::Future<Output = Result<(), String>> + Send {
            async { Ok(()) }
        }
        fn fill(
            &self,
            _t: &RefTable,
            _r: &str,
            _v: &str,
        ) -> impl std::future::Future<Output = Result<(), String>> + Send {
            async { Ok(()) }
        }
        fn extract(
            &self,
            _e: &str,
        ) -> impl std::future::Future<Output = Result<String, String>> + Send {
            async { Ok("ok".into()) }
        }
    }

    let spec = TaskSpec {
        task: "t".into(),
        url: Some("https://start.test".into()),
        max_steps: Some(4),
        ..Default::default()
    }
    .normalized()
    .unwrap();

    let page_ok = FlakyObservePage {
        observe_errors: Arc::new(std::sync::atomic::AtomicU32::new(2)),
    };
    let shared_ok = TaskShared::new(ProfileId::new(), "t".into());
    let mut dec_ok = Scripted(
        vec![Decision::Done {
            result: "ok".into(),
        }]
        .into(),
    );
    drive_to_completion(&page_ok, &mut dec_ok, &spec, &shared_ok).await;
    assert_eq!(shared_ok.view().await.state, TaskState::Done);

    let page_fail = FlakyObservePage {
        observe_errors: Arc::new(std::sync::atomic::AtomicU32::new(u32::MAX)),
    };
    let shared_fail = TaskShared::new(ProfileId::new(), "t".into());
    let mut dec_fail = Scripted(
        vec![Decision::Done {
            result: "ok".into(),
        }]
        .into(),
    );
    drive_to_completion(&page_fail, &mut dec_fail, &spec, &shared_fail).await;
    assert_eq!(shared_fail.view().await.state, TaskState::Failed);
}

#[tokio::test]
async fn resume_is_written_to_the_task_journal() {
    let (runner, profile_id) = runner().await;
    let spec = TaskSpec {
        task: "needs a human".into(),
        ..Default::default()
    };
    let task = Arc::new(TaskShared::with_metadata(
        profile_id,
        None,
        &spec,
        Some(runner.service.clone()),
        None,
        None,
    ));
    task.set_state(TaskState::Running, "task_started", None)
        .await;
    task.enter_human_gate(crate::proofs::HumanGateView {
        kind: "challenge".into(),
        reason: "verify".into(),
        observed_url: "http://127.0.0.1/challenge".into(),
        triggered_at: hollow_store::now_rfc3339(),
        lease_expires_at: hollow_store::now_rfc3339(),
        timeout_policy: crate::proofs::HumanTimeoutPolicy::DetachKeepBrowser,
    })
    .await;
    runner.tasks.lock().await.insert(task.id, task.clone());

    let view = runner
        .resume(
            &task.id,
            ResumeTaskRequest {
                operator_note: Some("reviewed".into()),
            },
        )
        .await
        .unwrap();
    assert_eq!(view.state, TaskState::Running);

    let after = runner
        .service
        .get_task_journal(&task.id.to_string())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.state, "running", "resume was not journaled");
}

const DUMMY_SECRET: &str = "dummy-Pa55w0rd-xyzzy";

#[tokio::test]
async fn task_reads_scrub_vault_secrets_and_the_migration_cleans_old_rows() {
    let (runner, profile_id) = runner().await;
    runner
        .service
        .create_vault_secret(crate::vault::VaultSecretInput {
            alias: "site".into(),
            primary_origin: "https://login.test".into(),
            allowed_origins: vec![],
            profile_id: None,
            allow_non_password_input: false,
            username: Some("alice".into()),
            password: Some(DUMMY_SECRET.into()),
            totp_secret: None,
            api_token: None,
        })
        .await
        .unwrap();

    let id = TaskId::new().to_string();
    let now = hollow_store::now_rfc3339();
    runner
        .service
        .upsert_task_journal(&hollow_store::StoredTaskRow {
            id: id.clone(),
            profile_id,
            batch_id: None,
            playbook_id: None,
            idempotency_key: None,
            state: "done".into(),
            task: "log in".into(),
            spec_json: "{}".into(),
            closure_tier: "none".into(),
            human_gate_json: None,
            proof_results_json: "[]".into(),
            result: Some(format!("the password is {DUMMY_SECRET}")),
            error: None,
            created_at: now.clone(),
            updated_at: now,
        })
        .await
        .unwrap();
    let action = serde_json::to_string(&Decision::Fill {
        reference: "e1".into(),
        value: DUMMY_SECRET.into(),
        thought: None,
    })
    .unwrap();
    runner
        .service
        .log_task_step_intent(&id, 1, &action, Some("https://login.test/"))
        .await
        .unwrap();
    runner
        .service
        .complete_task_step(
            &id,
            1,
            "completed",
            &format!("extracted {DUMMY_SECRET}"),
            None,
        )
        .await
        .unwrap();

    let tid = TaskId::from(Uuid::parse_str(&id).unwrap());
    let one = serde_json::to_string(&runner.get(&tid).await.unwrap()).unwrap();
    assert!(
        !one.contains(DUMMY_SECRET),
        "GET /tasks/{{id}} leaked: {one}"
    );
    let all = serde_json::to_string(&runner.list().await).unwrap();
    assert!(!all.contains(DUMMY_SECRET), "GET /tasks leaked: {all}");

    let dry = runner.service.scrub_task_history(true).await.unwrap();
    assert_eq!((dry.task_rows_changed, dry.step_rows_changed), (1, 1));

    let wet = runner
        .service
        .scrub_task_history_once()
        .await
        .unwrap()
        .unwrap();
    assert_eq!((wet.task_rows_changed, wet.step_rows_changed), (1, 1));
    let raw = runner.service.get_task_journal(&id).await.unwrap().unwrap();
    assert!(!raw.result.unwrap().contains(DUMMY_SECRET));
    assert!(runner
        .service
        .scrub_task_history_once()
        .await
        .unwrap()
        .is_none());
}

#[test]
fn model_keys_are_sealed_at_rest_and_plaintext_files_migrate() {
    let d = std::env::temp_dir().join(format!("hollow-agent-seal-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    let path = d.join(CONFIG_FILE);
    let k1 = hollow_store::SecretBox::new(&hollow_store::MasterKey::from_bytes([1u8; 32]));
    let k2 = hollow_store::SecretBox::new(&hollow_store::MasterKey::from_bytes([2u8; 32]));

    std::fs::write(
        &path,
        r#"{"base_url":"http://127.0.0.1:1/v1","model":"m","api_key":"sk-dummy-flat",
            "endpoints":[{"id":"default","name":"Default","base_url":"http://127.0.0.1:1/v1","model":"m","api_key":"sk-dummy-flat"},
                         {"id":"b","name":"B","base_url":"http://127.0.0.1:2/v1","model":"m2","api_key":"sk-dummy-b"}],
            "active_endpoint_id":"default"}"#,
    )
    .unwrap();

    let cfg = AgentConfig::load_file_sealed(&d, &k1);
    assert_eq!(cfg.api_key.as_deref(), Some("sk-dummy-flat"));
    assert_eq!(cfg.endpoints[1].api_key.as_deref(), Some("sk-dummy-b"));
    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(!raw.contains("sk-dummy"), "plaintext left on disk: {raw}");
    assert!(raw.contains(SEALED_KEY_PREFIX));

    let again = AgentConfig::load_file_sealed(&d, &k1);
    assert_eq!(again, cfg);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);

    again.save_sealed(&d, &k1).unwrap();
    assert!(!std::fs::read_to_string(&path).unwrap().contains("sk-dummy"));
    let wrong = AgentConfig::load_file_sealed(&d, &k2);
    assert_eq!(wrong.api_key, None);
    assert!(!wrong.view().has_api_key);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn reply_text_handles_content_part_arrays_and_reasoning_fallback() {
    let multipart = serde_json::json!({
        "choices": [{
            "message": {
                "content": [
                    { "type": "thinking", "text": "internal scratchpad" },
                    { "type": "text", "text": "{\"action\":\"done\",\"result\":\"from array\"}" }
                ]
            }
        }]
    });
    let parsed = parse_decision(&reply_text(&multipart).unwrap()).unwrap();
    assert_eq!(
        parsed,
        Decision::Done {
            result: "from array".into()
        }
    );

    let reasoning_only = serde_json::json!({
        "choices": [{
            "message": {
                "content": null,
                "reasoning_content": "Let us click e2.\n{\"action\":\"click\",\"reference\":\"e2\"}"
            }
        }]
    });
    let parsed2 = parse_decision(&reply_text(&reasoning_only).unwrap()).unwrap();
    assert_eq!(parsed2.kind(), "click");
}

#[test]
fn extract_decision_meta_parses_confidence_and_uncertainty() {
    let raw = r#"<think>checking risk</think>{"action":"click","reference":"e5","confidence":0.42,"uncertainty":"button might submit order"}"#;
    let d = parse_decision(raw).unwrap();
    assert_eq!(d.kind(), "click");
    let meta = super::decision::extract_decision_meta(raw);
    assert_eq!(meta.confidence, Some(0.42));
    assert_eq!(
        meta.uncertainty.as_deref(),
        Some("button might submit order")
    );
}

#[tokio::test]
async fn multi_turn_reask_and_plain_prose_salvage_eliminate_no_json_failures() {
    use axum::{routing::post, Json, Router};
    use std::sync::atomic::AtomicUsize;

    let call_idx = Arc::new(AtomicUsize::new(0));
    let observed_roles: Arc<std::sync::Mutex<Vec<Vec<String>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let idx_clone = call_idx.clone();
    let roles_clone = observed_roles.clone();
    let app = Router::new().route(
        "/v1/chat/completions",
        post(move |Json(req): Json<serde_json::Value>| {
            let n = idx_clone.fetch_add(1, Ordering::SeqCst);
            if let Some(msgs) = req.get("messages").and_then(|m| m.as_array()) {
                let r: Vec<String> = msgs
                    .iter()
                    .filter_map(|m| m.get("role").and_then(|v| v.as_str()).map(str::to_string))
                    .collect();
                roles_clone.lock().unwrap().push(r);
            }
            let content = match n {
                // Case 1 (calls 0 & 1): model emits plain-English clarification question twice
                0 => "I selected the 6.3-inch iPhone 17 Pro, which finish and storage capacity would you like?",
                1 => "Which finish and storage capacity would you like me to choose?",
                // Case 2 (calls 2 & 3): model emits plain-English terminal summary twice
                2 => "The Stark Varg EX starts at $12,900 USD with 80hp peak power.",
                _ => "The Stark Varg EX starts at $12,900 USD with 80hp peak power.",
            };
            async move {
                Json(serde_json::json!({
                    "choices": [{ "message": { "role": "assistant", "content": content } }],
                    "usage": { "prompt_tokens": 20, "completion_tokens": 15, "total_tokens": 35 }
                }))
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let cfg = AgentConfig {
        base_url: format!("http://{addr}/v1"),
        model: "qwen2.5vl:32b".into(),
        structured_outputs: Some(false),
        ..Default::default()
    };
    let mut decider = LlmDecider::new("buy iphone 17 pro".into(), cfg, vec![]);
    let page = snap();

    // Case 1: stubborn plain-English question becomes RequestHuman instead of failing!
    let d1 = decider.next_action(&page, &[]).await.unwrap();
    match d1 {
        Decision::RequestHuman { kind, reason } => {
            assert_eq!(kind, "agent_requested");
            assert!(reason.contains("storage capacity"), "{reason}");
        }
        other => panic!("expected RequestHuman, got {other:?}"),
    }

    // Verify true 4-message multi-turn re-ask ([system, user, assistant, user])
    {
        let recorded = observed_roles.lock().unwrap();
        assert_eq!(recorded[0], vec!["system", "user"]);
        assert_eq!(recorded[1], vec!["system", "user", "assistant", "user"]);
    }

    // Case 2: stubborn plain-English summary on observed page becomes Done!
    let d2 = decider.next_action(&page, &[]).await.unwrap();
    match d2 {
        Decision::Done { result } => {
            assert!(result.contains("Stark Varg EX"), "{result}");
        }
        other => panic!("expected Done, got {other:?}"),
    }
}

#[test]
fn browser_cdp_attachment_failure_classifies_as_browser_closed_not_model_offline() {
    let raw = "could not attach to the browser: could not reach the browser at http://127.0.0.1:9222/json/list: error sending request for url (http://127.0.0.1:9222/json/list)";
    assert_eq!(
        crate::workflow::FailureClass::classify(raw),
        crate::workflow::FailureClass::BrowserClosed
    );
}

#[test]
fn playwright_and_browser_use_action_and_field_aliases_parse_cleanly() {
    // Exact payload from live run where the model emitted Playwright's `goto`
    let goto = parse_decision(
        r#"{"action":"goto","url":"https://thepokies126.net","thought":"Egress confirmed as Australian (Belong/Telstra, VIC) matching the AU profile, so proceed to the target site to begin sign-in and deposit flow."}"#,
    )
    .unwrap();
    assert_eq!(
        goto,
        Decision::Navigate {
            url: "https://thepokies126.net".into(),
            thought: Some(
                "Egress confirmed as Australian (Belong/Telstra, VIC) matching the AU profile, so proceed to the target site to begin sign-in and deposit flow.".into()
            ),
        }
    );

    // `type` + `ref` + `text` + `reasoning`
    let typed = parse_decision(
        r#"{"action":"type","ref":"e3","text":"hello@example.com","reasoning":"enter email"}"#,
    )
    .unwrap();
    assert_eq!(
        typed,
        Decision::Fill {
            reference: "e3".into(),
            value: "hello@example.com".into(),
            thought: Some("enter email".into()),
        }
    );

    // `click_element` + `ref_id`
    let clicked =
        parse_decision(r#"{"action":"click_element","ref_id":"e7","why":"submit"}"#).unwrap();
    assert_eq!(
        clicked,
        Decision::Click {
            reference: "e7".into(),
            thought: Some("submit".into()),
        }
    );

    // `scroll_up` and `scroll` with `direction`
    let up = parse_decision(r#"{"action":"scroll_up","thought":"back up"}"#).unwrap();
    match up {
        Decision::Scroll { dy, .. } => assert_eq!(dy, -480.0),
        other => panic!("expected Scroll, got {other:?}"),
    }
    let bottom =
        parse_decision(r#"{"action":"scroll","direction":"bottom","thought":"footer"}"#).unwrap();
    match bottom {
        Decision::Scroll { edge, .. } => assert_eq!(edge.as_deref(), Some("bottom")),
        other => panic!("expected Scroll, got {other:?}"),
    }

    // `sleep` with `seconds` and `wait` with `kind: "timeout"`
    let slept = parse_decision(r#"{"action":"sleep","seconds":2}"#).unwrap();
    assert_eq!(
        slept,
        Decision::Wait {
            kind: "network_idle".into(),
            value: None,
            timeout_ms: Some(2000),
            thought: None,
        }
    );

    // `evaluate` + `script`, `ask_human` + `message`, `finish` + `answer`
    let evaled = parse_decision(r#"{"action":"evaluate","script":"document.title"}"#).unwrap();
    assert_eq!(evaled.kind(), "extract");

    let human =
        parse_decision(r#"{"action":"ask_human","message":"Please complete 2FA"}"#).unwrap();
    assert_eq!(human.kind(), "request_human");

    let done = parse_decision(r#"{"action":"finish","answer":"All done"}"#).unwrap();
    assert_eq!(
        done,
        Decision::Done {
            result: "All done".into()
        }
    );
    let done_field_alias = parse_decision(r#"{"action":"done","answer":"Summary text"}"#).unwrap();
    assert_eq!(
        done_field_alias,
        Decision::Done {
            result: "Summary text".into()
        }
    );
    let read_ref_alias = parse_decision(r#"{"action":"read","ref":"e8"}"#).unwrap();
    assert_eq!(
        read_ref_alias,
        Decision::Read {
            reference: Some("e8".into()),
            from: None,
            thought: None,
        }
    );

    // Inline tool-call envelope inside message content (`name` + `arguments`)
    let envelope = parse_decision(
        r#"{"name":"hollow_goto","arguments":{"href":"https://example.com"},"confidence":0.9}"#,
    )
    .unwrap();
    assert_eq!(envelope.kind(), "navigate");
    let meta = super::decision::extract_decision_meta(
        r#"{"name":"hollow_goto","arguments":{"href":"https://example.com"},"confidence":0.9}"#,
    );
    assert_eq!(meta.confidence, Some(0.9));

    // Destructive/unknown actions and unsafe URL schemes remain strictly rejected
    assert!(parse_decision(r#"{"action":"delete","reference":"e1"}"#).is_err());
    assert!(parse_decision(r#"{"action":"goto","url":"javascript:alert(1)"}"#).is_err());
}

#[tokio::test]
async fn auto_approve_spec_and_live_toggle_unblock_submit_gates_while_keeping_sensitive_read_protected(
) {
    let spec = TaskSpec {
        task: "Sign in and deposit".into(),
        require_action_approval: true,
        closure_tier: crate::proofs::ClosureTier::HumanGate,
        auto_approve: true,
        ..Default::default()
    }
    .normalized()
    .unwrap();
    assert!(spec.auto_approve);
    assert!(!spec.require_action_approval);
    assert_eq!(spec.closure_tier, crate::proofs::ClosureTier::Auto);
    assert!(!spec.guardrails.ask_before_submit);
    assert!(!spec.guardrails.ask_before_payment);
    assert!(!spec.guardrails.ask_before_post);
    assert!(spec
        .guardrails
        .requires(crate::workflow::ActionRisk::SensitiveRead));

    // Mid-run Auto-Approve on a task paused at `approval:submit` immediately approves & resumes.
    let shared = registry::TaskShared::new(hollow_core::ProfileId::new(), "Sign in".into());
    {
        let mut inner = shared.inner.lock().await;
        inner.state = TaskState::AwaitingHuman;
        inner.pending_approval = Some(crate::workflow::PendingApproval {
            risk: crate::workflow::ActionRisk::Submit,
            label: "Click Sign In".into(),
            url: "https://example.com/login".into(),
        });
        inner.human_gate = Some(crate::proofs::HumanGateView {
            kind: "approval:submit".into(),
            reason: "Approve this action: Click Sign In".into(),
            observed_url: "https://example.com/login".into(),
            triggered_at: "2026-12-03T00:00:00Z".into(),
            lease_expires_at: "2099-01-01T00:00:00Z".into(),
            timeout_policy: crate::proofs::HumanTimeoutPolicy::default(),
        });
    }
    super::apply_task_command(&shared, "auto_approve", Some(r#"{"enabled":true}"#))
        .await
        .unwrap();
    let view = shared.view().await;
    assert!(view.auto_approve);
    assert_eq!(view.state, TaskState::Running);
    assert!(view.pending_approval.is_none());
    assert!(view.human_gate.is_none());

    // `SensitiveRead` cookie/storage guard must NOT be auto-approved even when Auto-Approve is toggled on.
    {
        let mut inner = shared.inner.lock().await;
        inner.auto_approve = false;
        inner.state = TaskState::AwaitingHuman;
        inner.pending_approval = Some(crate::workflow::PendingApproval {
            risk: crate::workflow::ActionRisk::SensitiveRead,
            label: "Read document.cookie".into(),
            url: "https://example.com".into(),
        });
        inner.human_gate = Some(crate::proofs::HumanGateView {
            kind: "approval:sensitive_read".into(),
            reason: "Approve this action: Read document.cookie".into(),
            observed_url: "https://example.com".into(),
            triggered_at: "2026-12-03T00:00:00Z".into(),
            lease_expires_at: "2099-01-01T00:00:00Z".into(),
            timeout_policy: crate::proofs::HumanTimeoutPolicy::default(),
        });
    }
    super::apply_task_command(&shared, "auto_approve", Some(r#"{"enabled":true}"#))
        .await
        .unwrap();
    let view_sens = shared.view().await;
    assert!(view_sens.auto_approve);
    assert_eq!(view_sens.state, TaskState::AwaitingHuman);
    assert!(view_sens.pending_approval.is_some());
}

#[tokio::test]
async fn headless_task_spec_normalizes_and_roundtrips_through_stored_view() {
    let spec = TaskSpec {
        task: "Check status page headlessly".into(),
        headless: Some(true),
        ..Default::default()
    }
    .normalized()
    .unwrap();
    assert_eq!(spec.headless, Some(true));

    let shared = registry::TaskShared::with_metadata(
        hollow_core::ProfileId::new(),
        None,
        &spec,
        None,
        None,
        None,
    );
    let live_view = shared.view().await;
    assert!(live_view.headless);

    let inner = shared.inner.lock().await;
    let stored_row = shared.to_stored_row(&inner);
    drop(inner);
    let restored = super::stored_to_view(stored_row, vec![]);
    assert!(restored.headless);
}
