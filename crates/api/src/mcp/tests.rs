use super::*;

/// A launcher over a throwaway data root, for tests that never launch a
/// real browser.
pub(super) fn test_launcher() -> Arc<crate::launch::Launcher> {
    use std::sync::OnceLock;
    static ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
    let root = ROOT.get_or_init(|| {
        let d = std::env::temp_dir().join(format!("hollow-mcp-launcher-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    });
    Arc::new(crate::launch::Launcher::new(root))
}

use hollow_core::{Accent, ProxyId, ProxyKind, Theme};
use hollow_store::{MasterKey, SecretBox};

/// An agent runner over the throwaway root, never reaching a browser in
/// these tests: the tool tests that start tasks use profiles whose data
/// directory is blocked, the same trick the HTTP route tests use.
pub(super) fn test_runner(
    service: Arc<Service>,
    launcher: Arc<crate::launch::Launcher>,
) -> Arc<crate::agent::AgentRunner> {
    let dir = std::env::temp_dir().join(format!("hollow-mcp-agent-{}", uuid::Uuid::new_v4()));
    let _ = std::fs::create_dir_all(&dir);
    Arc::new(crate::agent::AgentRunner::new(launcher, service, dir))
}

pub(super) fn service() -> Arc<Service> {
    // In-memory, so these tests touch no files. The on-disk paths are
    // covered by the store's own tests and the HTTP suite.
    let secrets = Arc::new(SecretBox::new(&MasterKey::from_bytes([5u8; 32])));
    let conn = hollow_store::open_in_memory(&secrets).unwrap();
    Arc::new(Service::new(
        conn,
        secrets,
        Arc::new(crate::appearance::Appearance::transient()),
    ))
}

fn input() -> ProxyInput {
    ProxyInput {
        name: "residential".into(),
        kind: ProxyKind::Socks5,
        host: "proxy.example".into(),
        port: 1080,
        username: Some("alice".into()),
        password: Some("hunter2".into()),
        socks_remote_dns: Some(true),
        expected_country: Some("PT".into()),
        expected_ip: None,
        preserve_credentials: false,
    }
}

/// A proxy with credentials, created through the tool.
async fn with_proxy(t: &Toolset) -> String {
    let out = t.create_proxy(Parameters(input())).await.unwrap();
    out.structured_content.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

pub(super) fn text(r: &CallToolResult) -> String {
    r.content[0].as_text().unwrap().text.clone()
}

/// The redaction guarantee, from the tool side. Nothing this crate returns
/// has a field a password could go in, and this is the test that would fail
/// first if someone started returning a stored config directly.
#[tokio::test]
async fn no_tool_returns_a_credential() {
    let t = Toolset::new(
        service(),
        test_launcher(),
        test_runner(service(), test_launcher()),
    );
    let created = with_proxy(&t).await;

    let results = [
        text(&t.list_proxies().await.unwrap()),
        text(
            &t.get_proxy(Parameters(ByProxyId { id: created }))
                .await
                .unwrap(),
        ),
    ];
    for body in &results {
        assert!(!body.contains("hunter2"), "leaked: {body}");
        assert!(!body.contains("alice"), "leaked: {body}");
        assert!(body.contains("has_credentials"), "not flagged: {body}");
    }
}

/// The credentials must actually have been stored, or the tests above would
/// pass on an API that quietly threw the secrets away.
#[tokio::test]
async fn credentials_really_are_stored() {
    let svc = service();
    let t = Toolset::new(
        svc.clone(),
        test_launcher(),
        test_runner(svc.clone(), test_launcher()),
    );
    let id = with_proxy(&t).await;

    let opened = svc.get_proxy(&proxy_id(&id).unwrap()).await.unwrap();
    assert!(opened.has_credentials);
}

/// The tool list is the model's first impression of the API.
#[tokio::test]
async fn the_tool_list_is_complete_and_advertises_no_output_secret() {
    let t = Toolset::new(
        service(),
        test_launcher(),
        test_runner(service(), test_launcher()),
    );
    let tools = t.tool_router.list_all();

    let names: Vec<_> = tools.iter().map(|t| t.name.as_ref()).collect();
    for expected in [
        "list_proxies",
        "get_proxy",
        "create_proxy",
        "update_proxy",
        "delete_proxy",
        "list_identities",
        "get_identity",
        "create_identity",
        "update_identity",
        "delete_identity",
        "list_profiles",
        "get_profile",
        "create_profile",
        "update_profile",
        "delete_profile",
        "get_appearance",
        "set_appearance",
        "launch_profile",
        "stop_profile",
        "list_running",
        "fingerprint_profile",
        "list_cookies",
        "import_cookies",
        "delete_cookie",
        "clear_cookies",
        "export_cookies",
        "export_profile",
        "inspect_archive",
        "import_archive",
        "run_task",
        "list_tasks",
        "get_task",
        "cancel_task",
        "get_agent_config",
        "set_agent_config",
        "test_proxy",
        "profile_coherence_audit",
        "profile_coherence_fix",
        "profile_coherence_history",
        "profile_purge_waf_cookies",
        "inspect_cookies",
        "set_profile_lifecycle",
    ] {
        assert!(
            names.contains(&expected),
            "{expected} is missing from {names:?}"
        );
    }

    let create = tools.iter().find(|t| t.name == "create_proxy").unwrap();
    let schema = serde_json::to_value(&create.input_schema).unwrap();
    assert!(
        schema["properties"]["password"].is_object(),
        "create_proxy does not accept a password: {schema}"
    );

    // `password` is an input only. An output schema that mentioned it would
    // be a promise the code does not keep, and a model would act on it.
    for tool in &tools {
        let Some(out) = &tool.output_schema else {
            continue;
        };
        let rendered = serde_json::to_string(out).unwrap();
        assert!(
            !rendered.contains("password"),
            "{} advertises a password in its output schema",
            tool.name
        );
    }
}

/// A bad id is the caller's mistake, not a store failure.
#[tokio::test]
async fn a_malformed_id_is_invalid_params() {
    let t = Toolset::new(
        service(),
        test_launcher(),
        test_runner(service(), test_launcher()),
    );
    let err = t
        .get_proxy(Parameters(ByProxyId { id: "nope".into() }))
        .await
        .unwrap_err();
    assert_eq!(err.code.0, -32602, "got {err}");
}

/// ...and a well-formed id that does not exist is also the caller's
/// mistake, rather than an internal error.
#[tokio::test]
async fn a_missing_id_is_not_an_internal_error() {
    let t = Toolset::new(
        service(),
        test_launcher(),
        test_runner(service(), test_launcher()),
    );
    let missing = "00000000-0000-4000-8000-000000000000".to_string();
    let err = t
        .get_proxy(Parameters(ByProxyId { id: missing }))
        .await
        .unwrap_err();
    assert_eq!(err.code.0, -32602, "got {err}");
    assert!(err.message.contains("not found"), "got {}", err.message);
}

#[tokio::test]
async fn proxies_round_trip() {
    let t = Toolset::new(
        service(),
        test_launcher(),
        test_runner(service(), test_launcher()),
    );
    let id = with_proxy(&t).await;

    let updated = t
        .update_proxy(Parameters(ReplaceProxy {
            id: id.clone(),
            proxy: ProxyInput {
                name: "renamed".into(),
                kind: ProxyKind::Http,
                host: "h2".into(),
                port: 8081,
                // Carried over from the socks5 original; a plain HTTP proxy
                // has no remote-DNS option, and the store says so.
                socks_remote_dns: Some(false),
                ..input()
            },
        }))
        .await
        .unwrap();
    let v = updated.structured_content.unwrap();
    assert_eq!(v["name"], "renamed");
    assert_eq!(v["kind"], "http");
    assert_eq!(v["port"], 8081);
    // These credentials were restated, so a replacement keeps them.
    assert_eq!(v["has_credentials"], true);

    // A replacement that *omits* the credentials drops them. This is the
    // half that is easy to get wrong: a patch-style update would silently
    // keep them, and the proxy would then fail to authenticate.
    let stripped = t
        .update_proxy(Parameters(ReplaceProxy {
            id: id.clone(),
            proxy: ProxyInput {
                username: None,
                password: None,
                ..input()
            },
        }))
        .await
        .unwrap();
    assert_eq!(
        stripped.structured_content.unwrap()["has_credentials"],
        false,
        "credentials survived an update that omitted them"
    );

    t.delete_proxy(Parameters(ByProxyId { id: id.clone() }))
        .await
        .unwrap();

    // A second delete is a miss, not a crash.
    let err = t
        .delete_proxy(Parameters(ByProxyId { id }))
        .await
        .unwrap_err();
    assert_eq!(err.code.0, -32602);
}

/// Invalid input is rejected before it reaches the store.
#[tokio::test]
async fn an_invalid_proxy_is_rejected() {
    let t = Toolset::new(
        service(),
        test_launcher(),
        test_runner(service(), test_launcher()),
    );
    let err = t
        .create_proxy(Parameters(ProxyInput {
            name: "bad".into(),
            kind: ProxyKind::Http,
            host: "   ".into(),
            ..input()
        }))
        .await
        .unwrap_err();
    assert_eq!(err.code.0, -32602, "got {err}");
}

/// A username without a password is the sort of thing a model produces when
/// it is guessing, and silently storing a half-configured proxy just moves
/// the failure to the first request through it.
#[tokio::test]
async fn a_username_without_a_password_is_rejected() {
    let t = Toolset::new(
        service(),
        test_launcher(),
        test_runner(service(), test_launcher()),
    );
    let err = t
        .create_proxy(Parameters(ProxyInput {
            name: "half".into(),
            password: None,
            ..input()
        }))
        .await
        .unwrap_err();
    assert_eq!(err.code.0, -32602, "got {err}");
}

#[tokio::test]
async fn profiles_round_trip() {
    let t = Toolset::new(
        service(),
        test_launcher(),
        test_runner(service(), test_launcher()),
    );
    let p = t
        .create_profile(Parameters(ProfileSpec {
            name: "alpha".into(),
            ..Default::default()
        }))
        .await
        .unwrap();
    let id = p.structured_content.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let got = t
        .get_profile(Parameters(ByProfileId { id: id.clone() }))
        .await
        .unwrap();
    assert_eq!(got.structured_content.unwrap()["name"], "alpha");

    let listed = t.list_profiles().await.unwrap();
    assert!(text(&listed).contains("alpha"));

    t.delete_profile(Parameters(ByProfileId { id }))
        .await
        .unwrap();
    let listed = t.list_profiles().await.unwrap();
    assert!(!text(&listed).contains("alpha"));
}

/// An agent has to be able to configure a profile, not just create one.
/// Without this the settings work would be reachable only from the panel.
#[tokio::test]
async fn settings_can_be_set_and_changed_through_mcp() {
    let t = Toolset::new(
        service(),
        test_launcher(),
        test_runner(service(), test_launcher()),
    );
    let created = t
        .create_profile(Parameters(ProfileSpec {
            name: "configurable".into(),
            settings: Some(hollow_core::BrowserSettings {
                headless: true,
                user_agent: Some("Hollow/1.0".into()),
                ..Default::default()
            }),
            ..Default::default()
        }))
        .await
        .unwrap();
    let content = created.structured_content.unwrap();
    assert_eq!(content["settings"]["headless"], true);
    let id = content["id"].as_str().unwrap().to_string();

    let updated = t
        .update_profile(Parameters(UpdateProfile {
            id: id.clone(),
            spec: ProfileSpec {
                name: "renamed".into(),
                settings: Some(hollow_core::BrowserSettings {
                    hide_automation: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
        }))
        .await
        .unwrap();
    let after = updated.structured_content.unwrap();
    assert_eq!(after["name"], "renamed");
    // `settings` is atomic, so headless went back to its default. Asserted
    // so the rule is visible to whoever changes it later.
    assert_eq!(after["settings"]["headless"], false);
    assert_eq!(after["settings"]["hide_automation"], true);
    assert_eq!(after["id"], id.as_str());
}

/// A reserved flag has to be refused here too. If the MCP path skipped
/// validation, an agent could configure a profile that later launches with
/// a shared data directory.
#[tokio::test]
async fn a_reserved_argument_is_refused_through_mcp() {
    let t = Toolset::new(
        service(),
        test_launcher(),
        test_runner(service(), test_launcher()),
    );
    let err = t
        .create_profile(Parameters(ProfileSpec {
            name: "escapee".into(),
            settings: Some(hollow_core::BrowserSettings {
                extra_args: vec!["--remote-debugging-port=1".into()],
                ..Default::default()
            }),
            ..Default::default()
        }))
        .await
        .unwrap_err();
    assert_eq!(err.code.0, -32602, "got {err}");
}

#[tokio::test]
async fn updating_a_profile_that_does_not_exist_reports_not_found() {
    let t = Toolset::new(
        service(),
        test_launcher(),
        test_runner(service(), test_launcher()),
    );
    let err = t
        .update_profile(Parameters(UpdateProfile {
            id: uuid::Uuid::new_v4().to_string(),
            spec: ProfileSpec {
                name: "ghost".into(),
                ..Default::default()
            },
        }))
        .await
        .unwrap_err();
    assert_eq!(err.code.0, -32602, "got {err}");
}

/// The two front ends must not drift: this runs the same operation the
/// HTTP handler runs, through the shared service.
#[tokio::test]
async fn the_shared_service_is_the_one_underneath() {
    let svc = service();
    let t = Toolset::new(
        svc.clone(),
        test_launcher(),
        test_runner(svc.clone(), test_launcher()),
    );
    let id = with_proxy(&t).await;

    // Read it back through the service the HTTP handlers use.
    let view = svc.get_proxy(&proxy_id(&id).unwrap()).await.unwrap();
    assert_eq!(view.name, "residential");
    assert!(view.has_credentials);
    assert!(!format!("{view:?}").contains("hunter2"));
}

/// A skin set over MCP is the skin the HTTP panel renders. Two front ends
/// holding their own copy is how a preference set one way silently does
/// nothing in the other.
#[tokio::test]
async fn a_skin_set_over_mcp_is_the_one_the_http_side_serves() {
    let svc = service();
    let t = Toolset::new(
        svc.clone(),
        test_launcher(),
        test_runner(svc.clone(), test_launcher()),
    );

    let set = t
        .set_appearance(Parameters(Skin {
            accent: Accent::Moss,
            theme: Theme::Dark,
            ..Default::default()
        }))
        .await
        .unwrap();

    let out = text(&set);
    // Field order is serde's, not the declaration order, so this also
    // pins the wire shape a model will read.
    assert_eq!(
        out,
        r#"{"accent":"moss","density":"comfortable","radius":"rounded","theme":"dark"}"#
    );

    // The same value, read back through the service the HTTP handlers use.
    assert_eq!(svc.get_skin().await.accent, Accent::Moss);
    assert!(text(&t.get_appearance().await.unwrap()).contains("moss"));
}

/// An id that parses but belongs to no row, and an id of the wrong type
/// entirely, both have to fail cleanly.
#[tokio::test]
async fn ids_do_not_cross_over() {
    let svc = service();
    let t = Toolset::new(
        svc.clone(),
        test_launcher(),
        test_runner(svc.clone(), test_launcher()),
    );
    let proxy = with_proxy(&t).await;

    let profile = t
        .create_profile(Parameters(ProfileSpec {
            name: "p".into(),
            ..Default::default()
        }))
        .await
        .unwrap();
    let prof = profile.structured_content.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // A profile id is a valid UUID, so it parses; it just is not a proxy.
    let err = t
        .get_proxy(Parameters(ByProxyId { id: prof.clone() }))
        .await
        .unwrap_err();
    assert_eq!(err.code.0, -32602, "got {err}");
    assert!(svc.get_proxy(&proxy_id(&proxy).unwrap()).await.is_ok());
    assert!(ProxyId::new() != proxy_id(&proxy).unwrap());
    // ...and the same value is a perfectly good profile id, so crossing the
    // types is a miss rather than a type error.
    assert!(svc
        .delete_profile(&profile_id(&prof).unwrap())
        .await
        .is_ok());
}

#[test]
fn tool_failures_become_is_error_results_and_protocol_errors_stay() {
    let failed =
        tool_failure_as_result(Err(ErrorData::invalid_params("no such profile 1234", None)))
            .unwrap();
    let failed_json = serde_json::to_string(&rmcp::model::ServerResult::from(failed)).unwrap();
    assert!(failed_json.contains("\"isError\":true"), "{failed_json}");
    assert!(
        failed_json.contains("no such profile 1234"),
        "{failed_json}"
    );

    let internal_res = tool_failure_as_result(Err(internal("disk full"))).unwrap();
    let internal_json =
        serde_json::to_string(&rmcp::model::ServerResult::from(internal_res)).unwrap();
    assert!(
        internal_json.contains("\"isError\":true"),
        "{internal_json}"
    );

    for protocol in [
        ErrorData::invalid_params("tool not found", None),
        ErrorData::invalid_params("failed to deserialize parameters: missing field `id`", None),
        ErrorData::method_not_found::<rmcp::model::CallToolRequestMethod>(),
    ] {
        assert!(tool_failure_as_result(Err(protocol)).is_err());
    }
}

#[test]
fn tool_catalog_is_sorted_and_non_empty() {
    let cat = Toolset::tool_catalog();
    assert_eq!(cat.len(), 70, "got {} tools", cat.len());
    let mut sorted = cat.clone();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(cat, sorted);
    assert!(cat.iter().any(|(n, _)| n == "list_profiles"));
    assert!(
        cat.iter().all(|(_n, d)| !d.is_empty()),
        "empty description in {cat:?}"
    );
}

#[tokio::test]
async fn a_connecting_client_is_recorded_and_ended_on_disconnect() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let root = std::env::temp_dir().join(format!(
        "hollow-mcp-seen-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let launcher = Arc::new(crate::launch::Launcher::new(&root));
    let svc = service();
    let agents = Arc::new(crate::agent::AgentRunner::new(
        launcher.clone(),
        svc.clone(),
        &root,
    ));

    let (client_io, server_io) = tokio::io::duplex(64 * 1024);
    let (server_r, server_w) = tokio::io::split(server_io);
    let server = tokio::spawn(serve_on(svc, launcher, agents, (server_r, server_w)));

    let (client_r, mut client_w) = tokio::io::split(client_io);
    let init = serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": { "name": "claude-ai", "version": "0.14.0" }
        }
    });
    client_w
        .write_all(format!("{init}\n").as_bytes())
        .await
        .unwrap();
    let mut lines = BufReader::new(client_r).lines();
    let _reply = lines.next_line().await.unwrap().unwrap();
    let initialized = serde_json::json!({
        "jsonrpc": "2.0", "method": "notifications/initialized"
    });
    client_w
        .write_all(format!("{initialized}\n").as_bytes())
        .await
        .unwrap();

    let mut seen_connected = false;
    for _ in 0..40 {
        let list = crate::mcp_clients::list(&root, crate::mcp_clients::now_secs());
        if list
            .iter()
            .any(|c| c.name == "claude-ai" && c.connected && c.version.as_deref() == Some("0.14.0"))
        {
            seen_connected = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(seen_connected, "client was not recorded as connected");

    drop(client_w);
    drop(lines);
    let _ = server.await;
    let after = crate::mcp_clients::list(&root, crate::mcp_clients::now_secs());
    assert!(after.iter().any(|c| c.name == "claude-ai" && !c.connected));
    let _ = std::fs::remove_dir_all(&root);
}
