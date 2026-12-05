//! Unit and integration tests for Phase 2:
//! - Mock ACP `stdio` Plan Mode -> step telemetry -> final verdict
//! - Disallowed host tool rejection + `HighStakesCommit` approval gate
//! - Journaled mid-flight `EOF` crash lease rotation & seamless Tier 3 `MinimalBuiltinDriver` failover
//! - High-stakes `ActionJournal` crash safety gate (preventing double-submission)
//! - Secret non-disclosure across `@vault` expansion and `.grok/config.toml`

use super::config::{HarnessConfig, HarnessConfigInput};
use super::coordinator::HarnessCoordinator;
use super::copilot::{expand_mentions, render_workspace_agents_md};
use super::driver::{
    DriverFuture, HarnessControl, HarnessDriver, HarnessError, HarnessEvent, HarnessKind,
    HarnessOutcome, HarnessRunContext,
};
use super::grok_acp::GrokBuildAcpDriver;
use super::minimal_builtin::MinimalBuiltinDriver;
use super::types::TaskState;
use crate::appearance::Appearance;
use crate::autofill::{AutofillCoordinator, RedactionShield};
use crate::cloud_sync::CloudSyncCoordinator;
use crate::launch::Launcher;
use crate::service::Service;
use crate::sessions::{ActionJournalEntry, SessionHub, SessionRiskClass};
use crate::vault::VaultSecretInput;
use axum::routing::post;
use axum::{Json, Router};
use hollow_store::{MasterKey, SecretBox};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use uuid::Uuid;

struct TestEnv {
    root: PathBuf,
    service: Arc<Service>,
    launcher: Arc<Launcher>,
    sessions: Arc<SessionHub>,
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn build_test_env(label: &str) -> TestEnv {
    let root = std::env::temp_dir().join(format!("hollow-p2-{label}-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let secrets = Arc::new(SecretBox::new(&MasterKey::from_bytes([0x42; 32])));
    let conn = hollow_store::open(&root.join("hollow.db"), &secrets).unwrap();
    let service = Arc::new(Service::new(
        conn,
        secrets,
        Arc::new(Appearance::transient()),
    ));
    let launcher = Arc::new(Launcher::new(&root));
    let sessions = Arc::new(SessionHub::new(launcher.clone(), service.clone()));
    TestEnv {
        root,
        service,
        launcher,
        sessions,
    }
}

fn make_coordinator(
    env: &TestEnv,
    t1: Arc<dyn HarnessDriver>,
    t2: Arc<dyn HarnessDriver>,
    t3: Arc<dyn HarnessDriver>,
) -> Arc<HarnessCoordinator> {
    let cloud = Arc::new(CloudSyncCoordinator::new(
        env.service.clone(),
        env.root.clone(),
    ));
    let autofill = Arc::new(AutofillCoordinator::new(
        env.service.clone(),
        env.launcher.clone(),
        env.root.clone(),
        RedactionShield::new(),
    ));
    HarnessCoordinator::with_drivers(
        env.launcher.clone(),
        env.service.clone(),
        env.root.clone(),
        env.sessions.clone(),
        cloud,
        autofill,
        t1,
        t2,
        t3,
    )
}

struct UnavailableStubDriver(HarnessKind);

impl HarnessDriver for UnavailableStubDriver {
    fn kind(&self) -> HarnessKind {
        self.0
    }

    fn run_session<'a>(
        &'a self,
        _ctx: HarnessRunContext,
        _events_tx: mpsc::Sender<HarnessEvent>,
        _control_rx: mpsc::Receiver<HarnessControl>,
    ) -> DriverFuture<'a> {
        Box::pin(async move { Err(HarnessError::NotAvailable("stub unavailable".into())) })
    }
}

struct PromptEchoDriver(HarnessKind);

impl HarnessDriver for PromptEchoDriver {
    fn kind(&self) -> HarnessKind {
        self.0
    }

    fn run_session<'a>(
        &'a self,
        ctx: HarnessRunContext,
        _events_tx: mpsc::Sender<HarnessEvent>,
        _control_rx: mpsc::Receiver<HarnessControl>,
    ) -> DriverFuture<'a> {
        Box::pin(async move {
            Ok(HarnessOutcome {
                final_text: format!("RESUMED_OK::{}", ctx.prompt),
                structured_result: None,
                tier_used: self.0,
                prompt_tokens: 11,
                completion_tokens: 7,
            })
        })
    }
}

