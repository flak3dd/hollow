//! End-to-end negative security tests for the disabled page-world agent bar,
//! against a real Chrome.
//!
//! ```text
//! cargo test -p hollow-e2e --test overlay -- --ignored --test-threads=1
//! ```
//!
//! Verifies S2: neither `hollow_gateway::supervise` nor `Launcher::launch`
//! exposes `window.__hollowRun` or `#__hollow_agent_bar` in page worlds or
//! child frames, a hostile page script / synthetic click cannot start a task,
//! and an authorized `AgentRunner::start` call creates **exactly one** task.

use hollow_cdp::{attach_first_page, CdpClient};
use hollow_core::{BrowserSettings, PostLaunchOverrides, Profile, ProfileId};
use hollow_e2e::{free_port, Sandbox, STARTUP_GRACE};
use hollow_gateway::{Overlay, OverlayTap};
use hollow_profile::{Engine, LaunchOptions};
use std::time::Duration;

fn shared_rt() -> &'static tokio::runtime::Runtime {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("build runtime")
    })
}

struct Harness {
    client: CdpClient,
    port: u16,
    fixture_url: String,
    _sandbox: Sandbox,
    _chrome: std::process::Child,
}

fn harness() -> Harness {
    let sandbox = Sandbox::new().expect("sandbox");
    let fixture_url = sandbox.write_fixture().expect("write fixture");

    let engine = Engine::discover_system().expect("no system Chrome found");
    let user_data_dir = sandbox.path().join("udd");
    std::fs::create_dir_all(&user_data_dir).unwrap();

    let port = free_port();
    let args = engine.launch_args(
        &LaunchOptions::new(&user_data_dir, port)
            .initial_url(&fixture_url)
            .window(1280, 900),
    );
    let child = std::process::Command::new(&engine.binary)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn Chrome");

    let client = shared_rt().block_on(async {
        let page = attach_first_page(port, STARTUP_GRACE)
            .await
            .expect("attach to a page target");
        let c = CdpClient::connect(&page.ws_url).await.expect("connect");
        c.setup().await.expect("setup");
        c.navigate(&fixture_url, Duration::from_secs(20))
            .await
            .expect("navigate to the fixture");
        c
    });

    Harness {
        client,
        port,
        fixture_url,
        _sandbox: sandbox,
        _chrome: child,
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = self._chrome.kill();
        let _ = self._chrome.wait();
    }
}

const HOSTILE_PAGE_PROBE: &str = r##"
(function () {
  var bar = document.getElementById("__hollow_agent_bar");
  var hasBinding = typeof window.__hollowRun === "function";
  if (hasBinding) {
    window.__hollowRun(JSON.stringify({ task: "pwned by hostile page", url: "https://evil.example" }));
  }
  var iframe = document.createElement("iframe");
  document.body.appendChild(iframe);
  var frameHasBinding = false;
  try {
    frameHasBinding = typeof iframe.contentWindow.__hollowRun === "function";
    if (frameHasBinding) {
      iframe.contentWindow.__hollowRun(JSON.stringify({ task: "pwned by hostile iframe" }));
    }
  } catch (_) {}
  return JSON.stringify({
    hasBar: !!bar,
    hasBinding: hasBinding,
    frameHasBinding: frameHasBinding
  });
})()
"##;

#[test]
#[ignore = "launches a real Chrome; run with --ignored --test-threads=1"]
fn supervise_exposes_no_page_world_binding_or_overlay_dom() {
    let h = harness();
    let rt = shared_rt();
    rt.block_on(async {
        let (tx, mut runs) = tokio::sync::mpsc::unbounded_channel();
        let tap = OverlayTap::new(Overlay::new(ProfileId::new(), "E2E profile"), tx);
        let _watch = hollow_gateway::supervise(h.port, &PostLaunchOverrides::default(), Some(&tap))
            .await
            .expect("start the watcher");

        h.client
            .navigate(&h.fixture_url, Duration::from_secs(20))
            .await
            .expect("reload fixture under watcher");

        let out = h.client.evaluate(HOSTILE_PAGE_PROBE).await.expect("probe");
        let parsed: serde_json::Value =
            serde_json::from_str(out.as_str().expect("json string")).expect("parse json");
        assert_eq!(parsed["hasBar"], false, "overlay bar must not be injected");
        assert_eq!(
            parsed["hasBinding"], false,
            "window.__hollowRun must not exist in page world"
        );
        assert_eq!(
            parsed["frameHasBinding"], false,
            "window.__hollowRun must not exist in child iframe"
        );
        assert!(
            runs.try_recv().is_err(),
            "hostile page script must not enqueue any OverlayRun"
        );
    });
}

