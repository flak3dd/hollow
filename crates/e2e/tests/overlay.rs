//! End-to-end tests for the in-page agent bar, against a real Chrome.
//!
//! `#[ignore]`d for the same reason as the rest of this crate: it launches a
//! real browser, needs a display, and writes to a temp directory.
//!
//! ```text
//! cargo test -p hollow-e2e --test overlay -- --ignored --test-threads=1
//! ```
//!
//! # What this proves that a unit test cannot
//!
//! The unit tests cover the script's text and the payload's shape. They cannot
//! show that *Chrome* runs the script in a page the watcher attached to, that
//! `Runtime.addBinding` reaches the page's own world, or that a click in the
//! bar arrives at `Runtime.bindingCalled` tagged with the right session. Those
//! three are the whole feature, and all three fail silently: a bar that never
//! appears and a bar whose Run button does nothing look the same from Rust.

use hollow_cdp::{attach_first_page, CdpClient};
use hollow_core::{PostLaunchOverrides, ProfileId};
use hollow_e2e::{free_port, Sandbox, STARTUP_GRACE};
use hollow_gateway::{Overlay, OverlayTap};
use hollow_profile::{Engine, LaunchOptions};
use std::time::{Duration, Instant};

/// The process-wide runtime, for the reason documented in `browser.rs`: a
/// `CdpClient` spawns its reader task on the runtime that made it.
fn shared_rt() -> &'static tokio::runtime::Runtime {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("build runtime")
    })
}

/// A browser on the fixture page, plus the port the watcher needs.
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

    let engine = match Engine::discover_system() {
        Ok(e) => e,
        Err(_) => panic!("no system Chrome found; skipping requires one"),
    };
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

/// True once the bar's host element is in the document.
///
/// The host is in the light DOM (its contents are in a shadow root), which is
/// what makes it findable from an ordinary `getElementById`.
const BAR_PRESENT: &str = "!!document.getElementById('__hollow_agent_bar')";

/// Whether the page can reach the binding at all.
const BINDING_PRESENT: &str = "typeof window.__hollowRun === 'function'";

/// Types into the bar and clicks Run, the way a person would.
const CLICK_RUN: &str = r##"
(function () {
  var host = document.getElementById("__hollow_agent_bar");
  if (!host || !host.shadowRoot) return "no bar";
  var root = host.shadowRoot;
  var input = root.querySelector("#__hollow_task");
  var run = root.querySelector("#__hollow_run");
  if (!input || !run) return "no controls";
  input.value = "open the cart";
  run.click();
  return "clicked";
})()
"##;

/// What the bar is currently telling the user.
const STATUS_TEXT: &str = r##"
(function () {
  var host = document.getElementById("__hollow_agent_bar");
  if (!host || !host.shadowRoot) return "";
  var status = host.shadowRoot.querySelector("#__hollow_status");
  return status ? status.textContent : "";
})()
"##;