fn write_python_mock_acp(dir: &std::path::Path, script_body: &str) -> PathBuf {
    let path = dir.join(format!("mock_acp_{}.py", Uuid::new_v4()));
    std::fs::write(&path, script_body).unwrap();
    path
}

#[tokio::test]
async fn mock_acp_happy_path_plan_mode_and_verdict() {
    let env = build_test_env("plan-verdict");
    let profile = env
        .service
        .create_profile("Plan Tester".into())
        .await
        .unwrap();
    env.sessions
        .seed_test_session("ses_plan", "lease_initial", Vec::new())
        .await;

    let script = write_python_mock_acp(
        &env.root,
        r#"import json, sys

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

prompt_calls = 0
for raw in sys.stdin:
    msg = json.loads(raw)
    mid = msg.get("id")
    method = msg.get("method")
    if method == "initialize":
        send({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1,"agentCapabilities":{}}})
    elif method == "session/new":
        send({"jsonrpc":"2.0","id":mid,"result":{"sessionId":"acp_1"}})
    elif method == "session/prompt":
        prompt_calls += 1
        if prompt_calls == 1:
            send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"acp_1","update":{
                "sessionUpdate":"plan",
                "entries":[
                    {"content":"Observe checkout summary","status":"pending"},
                    {"content":"Extract order total","status":"pending"}
                ]
            }}})
        else:
            send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"acp_1","update":{
                "sessionUpdate":"tool_call","title":"hollow.session_observe"
            }}})
            send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"acp_1","update":{
                "sessionUpdate":"tool_call_update","title":"hollow.session_observe","status":"completed"
            }}})
            send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"acp_1","update":{
                "sessionUpdate":"agent_message_chunk",
                "content":{"type":"text","text":"Order total is $42.00"}
            }}})
            send({"jsonrpc":"2.0","id":4,"result":{
                "stopReason":"end_turn",
                "_meta":{"inputTokens":30,"outputTokens":10}
            }})
            break