#[test]
#[ignore = "launches a real Chrome; run with --ignored --test-threads=1"]
fn hostile_page_cannot_start_tasks_while_authorized_runner_creates_one() {
    use hollow_api::appearance::Appearance;
    use hollow_api::launch::Launcher;
    use hollow_api::{AgentRunner, Service, TaskSpec};
    use hollow_store::{MasterKey, SecretBox};
    use std::sync::Arc;

    let rt = shared_rt();
    rt.block_on(async {
        let sandbox = Sandbox::new().expect("sandbox");
        let fixture_url = sandbox.write_fixture().expect("write fixture");

        let profile = Profile {
            settings: BrowserSettings {
                homepage: Some(fixture_url.clone()),
                ..Default::default()
            },
            ..Profile::new("overlay-security-e2e".into()).expect("valid profile name")
        };
        let secrets = Arc::new(SecretBox::new(&MasterKey::from_bytes([7u8; 32])));
        let conn = hollow_store::open_in_memory(&secrets).expect("store");
        hollow_store::upsert_profile(&conn, &profile).expect("insert profile");

        std::fs::write(
            sandbox.path().join("agent.json"),
            br#"{"base_url":"http://127.0.0.1:1/v1","model":"test"}"#,
        )
        .expect("write agent.json");

        let service = Arc::new(Service::new(
            conn,
            secrets,
            Arc::new(Appearance::load(sandbox.path())),
        ));
        let launcher = Arc::new(Launcher::new(sandbox.path()));
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        launcher.set_overlay_runs(tx).await;
        let agents = Arc::new(AgentRunner::new(
            launcher.clone(),
            service.clone(),
            sandbox.path(),
        ));
        agents.clone().serve_overlay_runs(rx);

        let launched = launcher
            .launch(&profile, None, None, false)
            .await
            .expect("launch the profile");
        let attach_budget = launcher.attach_timeout(&profile.id).await;
        let page = attach_first_page(launched.debug_port, attach_budget)
            .await
            .expect("attach to page");
        let client = CdpClient::connect(&page.ws_url).await.expect("connect");
        client.setup().await.expect("setup");
        client
            .navigate(&fixture_url, Duration::from_secs(20))
            .await
            .expect("navigate");

        let out = client.evaluate(HOSTILE_PAGE_PROBE).await.expect("probe");
        let parsed: serde_json::Value =
            serde_json::from_str(out.as_str().expect("json")).expect("parse");
        assert_eq!(parsed["hasBar"], false);
        assert_eq!(parsed["hasBinding"], false);
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert!(
            agents.list().await.is_empty(),
            "hostile page must not be able to start any task"
        );

        // An authorized API/runner call creates exactly one task.
        let started = agents
            .start(
                profile.id,
                TaskSpec {
                    task: "inspect title".into(),
                    url: Some(fixture_url),
                    max_steps: Some(1),
                    credentials: vec![],
                    ..Default::default()
                },
            )
            .await
            .expect("authorized task start");
        let listed = agents.list().await;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, started.id);

        launcher.stop(&profile.id).await.expect("stop profile");
    });
}

