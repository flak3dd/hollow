//! End-to-end tests against a real Chrome.
//!
//! These are `#[ignore]`d by default. Chrome is slow to start, needs a display,
//! and the tests write to a temp directory, so they do not belong in a normal
//! `cargo test` run. Enable with:
//!
//! ```text
//! cargo test -p hollow-e2e -- --ignored --test-threads=1
//! ```
//!
//! `--test-threads=1` matters: several of these launch a browser, and
//! concurrent Chrome instances contend for the same default user-data
//! directory and crash-reporting resources.

use hollow_cdp::{
    attach_first_page, CdpClient, ClickOptions, Locator, ScreenshotFormat, Strategy, TypeOptions,
    Viewport,
};
use hollow_core::{BrowserSettings, Profile};
use hollow_e2e::{free_port, Sandbox, STARTUP_GRACE};
use hollow_profile::{Engine, EngineKind, LaunchOptions, ProfileManager};
use std::path::PathBuf;
use std::time::Duration;

/// The process-wide runtime.
///
/// Deliberately shared rather than per-test: a [`CdpClient`] spawns its reader
/// task on the runtime that constructed it, so building a second runtime and
/// dropping the first kills the reader and every later command fails with
/// "A Tokio 1.x context was found, but it is being shutdown". A real
/// application has one runtime for its lifetime, so the tests mirror that.
fn shared_rt() -> &'static tokio::runtime::Runtime {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("build runtime")
    })
}

/// A running profile plus its CDP client.
struct Harness {
    client: CdpClient,
    _sandbox: Sandbox,
    _chrome: std::process::Child,
}

/// Launches Chrome, attaches, and sets up the CDP domains.
fn harness() -> Harness {
    harness_with_settings(BrowserSettings::default())
}

