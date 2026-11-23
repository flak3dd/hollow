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