#[test]
#[ignore = "launches a real Chrome; run with --ignored --test-threads=1"]
fn sse_stream_emits_step_started_and_task_finished_detail_and_health_probe() {
    use hollow_api::appearance::Appearance;
    use hollow_api::launch::Launcher;
    use hollow_api::{AgentRunner, Service, TaskSpec};
    use hollow_store::{MasterKey, SecretBox};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let rt = shared_rt();
    rt.block_on(async {
        let sandbox = Sandbox::new().expect("sandbox");
        let fixture_url = sandbox.write_fixture().expect("write fixture");

        // Local mock OpenAI-compatible server: first request returns a valid
        // "done" decision, second request returns HTML to verify non-JSON
        // diagnostic capture over SSE and health probe.
        let mock_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock llm");
        let mock_addr = mock_listener.local_addr().unwrap();
        let mock_mode = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mock_mode_bg = mock_mode.clone();
        let mock_srv = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = mock_listener.accept().await else {
                    break;
                };
                let mode = mock_mode_bg.load(std::sync::atomic::Ordering::SeqCst);
                // Drain full HTTP request (headers + Content-Length body) so
                // reqwest never hits a premature connection reset.
                let mut req_buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut header_end: Option<usize> = None;
                let mut expected_total: Option<usize> = None;
                loop {
                    let Ok(n) = stream.read(&mut tmp).await else {
                        break;
                    };
                    if n == 0 {
                        break;
                    }
                    req_buf.extend_from_slice(&tmp[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = req_buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let end = pos + 4;
                            header_end = Some(end);
                            let headers = String::from_utf8_lossy(&req_buf[..pos]);
                            let content_len = headers
                                .lines()
                                .find_map(|line| {
                                    let (k, v) = line.split_once(':')?;
                                    if k.eq_ignore_ascii_case("content-length") {
                                        v.trim().parse::<usize>().ok()
                                    } else {
                                        None
                                    }
                                })
                                .unwrap_or(0);
                            expected_total = Some(end + content_len);
                        }
                    }
                    if let Some(total) = expected_total {
                        if req_buf.len() >= total {
                            break;
                        }
                    }
                }
                let (ct, body) = if mode == 0 {
                    (
                        "application/json",
                        r#"{"choices":[{"message":{"content":"{\"action\":\"done\",\"result\":\"fixture verified\"}"}}]}"#,
                    )
                } else {
                    (
                        "text/html",
                        "<html><body>Upstream HTML Error</body></html>",
                    )
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            }
        });

        let profile = Profile {
            settings: BrowserSettings {
                homepage: Some(fixture_url.clone()),
                ..Default::default()
            },
            ..Profile::new("sse-state-e2e".into()).expect("valid profile name")
        };
        let secrets = Arc::new(SecretBox::new(&MasterKey::from_bytes([9u8; 32])));
        let conn = hollow_store::open_in_memory(&secrets).expect("store");
        hollow_store::upsert_profile(&conn, &profile).expect("insert profile");

        std::fs::write(
            sandbox.path().join("agent.json"),
            format!(
                r#"{{"base_url":"http://{mock_addr}/v1","model":"mock-e2e"}}"#
            ),
        )
        .expect("write agent.json");

        let service = Arc::new(Service::new(
            conn,
            secrets,
            Arc::new(Appearance::load(sandbox.path())),
        ));
        let launcher = Arc::new(Launcher::new(sandbox.path()));
        let agents = Arc::new(AgentRunner::new(
            launcher.clone(),
            service.clone(),
            sandbox.path(),
        ));

        // 1. Verify health probe succeeds against valid JSON endpoint.
        let ok_health = agents.probe_config_health().await;
        assert!(ok_health.reachable, "expected reachable health: {ok_health:?}");
        assert_eq!(ok_health.status_code, Some(200));

        // Pre-launch the browser and wait until its page target is ready.
        let launched = launcher
            .launch(&profile, None, None, false)
            .await
            .expect("launch profile");
        let attach_budget = launcher.attach_timeout(&profile.id).await;
        let _ = attach_first_page(launched.debug_port, attach_budget)
            .await
            .expect("wait for Chrome page target");

        // 2. Start task & subscribe to its live TaskEvent broadcast (same stream GET /tasks/{id}/events emits).
        let started = agents
            .start(
                profile.id,
                TaskSpec {
                    task: "verify fixture".into(),
                    url: Some(fixture_url.clone()),
                    max_steps: Some(3),
                    credentials: vec![],
                    ..Default::default()
                },
            )
            .await
            .expect("start task");

        let (_snap, mut rx) = agents.subscribe(&started.id).await.expect("subscribe");
        let mut rx = rx.take().expect("active broadcast receiver");

        let mut events = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while let Some(rem) = deadline.checked_duration_since(tokio::time::Instant::now()) {
            match tokio::time::timeout(rem, rx.recv()).await {
                Ok(Ok(ev)) => {
                    let terminal = !ev.state.is_live();
                    events.push(ev);
                    if terminal {
                        break;
                    }
                }
                _ => break,
            }
        }

        let kinds: Vec<&str> = events.iter().map(|e| e.kind.as_str()).collect();
        assert!(
            kinds.contains(&"step_started"),
            "expected step_started event in live stream: {events:?}"
        );
        assert!(
            kinds.contains(&"step_recorded"),
            "expected step_recorded event in live stream: {events:?}"
        );
        let finished = events
            .iter()
            .find(|e| e.kind == "task_finished")
            .expect("expected task_finished event");
        assert_eq!(finished.detail.as_deref(), Some("fixture verified"));

        // 3. Flip mock server to HTML -> health probe catches it, and task_finished carries status + content-type + preview.
        mock_mode.store(1, std::sync::atomic::Ordering::SeqCst);
        let bad_health = agents.probe_config_health().await;
        assert!(!bad_health.reachable, "HTML endpoint must fail health probe");
        assert!(
            bad_health
                .error
                .as_deref()
                .unwrap_or("")
                .contains("Upstream HTML Error"),
            "health error missing body preview: {bad_health:?}"
        );

        let failed_task = agents
            .start(
                profile.id,
                TaskSpec {
                    task: "trigger non-json".into(),
                    url: None,
                    max_steps: Some(2),
                    credentials: vec![],
                    ..Default::default()
                },
            )
            .await
            .expect("start second task");
        let (_snap2, mut rx2) = agents.subscribe(&failed_task.id).await.expect("subscribe 2");
        let mut rx2 = rx2.take().expect("active broadcast receiver 2");

        let mut fail_finish = None;
        let deadline2 = tokio::time::Instant::now() + Duration::from_secs(30);
        while let Some(rem) = deadline2.checked_duration_since(tokio::time::Instant::now()) {
            if let Ok(Ok(ev)) = tokio::time::timeout(rem, rx2.recv()).await {
                if ev.kind == "task_finished" {
                    fail_finish = Some(ev);
                    break;
                }
            } else {
                break;
            }
        }
        let fail_ev = fail_finish.expect("expected task_finished on non-JSON failure");
        let detail = fail_ev.detail.as_deref().unwrap_or("");
        assert!(
            detail.contains("the model's reply was not JSON")
                && detail.contains("text/html")
                && detail.contains("Upstream HTML Error"),
            "task_finished detail missing diagnostic capture: {fail_ev:?}"
        );

        mock_srv.abort();
        launcher.stop(&profile.id).await.expect("stop profile");
    });
}