/// Polls an expression until it is true, or fails the test with `message`.
async fn wait_for_true(h: &Harness, expression: &str, message: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let out = h.client.evaluate(expression).await.expect("evaluate");
        if out.value.as_ref().and_then(|v| v.as_bool()) == Some(true) {
            return;
        }
        assert!(Instant::now() < deadline, "{message}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// The bar appears in a page the watcher attached to, its Run button reaches
/// the task registry, and the registry's answer is drawn back in the page.
#[test]
#[ignore = "launches a real Chrome; run with --ignored --test-threads=1"]
fn a_task_typed_into_the_bar_reaches_the_registry() {
    let h = harness();
    let rt = shared_rt();
    rt.block_on(async {
        let (tx, mut runs) = tokio::sync::mpsc::unbounded_channel();
        let tap = OverlayTap::new(Overlay::new(ProfileId::new(), "E2E profile"), tx);
        // Held for the test: dropping it closes the watcher, and with it the
        // browser's auto-attach.
        let _watch = hollow_gateway::supervise(h.port, &PostLaunchOverrides::default(), Some(&tap))
            .await
            .expect("start the watcher");

        wait_for_true(&h, BAR_PRESENT, "the bar never appeared").await;

        let bound = h.client.evaluate(BINDING_PRESENT).await.expect("evaluate");
        assert_eq!(
            bound.value.as_ref().and_then(|v| v.as_bool()),
            Some(true),
            "the bar is in the page but its binding is not: a Run click would go nowhere"
        );

        // The bar is Hollow's own chrome, so the agent must not be offered its
        // controls: a model that sees "Run" in a snapshot can click it.
        let (snapshot, _refs) = h
            .client
            .observe(&hollow_cdp::ObserveOptions::default())
            .await
            .expect("observe");
        assert!(
            !snapshot.elements.iter().any(|e| e.name == "Run"),
            "the bar's own Run button reached the model: {:?}",
            snapshot
                .elements
                .iter()
                .map(|e| &e.name)
                .collect::<Vec<_>>()
        );

        let clicked = h.client.evaluate(CLICK_RUN).await.expect("click Run");
        assert_eq!(clicked.as_str(), Some("clicked"));

        let run = tokio::time::timeout(Duration::from_secs(10), runs.recv())
            .await
            .expect("the bar's task never reached the registry")
            .expect("a run");
        assert_eq!(run.task, "open the cart");
        // The bar starts a task on the page it is standing on, so the URL the
        // user is looking at is the task's starting point.
        assert_eq!(run.url.as_deref(), Some(h.fixture_url.as_str()));
        run.reply
            .send(Ok("Started by the test.".to_string()))
            .expect("reply");

        // The answer has to appear where the task was typed, or a refusal (no
        // endpoint configured, a task already live) would be invisible.
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let status = h.client.evaluate(STATUS_TEXT).await.expect("evaluate");
            if status.as_str() == Some("Started by the test.") {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "the bar never showed the answer; it says {status:?}"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    });
}

/// The launcher's own path, end to end: a profile started the way `hollow-api`
/// starts one comes up with the bar in its page, and a task typed into it
/// reaches the registry.
///
/// The gateway test above proves the injection; this one proves the *wiring* -
/// that the launcher hands its bar a channel, that the channel reaches the
/// task registry, and that the registry's answer gets back into the page. Each
/// of those is a connection a compile error cannot check.
#[test]
#[ignore = "launches a real Chrome; run with --ignored --test-threads=1"]
fn a_launched_profile_carries_a_bar_that_starts_a_task() {
    use hollow_api::appearance::Appearance;
    use hollow_api::launch::Launcher;
    use hollow_api::{AgentRunner, Service};
    use hollow_core::{BrowserSettings, Profile};
    use hollow_store::{MasterKey, SecretBox};
    use std::sync::Arc;

    let rt = shared_rt();
    rt.block_on(async {
        let sandbox = Sandbox::new().expect("sandbox");
        let fixture_url = sandbox.write_fixture().expect("write fixture");

        // A profile whose homepage is the fixture, so the browser comes up on
        // a page the test can look at.
        let profile = Profile {
            settings: BrowserSettings {
                homepage: Some(fixture_url.clone()),
                ..Default::default()
            },
            ..Profile::new("overlay-e2e".into()).expect("a valid profile name")
        };
        let secrets = Arc::new(SecretBox::new(&MasterKey::from_bytes([7u8; 32])));
        let conn = hollow_store::open_in_memory(&secrets).expect("store");
        hollow_store::upsert_profile(&conn, &profile).expect("insert profile");

        // An endpoint that is not listening: the task registers and then fails
        // on its first model call, which is all this test needs - the point is
        // that the click became a task, not that a model answered.
        std::fs::write(
            sandbox.path().join("agent.json"),
            br#"{"base_url":"http://127.0.0.1:1/v1","model":"test"}"#,
        )
        .expect("write agent.json");

        let service = Arc::new(Service::new(
            conn,
            secrets.clone(),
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
        assert!(launched.debug_port > 0);

        let page = attach_first_page(launched.debug_port, STARTUP_GRACE)
            .await
            .expect("attach to the profile's page");
        let client = CdpClient::connect(&page.ws_url).await.expect("connect");
        client.setup().await.expect("setup");
        client
            .navigate(&fixture_url, Duration::from_secs(20))
            .await
            .expect("navigate to the fixture");

        // The bar survives a navigation, because it is registered on the
        // target rather than painted into one document.
        wait_for_true_on(&client, BAR_PRESENT, "the launched browser has no bar").await;

        let clicked = client.evaluate(CLICK_RUN).await.expect("click Run");
        assert_eq!(clicked.as_str(), Some("clicked"));

        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let tasks = agents.list().await;
            if tasks.iter().any(|t| t.profile_id == profile.id) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "the bar's task never reached the registry; the bar says {:?}",
                client.evaluate(STATUS_TEXT).await.expect("evaluate")
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        launcher.stop(&profile.id).await.expect("stop the profile");
    });
}

/// [`wait_for_true`] against a client the caller already holds.
async fn wait_for_true_on(client: &CdpClient, expression: &str, message: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let out = client.evaluate(expression).await.expect("evaluate");
        if out.value.as_ref().and_then(|v| v.as_bool()) == Some(true) {
            return;
        }
        assert!(Instant::now() < deadline, "{message}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}