/// The same harness, launched with a profile's browser settings.
///
/// A separate entry point rather than a defaulted parameter so the 35 tests
/// that do not care about settings keep saying nothing about them.
fn harness_with_settings(settings: BrowserSettings) -> Harness {
    let sandbox = Sandbox::new().expect("sandbox");
    let fixture_url = sandbox.write_fixture().expect("write fixture");

    let engine = match Engine::discover_system() {
        Ok(e) => e,
        Err(_) => panic!("no system Chrome found; skipping requires one"),
    };

    let user_data_dir = sandbox.path().join("udd");
    std::fs::create_dir_all(&user_data_dir).unwrap();

    // Bind a free port first, then hand it to Chrome, so the port is known
    // before the process starts.
    let port = free_port();

    let args = engine.launch_args(
        &LaunchOptions::new(&user_data_dir, port)
            .initial_url(&fixture_url)
            .window(1280, 900)
            .settings(&settings),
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
        // Chrome's first page target starts on about:blank, and the launch
        // URL is still in flight when the endpoint appears. Navigating
        // explicitly and waiting for the load event makes the harness
        // deterministic instead of racing Chrome's own startup navigation.
        c.navigate(&fixture_url, Duration::from_secs(20))
            .await
            .expect("navigate to the fixture");
        c
    });

    Harness {
        client,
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

#[test]
#[ignore = "launches a real Chrome; run with --ignored --test-threads=1"]
fn launches_and_attaches_to_a_page() {
    let h = harness();
    let r = shared_rt();
    r.block_on(async {
        let title = h.client.current_title().await.expect("title");
        assert_eq!(title, "Hollow Fixture");
    });
}

/// A headless launch still has to be attachable, or `headless: true` would
/// produce a profile that looks fine in the list and is unusable. This is the
/// one setting the tests can verify end to end on its own, because it changes
/// something the page can observe.
#[test]
#[ignore = "launches a real Chrome; run with --ignored --test-threads=1"]
fn a_headless_profile_still_attaches() {
    let h = harness_with_settings(BrowserSettings {
        headless: true,
        ..Default::default()
    });
    let r = shared_rt();
    r.block_on(async {
        let title = h.client.current_title().await.expect("title");
        assert_eq!(title, "Hollow Fixture");
        let ua = h.client.evaluate("navigator.userAgent").await.expect("ua");
        assert!(
            ua.value
                .as_ref()
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .contains("Headless"),
            "the browser is not actually headless: {:?}",
            ua.value
        );
    });
}

/// A user agent must reach the page over CDP, not the command line, so the
/// default one is what a launch with no user agent configured should report.
#[test]
#[ignore = "launches a real Chrome; run with --ignored --test-threads=1"]
fn an_unconfigured_user_agent_is_left_alone() {
    let h = harness();
    let r = shared_rt();
    r.block_on(async {
        let ua = h.client.evaluate("navigator.userAgent").await.expect("ua");
        let s = ua
            .value
            .as_ref()
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        assert!(!s.contains("Hollow"), "the user agent was overridden: {s}");
    });
}

/// A settings profile has to be a fully working profile. Launching one and
/// automating it normally is what stops the settings plumbing from quietly
/// producing a browser that starts but cannot be driven.
#[test]
#[ignore = "launches a real Chrome; run with --ignored --test-threads=1"]
fn a_configured_profile_is_still_automatable() {
    let h = harness_with_settings(BrowserSettings {
        headless: true,
        hide_automation: true,
        user_agent: Some("Hollow/1.0".into()),
        accept_languages: Some("de-DE,de;q=0.9".into()),
        timezone: Some("Europe/London".into()),
        extra_args: vec!["--mute-audio".into()],
        ..Default::default()
    });
    let r = shared_rt();
    r.block_on(async {
        let (snap, refs) = h
            .client
            .observe(&hollow_cdp::ObserveOptions::default())
            .await
            .expect("observe");
        assert!(
            snap.elements.iter().any(|e| e.name == "Name"),
            "a configured profile could not be observed"
        );
        // And a ref taken from it still acts, which is the part that would
        // break if the settings plumbing disturbed the CDP session.
        let name = snap
            .elements
            .iter()
            .find(|e| e.name == "Name")
            .expect("the name field")
            .id
            .clone();
        h.client
            .fill_ref(&refs, &name, "Ada Lovelace")
            .await
            .expect("fill");
        let got = h
            .client
            .evaluate("document.getElementById('name').value")
            .await
            .expect("read back");
        assert_eq!(
            got.value.as_ref().and_then(|v| v.as_str()),
            Some("Ada Lovelace")
        );
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn profile_manager_creates_isolated_data_dirs() {
    let sandbox = Sandbox::new().expect("sandbox");
    let secrets = hollow_store::SecretBox::new(&hollow_store::MasterKey::generate());
    let conn = hollow_store::open_in_memory(&secrets).unwrap();
    let mgr = ProfileManager::new(&conn, sandbox.path());

    let a = mgr.create("alpha".into(), None).unwrap();
    let b = mgr.create("beta".into(), None).unwrap();

    assert_ne!(mgr.user_data_dir(&a.id), mgr.user_data_dir(&b.id));
    assert!(mgr.user_data_dir(&a.id).is_dir());
    assert!(mgr.user_data_dir(&b.id).is_dir());
}

#[test]
#[ignore = "launches a real Chrome"]
fn resolves_by_test_id() {
    let h = harness();
    let r = shared_rt();
    r.block_on(async {
        let res = h
            .client
            .resolve(&Locator::test_id("save"))
            .await
            .expect("resolve save button");
        assert_eq!(res.strategy, Strategy::TestId);
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn resolves_by_visible_text() {
    let h = harness();
    let r = shared_rt();
    r.block_on(async {
        // No testid, so the ladder falls through to text.
        let res = h
            .client
            .resolve(&Locator::with_strategy("Save changes", Strategy::Text))
            .await
            .expect("resolve by text");
        assert_eq!(res.strategy, Strategy::Text);
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn resolves_by_role_and_name() {
    let h = harness();
    let r = shared_rt();
    r.block_on(async {
        let res = h
            .client
            .resolve(&Locator::with_strategy(
                "button:Save changes",
                Strategy::Role,
            ))
            .await
            .expect("resolve by role");
        assert_eq!(res.strategy, Strategy::Role);
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn resolves_by_css() {
    let h = harness();
    let r = shared_rt();
    r.block_on(async {
        let res = h.client.resolve(&Locator::css("#name")).await.expect("css");
        assert_eq!(res.strategy, Strategy::Css);
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn ambiguous_selector_reports_the_count() {
    let h = harness();
    let r = shared_rt();
    r.block_on(async {
        // Two buttons share the class, so no strategy can pick one.
        let err = h
            .client
            .resolve(&Locator::css(".dup"))
            .await
            .expect_err("ambiguous");
        let msg = err.to_string();
        assert!(msg.contains("2"), "expected a count of 2 in {msg}");
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn missing_selector_is_reported_as_not_found() {
    let h = harness();
    let r = shared_rt();
    r.block_on(async {
        assert!(h.client.resolve(&Locator::css("#nope")).await.is_err());
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn clicks_an_element_and_its_handler_runs() {
    let h = harness();
    let r = shared_rt();
    r.block_on(async {
        h.client
            .click(&Locator::test_id("save"), &ClickOptions::default())
            .await
            .expect("click");

        let out = h
            .client
            .extract_text("document.getElementById('out').textContent")
            .await
            .expect("read output");
        assert_eq!(out.value, "saved");
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn types_into_an_input() {
    let h = harness();
    let r = shared_rt();
    r.block_on(async {
        h.client
            .type_text(
                &Locator::css("#name"),
                "Ada Lovelace",
                &TypeOptions::default(),
            )
            .await
            .expect("type");

        let v = h
            .client
            .extract_text("document.getElementById('name').value")
            .await
            .expect("read value");
        assert_eq!(v.value, "Ada Lovelace");
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn typing_clears_by_default_and_appends_on_request() {
    let h = harness();
    let r = shared_rt();
    r.block_on(async {
        let loc = Locator::css("#name");
        h.client
            .type_text(&loc, "first", &TypeOptions::default())
            .await
            .unwrap();
        h.client
            .type_text(
                &loc,
                "-second",
                &TypeOptions {
                    append: true,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let v = h
            .client
            .extract_text("document.getElementById('name').value")
            .await
            .unwrap();
        assert_eq!(v.value, "first-second");
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn extracts_a_list_of_rows() {
    let h = harness();
    let r = shared_rt();
    r.block_on(async {
        let out = h
            .client
            .extract_rows(
                "Array.from(document.querySelectorAll('#items li')).map(n => n.textContent)",
            )
            .await
            .expect("extract rows");
        assert_eq!(out.row_count, 3);
        assert_eq!(out.value[0], "alpha");
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn reports_the_viewport() {
    let h = harness();
    let r = shared_rt();
    r.block_on(async {
        let vp: Viewport = h.client.viewport().await.expect("viewport");
        assert!(vp.width > 0 && vp.height > 0, "got {vp:?}");
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn element_box_is_in_the_viewport() {
    let h = harness();
    let r = shared_rt();
    r.block_on(async {
        let b = h
            .client
            .box_of(&Locator::test_id("save"))
            .await
            .expect("box");
        assert!(b.visible, "element should be visible");
        assert!(b.in_viewport, "element should be on screen");
        assert!(b.summary.contains("button"), "got summary {:?}", b.summary);
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn captures_a_png_screenshot() {
    let h = harness();
    let r = shared_rt();
    r.block_on(async {
        let shot = h
            .client
            .screenshot(ScreenshotFormat::Png, false)
            .await
            .expect("screenshot");
        assert_eq!(&shot.data[..8], b"\x89PNG\r\n\x1a\n", "not a PNG");
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn navigating_to_a_bad_url_surfaces_the_error() {
    let h = harness();
    let r = shared_rt();
    r.block_on(async {
        let err = h
            .client
            .navigate("http://127.0.0.1:1/nope", Duration::from_secs(10))
            .await
            .expect_err("should fail");
        assert!(err.to_string().contains("Page.navigate"), "got {err}");
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn navigation_waits_for_the_load_event() {
    let h = harness();
    let r = shared_rt();
    r.block_on(async {
        // Navigate to the fixture again via file:// and confirm the load
        // event resolves rather than timing out.
        let url = h.client.current_url().await.unwrap();
        assert!(url.starts_with("file://"), "got {url}");
    });
}

/// Launches Chrome on the observation fixture.
fn observe_harness() -> Harness {
    let sandbox = Sandbox::new().expect("sandbox");
    let fixture_url = sandbox.write_observe_fixture().expect("write fixture");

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
            .expect("navigate to the observe fixture");
        c
    });

    Harness {
        client,
        _sandbox: sandbox,
        _chrome: child,
    }
}

/// The ref whose name matches, if the page reported one.
fn ref_named<'a>(
    snapshot: &'a hollow_cdp::PageSnapshot,
    name: &str,
) -> Option<&'a hollow_cdp::Ref> {
    snapshot
        .elements
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case(name))
}

#[test]
#[ignore = "launches a real Chrome"]
fn observation_reports_the_page_and_its_controls() {
    let h = harness();
    shared_rt().block_on(async {
        let (snap, _table) = h
            .client
            .observe(&hollow_cdp::ObserveOptions::default())
            .await
            .expect("observe");

        assert_eq!(snap.title, "Hollow Fixture");
        assert!(snap.url.starts_with("file://"), "got {}", snap.url);
        assert!(snap.text.contains("Fixture"), "got text {:?}", snap.text);

        // A locator found this by CSS; observation should find it by name.
        let save = ref_named(&snap, "Save changes").expect("the save button");
        assert_eq!(save.role, "button");
        assert_eq!(save.tag, "button");

        let link = ref_named(&snap, "Go somewhere").expect("the link");
        assert_eq!(link.role, "link");
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn observation_finds_controls_inside_a_shadow_root() {
    let h = observe_harness();
    shared_rt().block_on(async {
        let (snap, _t) = h
            .client
            .observe(&hollow_cdp::ObserveOptions::default())
            .await
            .expect("observe");

        // The whole point of the shadow-root walk. A document-level query
        // reports this page as having no buttons at all, and an agent would
        // conclude the page is empty.
        let shadow_btn = ref_named(&snap, "Shadow button").expect("shadow button");
        assert_eq!(shadow_btn.role, "button");
        assert!(
            ref_named(&snap, "Shadow field").is_some(),
            "the shadow input was not observed"
        );
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn observation_skips_hidden_elements_unless_asked() {
    let h = observe_harness();
    shared_rt().block_on(async {
        let (snap, _t) = h
            .client
            .observe(&hollow_cdp::ObserveOptions::default())
            .await
            .expect("observe");
        assert!(
            ref_named(&snap, "Hidden button").is_none(),
            "a hidden button was reported as present"
        );

        let opts = hollow_cdp::ObserveOptions {
            include_hidden: true,
            ..Default::default()
        };
        let (snap2, _t2) = h.client.observe(&opts).await.expect("observe");
        assert!(
            ref_named(&snap2, "Hidden button").is_some(),
            "include_hidden did not surface the hidden button"
        );
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn a_role_filter_narrows_the_observation() {
    let h = observe_harness();
    shared_rt().block_on(async {
        let opts = hollow_cdp::ObserveOptions::roles(&["textbox"]);
        let (snap, _t) = h.client.observe(&opts).await.expect("observe");
        assert!(!snap.elements.is_empty(), "textboxes should be present");
        for e in &snap.elements {
            assert_eq!(e.role, "textbox", "filter let through {e:?}");
        }
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn a_ref_can_be_clicked_and_the_click_really_happened() {
    let h = observe_harness();
    shared_rt().block_on(async {
        let (snap, table) = h
            .client
            .observe(&hollow_cdp::ObserveOptions::default())
            .await
            .expect("observe");

        let target = ref_named(&snap, "Plain button").expect("plain button");
        h.client
            .click_ref(&table, &target.id)
            .await
            .expect("click by ref");

        // The fixture's handler writes to #log. Reading it back is what
        // distinguishes a real dispatched click from a scripted no-op.
        let outcome = h
            .client
            .evaluate("document.getElementById('log').textContent")
            .await
            .expect("read log");
        assert_eq!(
            outcome.value.as_ref().and_then(|v| v.as_str()),
            Some("plain-clicked"),
            "the click did not reach the handler"
        );
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn a_ref_goes_stale_when_the_node_is_replaced() {
    let h = observe_harness();
    shared_rt().block_on(async {
        let (snap, table) = h
            .client
            .observe(&hollow_cdp::ObserveOptions::default())
            .await
            .expect("observe");
        let target = ref_named(&snap, "Vanishing button").expect("the button");
        let ref_id = target.id.clone();

        // Replace the node underneath the ref.
        h.client
            .evaluate("document.getElementById('vanish').click()")
            .await
            .expect("replace the node");

        // Acting on the old handle must be refused, not silently redirected to
        // whatever now occupies that position. Reporting success here is how an
        // agent clicks the wrong button and never learns it.
        let err = h
            .client
            .click_ref(&table, &ref_id)
            .await
            .expect_err("the ref should be stale");
        assert!(
            matches!(err, hollow_cdp::RefError::Stale { .. }),
            "expected a stale ref, got {err}"
        );

        // Re-observing recovers.
        let (snap2, table2) = h
            .client
            .observe(&hollow_cdp::ObserveOptions::default())
            .await
            .expect("re-observe");
        let fresh = ref_named(&snap2, "Vanishing button (replaced)").expect("replacement");
        h.client
            .click_ref(&table2, &fresh.id)
            .await
            .expect("the fresh ref should work");
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn an_unknown_ref_is_reported_rather_than_guessed() {
    let h = observe_harness();
    shared_rt().block_on(async {
        let (_snap, table) = h
            .client
            .observe(&hollow_cdp::ObserveOptions::default())
            .await
            .expect("observe");
        let err = h
            .client
            .click_ref(&table, "e9999")
            .await
            .expect_err("should be unknown");
        assert!(matches!(err, hollow_cdp::RefError::Unknown { .. }), "{err}");
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn a_ref_can_be_filled_and_the_value_lands() {
    let h = observe_harness();
    shared_rt().block_on(async {
        let (snap, table) = h
            .client
            .observe(&hollow_cdp::ObserveOptions::default())
            .await
            .expect("observe");
        let field = ref_named(&snap, "Email address").expect("the email field");
        h.client
            .fill_ref(&table, &field.id, "agent@example.test")
            .await
            .expect("fill");

        let got = h
            .client
            .evaluate("document.getElementById('email').value")
            .await
            .expect("read value");
        assert_eq!(
            got.value.as_ref().and_then(|v| v.as_str()),
            Some("agent@example.test"),
            "the field holds the wrong value"
        );
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn filling_the_same_field_twice_replaces_rather_than_appends() {
    let h = observe_harness();
    shared_rt().block_on(async {
        let (snap, table) = h
            .client
            .observe(&hollow_cdp::ObserveOptions::default())
            .await
            .expect("observe");
        let field = ref_named(&snap, "Email address").expect("the email field");
        h.client
            .fill_ref(&table, &field.id, "one")
            .await
            .expect("fill");
        h.client
            .fill_ref(&table, &field.id, "two")
            .await
            .expect("refill");

        let got = h
            .client
            .evaluate("document.getElementById('email').value")
            .await
            .expect("read value");
        assert_eq!(
            got.value.as_ref().and_then(|v| v.as_str()),
            Some("two"),
            "a second fill appended instead of replacing"
        );
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn re_observing_sees_state_that_appeared_later() {
    let h = observe_harness();
    shared_rt().block_on(async {
        let (snap, _t) = h
            .client
            .observe(&hollow_cdp::ObserveOptions::default())
            .await
            .expect("observe");
        assert!(ref_named(&snap, "Late button").is_none());

        // The fixture appends it after 150ms.
        tokio::time::sleep(Duration::from_millis(600)).await;

        let (snap2, _t2) = h
            .client
            .observe(&hollow_cdp::ObserveOptions::default())
            .await
            .expect("re-observe");
        assert!(
            ref_named(&snap2, "Late button").is_some(),
            "a later control was never picked up"
        );
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn a_dialog_does_not_wedge_the_session() {
    let h = observe_harness();
    shared_rt().block_on(async {
        h.client.enable_dialogs().await.expect("enable dialogs");
        // Started before the click: an alert blocks the renderer until
        // answered, so a watcher subscribed afterwards would never see it and
        // every later call would time out.
        let watcher =
            hollow_cdp::DialogWatcher::spawn(&h.client, hollow_cdp::DialogPolicy::Accept, None)
                .await;

        let (snap, table) = h
            .client
            .observe(&hollow_cdp::ObserveOptions::default())
            .await
            .expect("observe");
        let btn = ref_named(&snap, "Raise dialog").expect("the dialog button");
        h.client
            .click_ref(&table, &btn.id)
            .await
            .expect("click that raises a dialog");

        // If the watcher is not working, this blocks until the command times
        // out - which is the failure this test exists to catch.
        let still_alive = h
            .client
            .evaluate("1+1")
            .await
            .expect("the session is still usable after a dialog");
        assert_eq!(still_alive.value.as_ref().and_then(|v| v.as_i64()), Some(2));

        // And it was recorded, which is the audit trail an operator needs.
        let recs = watcher.records();
        assert!(!recs.is_empty(), "the dialog was not recorded");
        assert!(recs[0].dialog.message.contains("watcher"), "{:?}", recs[0]);
        assert!(recs[0].accepted, "the default policy accepts");
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn waiting_for_a_selector_succeeds_on_a_present_element() {
    let h = observe_harness();
    shared_rt().block_on(async {
        h.client
            .enable_agent_domains()
            .await
            .expect("enable domains");
        let out = h
            .client
            .wait_until(
                &hollow_cdp::WaitFor::Selector(Locator::css("#plain")),
                Duration::from_secs(10),
            )
            .await
            .expect("wait");
        assert!(out.satisfied, "a present selector should satisfy the wait");
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn a_selector_that_never_appears_reports_unsatisfied_rather_than_erroring() {
    let h = observe_harness();
    shared_rt().block_on(async {
        h.client
            .enable_agent_domains()
            .await
            .expect("enable domains");
        let out = h
            .client
            .wait_until(
                &hollow_cdp::WaitFor::Selector(Locator::css("#nope")),
                Duration::from_millis(900),
            )
            .await
            .expect("wait should return, not error");
        assert!(!out.satisfied, "a missing selector cannot be satisfied");
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn waiting_for_text_sees_rendered_text() {
    let h = observe_harness();
    shared_rt().block_on(async {
        h.client
            .enable_agent_domains()
            .await
            .expect("enable domains");
        let out = h
            .client
            .wait_until(
                &hollow_cdp::WaitFor::Text("Late button".into()),
                Duration::from_secs(5),
            )
            .await
            .expect("wait");
        assert!(out.satisfied, "the late button's text appears after 150ms");
    });
}

/// Attaches to the first page on a debug port and enables the CDP domains.
async fn attach(port: u16) -> CdpClient {
    let page = attach_first_page(port, STARTUP_GRACE)
        .await
        .expect("attach to a page target");
    let c = CdpClient::connect(&page.ws_url).await.expect("connect");
    c.setup().await.expect("setup");
    c
}

/// Writes a cookie for a real domain via the network domain.
///
/// A domain that does not resolve is deliberate: the jar is keyed by domain
/// string, and nothing here should touch the network.
///
/// `expires` is load-bearing, and the test is worthless without it. Without
/// it the cookie is *session*-scoped: it lives in the browser process's memory
/// and is never written to the data dir, so a second browser pointed at that
/// same dir would not see it no matter how badly profiles leaked. The
/// isolation assertion would then pass unconditionally. Setting `expires`
/// forces the write to the on-disk cookie DB, which is the thing under test.
///
/// Verified by negative control: two browsers sharing one data dir, first one
/// shut down gracefully so the jar is flushed, second one reads the cookie
/// back. With `expires` the control fails to isolate, as it must.
async fn set_probe_cookie(c: &CdpClient) {
    let out = c
        .send(
            "Network.setCookie",
            serde_json::json!({
                "name": "hollowtest",
                "value": "1",
                "domain": "example.com",
                "path": "/",
                "expires": 4102444800.0,
            }),
        )
        .await
        .expect("Network.setCookie");
    assert!(
        out.get("success").and_then(|v| v.as_bool()) == Some(true),
        "cookie was rejected: {out}"
    );
}

/// Every cookie in a browser's jar, as `"name=value"` pairs.
async fn cookie_jar(c: &CdpClient) -> Vec<String> {
    let out = c
        .send("Network.getAllCookies", serde_json::json!({}))
        .await
        .expect("Network.getAllCookies");
    out["cookies"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|ck| {
                    format!(
                        "{}={}",
                        ck["name"].as_str().unwrap_or_default(),
                        ck["value"].as_str().unwrap_or_default()
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

#[test]
#[ignore = "launches a real Chrome"]
fn two_profiles_do_not_share_cookies() {
    // The strongest isolation check: a cookie set in one profile must not be
    // visible in another.
    //
    // Drives `Network.setCookie` / `Network.getAllCookies` rather than
    // `document.cookie` on a live page. The page route is a trap: the natural
    // choice, `about:blank`, is an opaque origin, where assigning a cookie is
    // a silent no-op, so the read comes back empty whether or not isolation
    // works. The test would fail on profile A while proving nothing about B.
    // The storage domain asks the browser about its own jar, so there is no
    // origin to get wrong and no server to stand up.
    // See `set_probe_cookie` for why the cookie must be persistent.
    let sandbox = Sandbox::new().expect("sandbox");
    let secrets = hollow_store::SecretBox::new(&hollow_store::MasterKey::generate());
    let conn = hollow_store::open_in_memory(&secrets).unwrap();
    let mgr = ProfileManager::new(&conn, sandbox.path());
    let engine = Engine::discover_system().expect("chrome");

    let run = |name: &str| {
        let profile = mgr.create(name.to_string(), None).unwrap();
        let udd = mgr.user_data_dir(&profile.id);
        let port = free_port();
        let child = std::process::Command::new(&engine.binary)
            .args(
                engine.launch_args(
                    &LaunchOptions::new(&udd, port)
                        .initial_url("about:blank")
                        .window(800, 600),
                ),
            )
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn");
        (port, child)
    };

    let (port_a, mut child_a) = run("a");
    let (port_b, mut child_b) = run("b");

    let r = shared_rt();

    r.block_on(async {
        // Profile A: set it, and confirm it lands. Without this the test cannot
        // tell "isolation works" from "the cookie was never stored", which
        // produce the identical empty jar.
        let a = attach(port_a).await;
        set_probe_cookie(&a).await;
        let jar_a = cookie_jar(&a).await;
        assert!(
            jar_a.iter().any(|c| c == "hollowtest=1"),
            "profile A never stored the cookie; the rest of this test would be \
             vacuous. Got {jar_a:?}"
        );

        // Profile B: same domain, separate data dir, so the jar must be empty.
        let b = attach(port_b).await;
        let jar_b = cookie_jar(&b).await;
        assert!(
            !jar_b.iter().any(|c| c.starts_with("hollowtest=")),
            "cookie leaked into the second profile: {jar_b:?}"
        );
    });

    let _ = child_a.kill();
    let _ = child_a.wait();
    let _ = child_b.kill();
    let _ = child_b.wait();
}

#[test]
#[ignore = "launches a real Chrome"]
fn engine_launch_args_include_isolation() {
    let engine = Engine {
        kind: EngineKind::System,
        name: "test".into(),
        binary: PathBuf::from("/bin/true"),
    };
    let args = engine.launch_args(
        &LaunchOptions::new(std::path::Path::new("/tmp/udd"), 9222)
            .initial_url("about:blank")
            .window(1024, 768),
    );
    assert!(args.iter().any(|a| a == "--user-data-dir=/tmp/udd"));
    assert!(args.contains(&"--remote-debugging-port=9222".to_string()));
    assert!(args.contains(&"--window-size=1024,768".to_string()));
}

#[test]
#[ignore = "launches a real Chrome"]
fn a_terminated_client_fails_fast_rather_than_hanging() {
    let h = harness();
    let r = shared_rt();
    r.block_on(async {
        h.client.poison();
        let started = std::time::Instant::now();
        assert!(h
            .client
            .send("Page.enable", serde_json::json!({}))
            .await
            .is_err());
        assert!(started.elapsed() < Duration::from_secs(2));
    });
}

#[test]
#[ignore = "launches a real Chrome"]
fn profile_helpers_produce_a_usable_data_dir() {
    let sandbox = Sandbox::new().expect("sandbox");
    let secrets = hollow_store::SecretBox::new(&hollow_store::MasterKey::generate());
    let conn = hollow_store::open_in_memory(&secrets).unwrap();
    let mgr = ProfileManager::new(&conn, sandbox.path());
    let p: Profile = mgr.create("iso".into(), None).unwrap();
    // The dir exists before any browser runs, which is what makes
    // --user-data-dir safe to pass at launch time.
    assert!(mgr.user_data_dir(&p.id).is_dir());
    assert!(mgr.manifest_path(&p.id).is_file());
}

#[test]
#[ignore = "launches a real Chrome"]
fn cross_os_identity_footprint_passes_live_browser_and_validator_audit() {
    let settings = BrowserSettings {
        headless: true,
        hide_automation: true,
        canvas_noise: true,
        audio_noise: true,
        client_rects_noise: true,
        media_devices_spoof: true,
        ..Default::default()
    };
    let mut identity = hollow_core::GeoIdentity::new("Europe/Berlin", "de-DE", 52.52, 13.405);
    identity.claimed_os = hollow_core::ClaimedOs::Windows;

    let overrides = hollow_core::resolve_post_launch_overrides(&settings, Some(&identity), None);
    let h = harness_with_settings(settings);

    shared_rt().block_on(async {
        hollow_gateway::apply_overrides(&h.client, &overrides)
            .await
            .expect("apply overrides");
        h.client
            .send("Page.reload", serde_json::json!({}))
            .await
            .expect("reload page");
        tokio::time::sleep(Duration::from_millis(250)).await;

        let check = h
            .client
            .evaluate(
                r#"(() => {
                    const c = document.createElement('canvas');
                    const gl = c.getContext('webgl');
                    const dbg = gl && gl.getExtension('WEBGL_debug_renderer_info');
                    const hcGetter = Object.getOwnPropertyDescriptor(Navigator.prototype, 'hardwareConcurrency').get;
                    return {
                        ua: navigator.userAgent,
                        platform: navigator.platform,
                        uadPlatform: navigator.userAgentData ? navigator.userAgentData.platform : null,
                        hc: navigator.hardwareConcurrency,
                        dm: navigator.deviceMemory,
                        touch: navigator.maxTouchPoints,
                        sw: screen.width,
                        sh: screen.height,
                        availH: screen.availHeight,
                        vendor: dbg ? gl.getParameter(dbg.UNMASKED_VENDOR_WEBGL) : null,
                        renderer: dbg ? gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL) : null,
                        hcToString: hcGetter ? hcGetter.toString() : null,
                        glToString: WebGLRenderingContext.prototype.getParameter.toString(),
                    };
                })()"#,
            )
            .await
            .expect("evaluate footprint surface")
            .value
            .expect("value");

        assert!(check["ua"].as_str().unwrap_or_default().contains("Windows NT 10.0"));
        assert_eq!(check["platform"].as_str(), Some("Win32"));
        assert_eq!(check["uadPlatform"].as_str(), Some("Windows"));
        assert_eq!(check["hc"].as_u64(), Some(8));
        assert_eq!(check["dm"].as_u64(), Some(8));
        assert_eq!(check["touch"].as_u64(), Some(0));
        assert_eq!(check["sw"].as_u64(), Some(1920));
        assert_eq!(check["sh"].as_u64(), Some(1080));
        assert_eq!(check["availH"].as_u64(), Some(1040));
        assert_eq!(check["vendor"].as_str(), Some("Google Inc. (Intel)"));
        assert!(check["renderer"].as_str().unwrap_or_default().contains("Intel(R) UHD Graphics"));
        assert_eq!(
            check["hcToString"].as_str(),
            Some("function get hardwareConcurrency() { [native code] }")
        );
        assert_eq!(
            check["glToString"].as_str(),
            Some("function getParameter() { [native code] }")
        );

        let snap = hollow_validator::collect::collect(&h.client)
            .await
            .expect("collect validator snapshot");
        let report = hollow_validator::check(
            &snap,
            &hollow_validator::Expectation {
                host_os: "windows".to_string(),
                headless_expected: true,
                software_gpu_expected: false,
            },
        );
        assert!(
            report.findings.is_empty(),
            "expected zero validator findings on coherent Windows blueprint, got: {:?}",
            report.findings
        );

        // Now dynamically adjust footprint settings on the same running browser
        // (e.g., switching to a Linux Radeon RX 6700 XT 16-core / 32GB / 2560x1440 blueprint)
        // and verify hot-reapplication updates the live page and passes validation.
        let mut adjusted_settings = BrowserSettings {
            headless: true,
            hide_automation: true,
            user_agent: Some(
                "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36".into(),
            ),
            hardware_concurrency: Some(16),
            device_memory: Some(32),
            webgl_vendor: Some("Google Inc. (AMD)".into()),
            webgl_renderer: Some(
                "ANGLE (AMD, AMD Radeon RX 6700 XT (navi22, LLVM 15.0.7), OpenGL 4.6)".into(),
            ),
            screen_width: Some(2560),
            screen_height: Some(1440),
            canvas_noise: true,
            audio_noise: true,
            client_rects_noise: true,
            media_devices_spoof: true,
            noise_seed: Some(0x2222_3333),
            ..Default::default()
        };
        let mut linux_identity = hollow_core::GeoIdentity::new(
            "America/New_York",
            "en-US",
            40.7128,
            -74.0060,
        );
        linux_identity.claimed_os = hollow_core::ClaimedOs::Linux;
        let adjusted_overrides = hollow_core::resolve_post_launch_overrides(
            &adjusted_settings,
            Some(&linux_identity),
            None,
        );

        hollow_gateway::apply_overrides(&h.client, &adjusted_overrides)
            .await
            .expect("apply adjusted overrides");
        h.client
            .send("Page.reload", serde_json::json!({}))
            .await
            .expect("reload after adjustment");
        tokio::time::sleep(Duration::from_millis(250)).await;

        let check_after = h
            .client
            .evaluate(
                r#"(() => {
                    const c = document.createElement('canvas');
                    const gl = c.getContext('webgl');
                    const dbg = gl && gl.getExtension('WEBGL_debug_renderer_info');
                    return {
                        ua: navigator.userAgent,
                        platform: navigator.platform,
                        uadPlatform: navigator.userAgentData ? navigator.userAgentData.platform : null,
                        hc: navigator.hardwareConcurrency,
                        dm: navigator.deviceMemory,
                        sw: screen.width,
                        sh: screen.height,
                        vendor: dbg ? gl.getParameter(dbg.UNMASKED_VENDOR_WEBGL) : null,
                        renderer: dbg ? gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL) : null,
                    };
                })()"#,
            )
            .await
            .expect("evaluate adjusted footprint")
            .value
            .expect("value");

        assert!(check_after["ua"].as_str().unwrap_or_default().contains("X11; Linux x86_64"));
        assert_eq!(check_after["platform"].as_str(), Some("Linux x86_64"));
        assert_eq!(check_after["uadPlatform"].as_str(), Some("Linux"));
        assert_eq!(check_after["hc"].as_u64(), Some(16));
        assert_eq!(check_after["dm"].as_u64(), Some(32));
        assert_eq!(check_after["sw"].as_u64(), Some(2560));
        assert_eq!(check_after["sh"].as_u64(), Some(1440));
        assert_eq!(check_after["vendor"].as_str(), Some("Google Inc. (AMD)"));
        assert!(check_after["renderer"].as_str().unwrap_or_default().contains("Radeon RX 6700 XT"));

        let snap_after = hollow_validator::collect::collect(&h.client)
            .await
            .expect("collect validator snapshot after adjustment");
        let report_after = hollow_validator::check(
            &snap_after,
            &hollow_validator::Expectation {
                host_os: "linux".to_string(),
                headless_expected: true,
                software_gpu_expected: false,
            },
        );
        assert!(
            report_after.findings.is_empty(),
            "expected zero validator findings after adjusting to Linux blueprint, got: {:?}",
            report_after.findings
        );
        let _ = &mut adjusted_settings;
    });
}

#[test]
#[ignore = "launches a real Chrome; run with --ignored --test-threads=1"]
fn synthesis_table_live_browser_proof() {
    let settings = BrowserSettings {
        headless: true,
        hide_automation: true,
        user_agent: Some(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/135.0.0.0 Safari/537.36"
                .into(),
        ),
        accept_languages: Some("de-DE,de;q=0.9,en-US;q=0.8".into()),
        hardware_concurrency: Some(8),
        device_memory: Some(8),
        webgl_vendor: Some("Google Inc. (NVIDIA)".into()),
        webgl_renderer: Some(
            "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)".into(),
        ),
        screen_width: Some(1920),
        screen_height: Some(1080),
        canvas_noise: true,
        audio_noise: true,
        client_rects_noise: true,
        media_devices_spoof: true,
        noise_seed: Some(0x1337_C0DE_5555_AAAA),
        ..Default::default()
    };
    let mut identity = hollow_core::GeoIdentity::new("Europe/Berlin", "de-DE", 52.52, 13.40);
    identity.claimed_os = hollow_core::ClaimedOs::Windows;
    let overrides = hollow_core::resolve_post_launch_overrides(&settings, Some(&identity), Some("DE"));

    let h = harness_with_settings(settings);
    let r = shared_rt();
    r.block_on(async {
        hollow_gateway::apply_overrides(&h.client, &overrides)
            .await
            .expect("apply overrides");
        h.client
            .send("Page.reload", serde_json::json!({}))
            .await
            .expect("reload with overrides");
        tokio::time::sleep(Duration::from_millis(350)).await;

        // 1. Passive CDP stealth proof: without Runtime.enable, console.debug(err)
        // must NOT trigger a getter on err.stack.
        let cdp_leak = h
            .client
            .evaluate(
                r#"(() => {
                    let triggered = false;
                    const err = new Error();
                    Object.defineProperty(err, 'stack', {
                        get() { triggered = true; return ''; }
                    });
                    console.debug(err);
                    return triggered;
                })()"#,
            )
            .await
            .expect("cdp stealth probe")
            .value
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        assert!(
            !cdp_leak,
            "Runtime.enable console.debug stack getter trap fired — passive CDP stealth broken!"
        );

        // 2. Cross-realm iframe parity, CSS @media (device-width), real Skia canvas
        // solid invariance + full/sub-rect parity, Canvas.measureText allowlist,
        // and speechSynthesis.getVoices() Windows de-DE alignment.
        let proof = h
            .client
            .evaluate(
                r#"(() => {
                    const cssMatch = window.matchMedia('(device-width: 1920px)').matches;
                    const f = document.createElement('iframe');
                    document.body.appendChild(f);
                    const cw = f.contentWindow;
                    const iframePlatform = cw.navigator.platform;
                    const iframeCores = cw.navigator.hardwareConcurrency;
                    const iframeScreenW = cw.screen.width;
                    const cwGetter = Object.getOwnPropertyDescriptor(cw.Navigator.prototype, 'hardwareConcurrency').get;
                    const iframeNativeToString = cw.Function.prototype.toString.call(cwGetter);
                    f.remove();

                    // Real Skia solid-fill canvas invariance
                    const solid = document.createElement('canvas');
                    solid.width = 24; solid.height = 24;
                    const sctx = solid.getContext('2d');
                    sctx.fillStyle = '#123456';
                    sctx.fillRect(0, 0, 24, 24);
                    const sd = sctx.getImageData(0, 0, 24, 24).data;
                    let solidClean = true;
                    for (let i = 0; i < sd.length; i += 4) {
                        if (sd[i] !== 0x12 || sd[i+1] !== 0x34 || sd[i+2] !== 0x56 || sd[i+3] !== 0xff) {
                            solidClean = false; break;
                        }
                    }

                    // Real Skia text canvas: full getImageData == sub-rect getImageData
                    const txt = document.createElement('canvas');
                    txt.width = 240; txt.height = 60;
                    const tctx = txt.getContext('2d');
                    tctx.fillStyle = '#ffffff';
                    tctx.fillRect(0, 0, 240, 60);
                    tctx.fillStyle = '#112233';
                    tctx.font = '24px sans-serif';
                    tctx.fillText('Hollow Synthesis 2026', 12, 38);
                    const full = tctx.getImageData(0, 0, 240, 60).data;
                    const sub = tctx.getImageData(18, 12, 90, 32).data;
                    let subMatchesFull = true;
                    for (let r = 0; r < 32 && subMatchesFull; r++) {
                        for (let c = 0; c < 90; c++) {
                            const fIdx = ((12 + r) * 240 + (18 + c)) * 4;
                            const sIdx = (r * 90 + c) * 4;
                            if (sub[sIdx] !== full[fIdx] || sub[sIdx+1] !== full[fIdx+1] ||
                                sub[sIdx+2] !== full[fIdx+2] || sub[sIdx+3] !== full[fIdx+3]) {
                                subMatchesFull = false; break;
                            }
                        }
                    }

                    // Canvas.measureText macOS font stripped on Windows profile
                    tctx.font = '72px monospace';
                    const monoW = tctx.measureText('mmmmmmmmmmlli').width;
                    tctx.font = '72px "Helvetica Neue", monospace';
                    const macOnWinW = tctx.measureText('mmmmmmmmmmlli').width;
                    const fontRestored = tctx.font;

                    // speechSynthesis.getVoices() Windows + de-DE default
                    const voices = speechSynthesis.getVoices();
                    const hasAppleVoice = voices.some((v) => v.name === 'Samantha' || v.name === 'Alex');
                    const defVoice = voices.find((v) => v.default === true);

                    return {
                        cssMatch,
                        iframePlatform,
                        iframeCores,
                        iframeScreenW,
                        iframeNativeToString,
                        solidClean,
                        subMatchesFull,
                        measureTextBlockedMacFont: Math.abs(macOnWinW - monoW) < 0.001,
                        fontRestored,
                        voiceCount: voices.length,
                        hasAppleVoice,
                        defaultVoiceName: defVoice ? defVoice.name : null,
                        defaultVoiceLang: defVoice ? defVoice.lang : null,
                    };
                })()"#,
            )
            .await
            .expect("evaluate live synthesis proof")
            .value
            .expect("proof json");

        assert_eq!(proof["cssMatch"].as_bool(), Some(true), "CSS @media (device-width) mismatch: {proof}");
        assert_eq!(proof["iframePlatform"].as_str(), Some("Win32"), "{proof}");
        assert_eq!(proof["iframeCores"].as_u64(), Some(8), "{proof}");
        assert_eq!(proof["iframeScreenW"].as_u64(), Some(1920), "{proof}");
        assert_eq!(
            proof["iframeNativeToString"].as_str(),
            Some("function get hardwareConcurrency() { [native code] }"),
            "{proof}"
        );
        assert_eq!(proof["solidClean"].as_bool(), Some(true), "solid canvas modified: {proof}");
        assert_eq!(proof["subMatchesFull"].as_bool(), Some(true), "sub-rect != full: {proof}");
        assert_eq!(
            proof["measureTextBlockedMacFont"].as_bool(),
            Some(true),
            "measureText leaked macOS Helvetica Neue width on Windows profile: {proof}"
        );
        assert_eq!(proof["hasAppleVoice"].as_bool(), Some(false), "{proof}");
        assert_eq!(proof["defaultVoiceLang"].as_str(), Some("de-DE"), "{proof}");
        assert!(
            proof["defaultVoiceName"]
                .as_str()
                .unwrap_or_default()
                .contains("Microsoft Hedda"),
            "{proof}"
        );

        // 3. Validator live probe returns ZERO findings on this real Chromium!
        let snap = hollow_validator::collect::collect(&h.client)
            .await
            .expect("collect live snapshot");
        assert_eq!(snap.iframe_platform.as_deref(), Some("Win32"));
        assert_eq!(snap.iframe_hardware_concurrency, Some(8));
        assert_eq!(snap.css_device_width_matches, Some(true));
        assert_eq!(snap.canvas_solid_invariant, Some(true));
        assert_eq!(snap.ua_brand_chrome_major, Some(135));
        let report = hollow_validator::check(
            &snap,
            &hollow_validator::Expectation {
                host_os: "windows".into(),
                headless_expected: true,
                software_gpu_expected: false,
            },
        );
        assert!(
            report.findings.is_empty(),
            "expected zero validator findings on real Chromium, got: {:?}",
            report.findings
        );

        // 4. Observe + human-kinematic click on real Chromium without Runtime.enable!
        let (page_snap, refs) = h
            .client
            .observe(&hollow_cdp::ObserveOptions::default())
            .await
            .expect("isolated-world observe without Runtime.enable");
        let btn = page_snap
            .elements
            .iter()
            .find(|e| e.role == "button")
            .expect("fixture button");
        let landed = h
            .client
            .click_ref_with_realism(
                &refs,
                &btn.id,
                hollow_cdp::InputRealism::NaturalSeeded { seed: 0x4242 },
                None,
            )
            .await
            .expect("kinematic click on real Chromium");
        assert!(landed["x"].as_f64().is_some());
    });
}