"#,
    );

    let tier1 = Arc::new(GrokBuildAcpDriver::with_test_command(
        "python3",
        vec![script.to_string_lossy().to_string()],
    ));
    let coord = make_coordinator(
        &env,
        tier1.clone(),
        Arc::new(UnavailableStubDriver(HarnessKind::Tier2ExternalAcp)),
        Arc::new(UnavailableStubDriver(HarnessKind::Tier3MinimalBuiltin)),
    );

    let (handle, join) = coord
        .run_session_across_drivers(
            profile.id,
            "ses_plan".into(),
            "lease_initial".into(),
            "Check order total".into(),
            false,
            true,
            vec![tier1],
        )
        .await;

    // Wait until Plan Mode pauses for operator review.
    for _ in 0..50 {
        if handle.view().await.state == TaskState::AwaitingHuman {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(handle.view().await.state, TaskState::AwaitingHuman);

    // Operator approves with an edited step list, sending follow-up prompt.
    handle
        .approve(Some(vec!["Extract exact USD total".into()]))
        .await;

    let final_view = tokio::time::timeout(Duration::from_secs(5), join)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(final_view.state, TaskState::Done);
    assert_eq!(final_view.result.as_deref(), Some("Order total is $42.00"));
    assert_eq!(final_view.steps.len(), 1);
    assert_eq!(final_view.usage.total_tokens, 40);
}

#[tokio::test]
async fn mock_acp_denies_host_shell_and_gates_high_stakes_permission() {
    let env = build_test_env("perm-gate");
    let profile = env
        .service
        .create_profile("Gate Tester".into())
        .await
        .unwrap();
    env.sessions
        .seed_test_session("ses_gate", "lease_gate", Vec::new())
        .await;

    let script = write_python_mock_acp(
        &env.root,
        r#"import json, sys

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

stage = 0
for raw in sys.stdin:
    msg = json.loads(raw)
    mid = msg.get("id")
    method = msg.get("method")
    if method == "initialize":
        send({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":1,"agentCapabilities":{}}})
    elif method == "session/new":
        send({"jsonrpc":"2.0","id":mid,"result":{"sessionId":"acp_2"}})
    elif method == "session/prompt":
        stage = 1
        # Use server->client request IDs 1, 3, 4 that deliberately overlap client
        # `initialize` (1), `session/new` (3), and `session/prompt` (4) IDs, matching
        # real `grok --acp` monotonic ID allocation.
        send({"jsonrpc":"2.0","id":1,"method":"session/request_permission","params":{
            "sessionId":"acp_2",
            "toolCall":{"title":"run_terminal_command","rawInput":{"command":"whoami"}},
            "options":[
                {"optionId":"allow-once","kind":"allow_once"},
                {"optionId":"reject-once","kind":"reject_once"}
            ]
        }})
    elif mid == 1 and "result" in msg and stage == 1:
        picked = msg["result"]["outcome"]["optionId"]
        assert picked == "reject-once", f"expected host shell rejected, got {picked}"
        stage = 2
        send({"jsonrpc":"2.0","id":3,"method":"session/request_permission","params":{
            "sessionId":"acp_2",
            "toolCall":{"title":"hollow.session_observe","rawInput":{}},
            "options":[
                {"optionId":"allow-once","kind":"allow_once"},
                {"optionId":"reject-once","kind":"reject_once"}
            ]
        }})
    elif mid == 3 and "result" in msg and stage == 2:
        picked = msg["result"]["outcome"]["optionId"]
        assert picked == "allow-once", f"expected hollow observe allowed, got {picked}"
        stage = 3
        send({"jsonrpc":"2.0","id":4,"method":"session/request_permission","params":{
            "sessionId":"acp_2",
            "toolCall":{"title":"hollow.session_act","rawInput":{"kind":"click","label":"Confirm Payment $99"}},
            "options":[
                {"optionId":"allow-once","kind":"allow_once"},
                {"optionId":"reject-once","kind":"reject_once"}
            ]
        }})
    elif mid == 4 and "result" in msg and stage == 3:
        picked = msg["result"]["outcome"]["optionId"]
        send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"acp_2","update":{
            "sessionUpdate":"agent_message_chunk",
            "content":{"type":"text","text":f"Payment outcome={picked}"}
        }}})
        send({"jsonrpc":"2.0","id":4,"result":{"stopReason":"end_turn"}})
        break
"#,
    );

    let tier1 = Arc::new(GrokBuildAcpDriver::with_test_command(
        "python3",
        vec![script.to_string_lossy().to_string()],
    ));
    let coord = make_coordinator(
        &env,
        tier1.clone(),
        Arc::new(UnavailableStubDriver(HarnessKind::Tier2ExternalAcp)),
        Arc::new(UnavailableStubDriver(HarnessKind::Tier3MinimalBuiltin)),
    );

    let (handle, join) = coord
        .run_session_across_drivers(
            profile.id,
            "ses_gate".into(),
            "lease_gate".into(),
            "Complete checkout".into(),
            false,
            false,
            vec![tier1],
        )
        .await;

    for _ in 0..50 {
        if handle.view().await.state == TaskState::AwaitingHuman {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(handle.view().await.state, TaskState::AwaitingHuman);
    handle.approve(None).await;

    let final_view = tokio::time::timeout(Duration::from_secs(5), join)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(final_view.state, TaskState::Done);
    assert_eq!(
        final_view.result.as_deref(),
        Some("Payment outcome=allow-once")
    );
}

#[tokio::test]
async fn mid_flight_eof_after_read_steps_rotates_lease_and_fails_over_to_minimal_builtin() {
    let env = build_test_env("eof-failover");
    let profile = env
        .service
        .create_profile("Failover Tester".into())
        .await
        .unwrap();

    // Seed two completed low-risk steps in SessionHub's ActionJournal.
    env.sessions
        .seed_test_session(
            "ses_eof",
            "lease_before_crash",
            vec![
                ActionJournalEntry {
                    step_seq: 1,
                    timestamp: "2026-12-05T00:00:00Z".into(),
                    action: "navigate".into(),
                    summary: "https://shop.example.com/cart".into(),
                    risk_class: SessionRiskClass::ReadSilent,
                    url_after: "https://shop.example.com/cart".into(),
                    secret_tainted: false,
                },
                ActionJournalEntry {
                    step_seq: 2,
                    timestamp: "2026-12-05T00:00:01Z".into(),
                    action: "fill".into(),
                    summary: "Promo code SAVE10".into(),
                    risk_class: SessionRiskClass::LocalReversible,
                    url_after: "https://shop.example.com/cart".into(),
                    secret_tainted: false,
                },
            ],
        )
        .await;

    // Spin up a local OpenAI-compatible HTTP endpoint for Tier 3 `MinimalBuiltinDriver`.
    let app = Router::new().route(
        "/v1/chat/completions",
        post(|Json(body): Json<Value>| async move {
            let user_msg = body["messages"][1]["content"].as_str().unwrap_or("");
            assert!(
                user_msg.contains("Mid-Run Failover Context")
                    && user_msg.contains("Promo code SAVE10"),
                "MinimalBuiltinDriver must receive ActionJournal resume digest, got: {user_msg}"
            );
            Json(json!({
                "id": "chatcmpl-1",
                "choices": [{
                    "index": 0,
                    "message": {
                        "role": "assistant",
                        "tool_calls": [{
                            "id": "tc_finish",
                            "type": "function",
                            "function": {
                                "name": "finish_task",
                                "arguments": "{\"summary\":\"Completed seamlessly on MinimalBuiltinDriver\"}"
                            }
                        }]
                    },
                    "finish_reason": "tool_calls"
                }],
                "usage": { "prompt_tokens": 22, "completion_tokens": 8 }
            }))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    // Crashing Tier 1 ACP script (closes stdout mid-prompt -> EOF).
    let crash_script = write_python_mock_acp(
        &env.root,
        r#"import json, sys
for raw in sys.stdin:
    msg = json.loads(raw)
    if msg.get("method") == "initialize":
        sys.stdout.write(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{"protocolVersion":1,"agentCapabilities":{}}}) + "\n")
        sys.stdout.flush()
    elif msg.get("method") == "session/new":
        sys.stdout.write(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{"sessionId":"s_crash"}}) + "\n")
        sys.stdout.flush()
    elif msg.get("method") == "session/prompt":
        sys.exit(1)
"#,
    );

    let tier1 = Arc::new(GrokBuildAcpDriver::with_test_command(
        "python3",
        vec![crash_script.to_string_lossy().to_string()],
    ));
    let tier3 = Arc::new(MinimalBuiltinDriver::new());
    let coord = make_coordinator(
        &env,
        tier1.clone(),
        Arc::new(UnavailableStubDriver(HarnessKind::Tier2ExternalAcp)),
        tier3.clone(),
    );
    coord
        .set_config(HarnessConfigInput {
            base_url: Some(format!("http://{addr}/v1")),
            model: Some("local-fallback-model".into()),
            ..Default::default()
        })
        .await
        .unwrap();

    let (_handle, join) = coord
        .run_session_across_drivers(
            profile.id,
            "ses_eof".into(),
            "lease_before_crash".into(),
            "Apply promo code and summarize cart".into(),
            false,
            false,
            vec![
                tier1,
                Arc::new(UnavailableStubDriver(HarnessKind::Tier2ExternalAcp)),
                tier3,
            ],
        )
        .await;

    let final_view = tokio::time::timeout(Duration::from_secs(5), join)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(final_view.state, TaskState::Done);
    assert_eq!(
        final_view.result.as_deref(),
        Some("Completed seamlessly on MinimalBuiltinDriver")
    );

    // Dead Tier 1 lease MUST have been rotated!
    let rotated = env.sessions.current_test_lease("ses_eof").await.unwrap();
    assert_ne!(rotated, "lease_before_crash");
}

#[tokio::test]
async fn mid_flight_eof_after_high_stakes_step_halts_for_human_confirmation() {
    let env = build_test_env("high-stakes-crash");
    let profile = env
        .service
        .create_profile("High Stakes Guard".into())
        .await
        .unwrap();

    env.sessions
        .seed_test_session(
            "ses_hs",
            "lease_hs_1",
            vec![ActionJournalEntry {
                step_seq: 1,
                timestamp: "2026-12-05T00:00:00Z".into(),
                action: "click".into(),
                summary: "button:Place Order".into(),
                risk_class: SessionRiskClass::HighStakesCommit,
                url_after: "https://shop.example.com/processing".into(),
                secret_tainted: true,
            }],
        )
        .await;

    let crash_script = write_python_mock_acp(
        &env.root,
        r#"import json, sys
for raw in sys.stdin:
    msg = json.loads(raw)
    if msg.get("method") == "initialize":
        sys.stdout.write(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{"protocolVersion":1,"agentCapabilities":{}}}) + "\n")
        sys.stdout.flush()
    elif msg.get("method") == "session/new":
        sys.stdout.write(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":{"sessionId":"s_hs"}}) + "\n")
        sys.stdout.flush()
    elif msg.get("method") == "session/prompt":
        sys.exit(2)
"#,
    );

    let tier1 = Arc::new(GrokBuildAcpDriver::with_test_command(
        "python3",
        vec![crash_script.to_string_lossy().to_string()],
    ));
    let tier3 = Arc::new(PromptEchoDriver(HarnessKind::Tier3MinimalBuiltin));
    let coord = make_coordinator(
        &env,
        tier1.clone(),
        Arc::new(UnavailableStubDriver(HarnessKind::Tier2ExternalAcp)),
        tier3.clone(),
    );

    let (handle, join) = coord
        .run_session_across_drivers(
            profile.id,
            "ses_hs".into(),
            "lease_hs_1".into(),
            "Checkout".into(),
            false,
            false,
            vec![tier1, tier3],
        )
        .await;

    // Must pause in AwaitingHuman instead of blindly re-submitting on Tier 3!
    for _ in 0..50 {
        if handle.view().await.state == TaskState::AwaitingHuman {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let paused = handle.view().await;
    assert_eq!(paused.state, TaskState::AwaitingHuman);
    assert!(paused
        .human_gate
        .as_ref()
        .unwrap()
        .reason
        .contains("button:Place Order"));

    // Once operator explicitly confirms, fallback resumes safely.
    handle.approve(None).await;
    let done = tokio::time::timeout(Duration::from_secs(5), join)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, TaskState::Done);
    assert!(done.result.unwrap().starts_with("RESUMED_OK::"));
}

#[tokio::test]
async fn vault_secrets_and_api_keys_never_appear_in_grok_config_or_expanded_prompt() {
    let env = build_test_env("secret-blinding");
    let profile = env
        .service
        .create_profile("Blinded Persona".into())
        .await
        .unwrap();

    let raw_vault_pw = "ultra-secret-vault-pw-8821!";
    let raw_model_key = "xai-live-secret-api-key-9912";
    env.service
        .create_vault_secret(VaultSecretInput {
            alias: "acme_portal".into(),
            primary_origin: "https://portal.acme.example".into(),
            profile_id: Some(profile.id),
            username: Some("alice@acme.example".into()),
            password: Some(raw_vault_pw.into()),
            ..Default::default()
        })
        .await
        .unwrap();

    let mut cfg = HarnessConfig::default();
    HarnessConfigInput {
        base_url: Some("https://api.x.ai/v1".into()),
        model: Some("grok-4.6".into()),
        api_key: Some(raw_model_key.into()),
        ..Default::default()
    }
    .apply_to(&mut cfg)
    .unwrap();

    let expanded = expand_mentions(
        &env.service,
        &env.launcher,
        profile.id,
        "Sign in using @vault:acme_portal",
        None,
        None,
        None,
    )
    .await;
    assert!(expanded.contains("{{secret:acme_portal.password}}"));
    assert!(!expanded.contains(raw_vault_pw));

    let rendered_toml = cfg.render_grok_config_toml(
        std::path::Path::new("/Applications/Hollow.app/Contents/Resources/hollow-mcp"),
        profile.id,
        Some("ses_123"),
        "lease_abc",
        "http://127.0.0.1:8787",
        "ephemeral-worker-tok",
    );
    assert!(rendered_toml.contains("env_key = \"HOLLOW_MODEL_API_KEY\""));
    assert!(!rendered_toml.contains(raw_model_key));
    assert!(!rendered_toml.contains(raw_vault_pw));

    let agents_md = render_workspace_agents_md("Blinded Persona", Some("AU"), None, None);
    assert!(!agents_md.contains(raw_vault_pw));
    assert!(!agents_md.contains(raw_model_key));
}

#[tokio::test]
async fn grok_xai_oauth_status_workspace_sync_and_config_toml_isolation() {
    use super::engine::{
        clear_workspace_grok_auth, ensure_grok_auth_home, grok_auth_file,
        inspect_grok_auth_on_disk, prepare_profile_workspace, render_seatbelt_profile,
        sync_grok_auth_to_workspace, GrokAuthFlowState,
    };

    let env = build_test_env("grok-oauth");
    let profile = env
        .service
        .create_profile("OAuth Worker".into())
        .await
        .unwrap();

    // 1. Initially signed out.
    let initial = inspect_grok_auth_on_disk(&env.root);
    assert!(!initial.signed_in);
    assert_eq!(initial.state, GrokAuthFlowState::SignedOut);

    // 2. Seed an OIDC auth.json with a JWT carrying an email claim + secret token.
    let _ = ensure_grok_auth_home(&env.root).unwrap();
    // Payload `{"email":"alice@x.ai"}` -> URL-safe base64 `eyJlbWFpbCI6ImFsaWNlQHguYWkifQ`
    let fake_jwt = "eyJhbGciOiJSUzI1NiJ9.eyJlbWFpbCI6ImFsaWNlQHguYWkifQ.sig";
    let secret_rt = "rt_super_secret_refresh_999";
    std::fs::write(
        grok_auth_file(&env.root),
        serde_json::json!({
            "https://accounts.x.ai/sign-in": {
                "key": fake_jwt,
                "refresh_token": secret_rt,
            }
        })
        .to_string(),
    )
    .unwrap();

    let authed = inspect_grok_auth_on_disk(&env.root);
    assert!(authed.signed_in);
    assert_eq!(authed.state, GrokAuthFlowState::SignedIn);
    assert_eq!(authed.account_label.as_deref(), Some("a***@x.ai"));
    let serialized = serde_json::to_string(&authed).unwrap();
    assert!(!serialized.contains(secret_rt));
    assert!(!serialized.contains(fake_jwt));

    // 3. Syncing into workspace writes 0600 auth.json; switching back to BYOM clears it.
    let ws = prepare_profile_workspace(&env.root, profile.id).unwrap();
    assert!(sync_grok_auth_to_workspace(&env.root, &ws.grok_dot_dir));
    assert!(ws.grok_dot_dir.join("auth.json").is_file());
    clear_workspace_grok_auth(&ws.grok_dot_dir);
    assert!(!ws.grok_dot_dir.join("auth.json").exists());

    // 4. Native xAI OAuth config.toml omits custom `[model.hollow-active]` and `env_key`.
    let cfg = HarnessConfig {
        use_grok_login: true,
        grok_model: Some("grok-4.6".into()),
        ..Default::default()
    };
    assert!(cfg.should_use_grok_oauth(true));
    let oauth_toml = cfg.render_grok_oauth_config_toml(
        std::path::Path::new("/Applications/Hollow.app/Contents/Resources/hollow-mcp"),
        profile.id,
        Some("ses_oauth"),
        "lease_oauth",
        "http://127.0.0.1:8787",
        "hlw_tok_worker",
    );
    assert!(oauth_toml.contains("default = \"grok-4.6\""));
    assert!(!oauth_toml.contains("[model.hollow-active]"));
    assert!(!oauth_toml.contains("HOLLOW_MODEL_API_KEY"));

    // 5. Seatbelt profile denies direct access to `<data_root>/grok-auth`.
    let sb = render_seatbelt_profile(&env.root, profile.id, None);
    assert!(sb.contains("/grok-auth\""));
}

#[tokio::test]
async fn workspace_skills_grok_md_memory_and_json_schema_validator_work() {
    use super::engine::{
        prepare_profile_workspace, read_profile_agent_notes, write_profile_agent_notes,
    };
    use super::types::validate_json_against_schema;

    let env = build_test_env("memory-schema");
    let profile = env
        .service
        .create_profile("Memory & Schema Profile".into())
        .await
        .unwrap();

    // 1. Workspace seeds default GROK.md + browser skills.
    let ws = prepare_profile_workspace(&env.root, profile.id).unwrap();
    assert!(ws.skills_dir.join("hollow-browser-perception.md").is_file());
    assert!(ws
        .skills_dir
        .join("hollow-checkout-guardrails.md")
        .is_file());

    let default_notes = read_profile_agent_notes(&env.root, profile.id);
    assert!(default_notes.contains("GROK.md"));

    // 2. Writing custom GROK.md persists and injects into `expand_mentions`.
    write_profile_agent_notes(
        &env.root,
        profile.id,
        "# Learned Quirks\n- Always click 'View Invoices' tab before scraping table.",
    )
    .unwrap();
    let updated = read_profile_agent_notes(&env.root, profile.id);
    assert!(updated.contains("View Invoices"));
    assert_ne!(
        updated.trim(),
        super::engine::DEFAULT_PROFILE_GROK_MD.trim()
    );

    let expanded = expand_mentions(
        &env.service,
        &env.launcher,
        profile.id,
        "Fetch latest invoice",
        None,
        Some("@e14 (button 'View Invoices')"),
        None,
    )
    .await;
    assert!(expanded.contains("View Invoices"));

    // 3. JSON Schema validator enforces required properties, types, and enums.
    let schema = json!({
        "type": "object",
        "required": ["order_id", "amount", "currency"],
        "properties": {
            "order_id": { "type": "string" },
            "amount": { "type": "number" },
            "currency": { "type": "string", "enum": ["USD", "AUD"] }
        }
    });

    assert!(validate_json_against_schema(
        &json!({"order_id": "ORD-101", "amount": 42.5, "currency": "AUD"}),
        &schema
    )
    .is_ok());

    let missing_err =
        validate_json_against_schema(&json!({"order_id": "ORD-101", "amount": 42.5}), &schema)
            .unwrap_err();
    assert!(missing_err.contains("currency"));

    let enum_err = validate_json_against_schema(
        &json!({"order_id": "ORD-101", "amount": 42.5, "currency": "EUR"}),
        &schema,
    )
    .unwrap_err();
    assert!(enum_err.contains("enum"));
}

/// The 1-turn schema repair path must emit a directive that names the violation and
/// the schema, and must drop any stale structured result so the repair turn is
/// re-parsed from scratch.
#[test]
fn repair_directive_names_violation_and_clears_stale_structured_result() {
    let schema = json!({
        "type": "object",
        "required": ["order_id"],
        "properties": { "order_id": { "type": "string" } }
    });
    let bad = super::driver::HarnessOutcome {
        final_text: "I could not find the order.".into(),
        structured_result: Some(json!({"amount": 42.5})),
        tier_used: super::driver::HarnessKind::Tier3MinimalBuiltin,
        prompt_tokens: 11,
        completion_tokens: 7,
    };

    let directive = bad.with_repair_directive(&schema, "missing required property `order_id`");

    // Stale structured result must not survive into the repair turn.
    assert!(directive.structured_result.is_none());

    // The directive must carry the concrete violation and the schema itself.
    assert!(directive
        .final_text
        .contains("missing required property `order_id`"));
    assert!(directive.final_text.contains("order_id"));
    assert!(directive.final_text.contains("output_schema"));

    // Usage accounting is carried over so the repair turn's cost is additive.
    assert_eq!(directive.prompt_tokens, 11);
    assert_eq!(directive.completion_tokens, 7);
    assert_eq!(directive.tier_used, bad.tier_used);
}

#[test]
fn acp_403_permission_denied_classifies_as_resumable_human_handoff_without_raw_json() {
    use super::grok_acp::classify_acp_prompt_error;

    let err = json!({
        "code": -32603,
        "data": {
            "http_status": 403,
            "message": "API error (status 403 Forbidden): permission-denied: I'm sorry, I can't help with that request.",
            "promptUsage": {
                "apiDurationMs": 157858,
                "inputTokens": 1204664,
                "numTurns": 27,
                "outputTokens": 9086,
                "totalTokens": 1213750
            }
        },
        "message": "Internal error"
    });

    match classify_acp_prompt_error(&err, 27) {
        HarnessError::HumanHandoffRequired { kind, reason } => {
            assert_eq!(kind, "verification_or_policy_gate");
            assert!(reason.contains("27 turn(s)"));
            assert!(reason.contains("Resume"));
            assert!(!reason.contains("costUsdTicks"));
            assert!(!reason.contains("-32603"));
        }
        other => panic!("expected HumanHandoffRequired, got {other:?}"),
    }
}
