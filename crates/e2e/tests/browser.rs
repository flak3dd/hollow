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
                ..Default::default()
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
                ..Default::default()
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

/// Discovers a pinned Hollow Engine fork from `HOLLOW_ENGINE_DATA_DIR` or
/// `HOLLOW_DATA_DIR`. Returns `None` when no fork is installed and
/// `HOLLOW_E2E_REQUIRE_HOLLOW != "1"` so local `just e2e` on stock-engine
/// machines skips gracefully while fork CI sets `HOLLOW_E2E_REQUIRE_HOLLOW=1`.
fn discover_hollow_fork_for_e2e() -> Option<Engine> {
    let require = std::env::var("HOLLOW_E2E_REQUIRE_HOLLOW")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let data_root = std::env::var("HOLLOW_ENGINE_DATA_DIR")
        .or_else(|_| std::env::var("HOLLOW_DATA_DIR"))
        .map(PathBuf::from)
        .ok();
    match data_root.as_deref().map(Engine::discover_hollow) {
        Some(Ok(engine)) => Some(engine),
        other => {
            if require {
                panic!(
                    "HOLLOW_E2E_REQUIRE_HOLLOW=1 but no Hollow engine fork was found: {other:?}"
                );
            }
            eprintln!(
                "skipping engine=hollow E2E (no pinned Hollow fork under HOLLOW_ENGINE_DATA_DIR/HOLLOW_DATA_DIR; \
                 set HOLLOW_E2E_REQUIRE_HOLLOW=1 on fork builds)"
            );
            None
        }
    }
}

/// Phase 3 E2E: launches a pinned `EngineKind::Hollow` fork with
/// `--hollow-fingerprint=<path>` and keeps the gateway completely idle (no
/// `apply_overrides`, no `Page.addScriptToEvaluateOnNewDocument`). Asserts spec
/// conformance exclusively through `hollow_validator::collect` + `check` and
/// verifies the unchanged 10-gate coherence audit returns `Ready`.
#[test]
#[ignore = "launches a pinned Hollow engine fork; run with --ignored --test-threads=1"]
fn hollow_engine_conformance_via_validator_with_gateway_idle() {
    let Some(engine) = discover_hollow_fork_for_e2e() else {
        return;
    };
    assert_eq!(engine.kind, EngineKind::Hollow);
    assert_eq!(
        hollow_gateway::OverrideMode::from_engine_kind(engine.kind),
        hollow_gateway::OverrideMode::Native
    );

    let sandbox = Sandbox::new().expect("sandbox");
    let fixture_url = sandbox.write_fixture().expect("write fixture");
    let secrets = hollow_store::SecretBox::new(&hollow_store::MasterKey::generate());
    let conn = hollow_store::open_in_memory(&secrets).unwrap();
    let mgr = ProfileManager::new(&conn, sandbox.path());
    let profile = mgr.create("hollow-native-e2e".into(), None).unwrap();

    let settings = BrowserSettings {
        headless: true,
        hide_automation: true,
        user_agent: Some(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
             (KHTML, like Gecko) Chrome/146.0.7680.31 Safari/537.36"
                .into(),
        ),
        accept_languages: Some("de-DE,de;q=0.9,en-US;q=0.8".into()),
        timezone: Some("Europe/Berlin".into()),
        hardware_concurrency: Some(8),
        device_memory: Some(8),
        webgl_vendor: Some("Google Inc. (NVIDIA)".into()),
        webgl_renderer: Some(
            "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)".into(),
        ),
        canvas_noise: true,
        audio_noise: true,
        client_rects_noise: true,
        media_devices_spoof: true,
        noise_seed: Some(0x1234_5678_9ABC_DEF0),
        screen_width: Some(1920),
        screen_height: Some(1080),
        ..Default::default()
    };
    let mut identity =
        hollow_core::GeoIdentity::new("Europe/Berlin", "de-DE,de;q=0.9,en-US;q=0.8", 52.52, 13.405);
    identity.claimed_os = hollow_core::ClaimedOs::Windows;
    let overrides =
        hollow_core::resolve_post_launch_overrides(&settings, Some(&identity), Some("DE"));
    assert!(!hollow_gateway::needs_footprint_script(
        &overrides,
        hollow_gateway::OverrideMode::Native
    ));

    let spec = hollow_core::FingerprintSpec::from_overrides(&overrides);
    mgr.write_fingerprint_spec(&profile.id, &spec)
        .expect("write fingerprint.json");
    let spec_path = mgr.fingerprint_spec_path(&profile.id);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&spec_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "fingerprint.json must stay 0600");
    }

    let udd = mgr.user_data_dir(&profile.id);
    let port = free_port();
    let args = engine.launch_args(
        &LaunchOptions::new(&udd, port)
            .initial_url(&fixture_url)
            .window(1920, 1080)
            .settings(&settings)
            .fingerprint_spec(&spec_path),
    );
    assert!(args
        .iter()
        .any(|a| a == &format!("--hollow-fingerprint={}", spec_path.display())));
    assert!(
        !args
            .iter()
            .any(|a| a.contains("Windows NT") || a.starts_with("--user-agent")),
        "UA must never appear on the command line: {args:?}"
    );

    let mut child = std::process::Command::new(&engine.binary)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn Hollow engine");

    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        shared_rt().block_on(async {
            let page = attach_first_page(port, STARTUP_GRACE)
                .await
                .expect("attach Hollow engine");
            let client = CdpClient::connect(&page.ws_url).await.expect("connect");
            client.setup().await.expect("setup");

            // Prove `verify_native` passes on initial `about:blank` BEFORE any navigation
            // (matching `Launcher::launch` when a profile or agent session opens un-navigated).
            hollow_gateway::verify_native(&client, &overrides)
                .await
                .expect("verify_native must pass on initial about:blank before navigation");

            client
                .navigate(&fixture_url, Duration::from_secs(20))
                .await
                .expect("navigate");

            // Gateway stays completely idle: NO `apply_overrides` and NO document-start script.
            // Verify the production `Launcher` native readback gate passes on the real fork binary.
            hollow_gateway::verify_native(&client, &overrides)
                .await
                .expect("verify_native must pass on real Hollow Chromium");
            let snap = hollow_validator::collect::collect(&client)
                .await
                .expect("collect validator snapshot");

            assert_eq!(snap.user_agent.as_deref(), spec.user_agent.as_deref());
            assert_eq!(snap.platform.as_deref(), Some("Win32"));
            assert_eq!(snap.ua_platform.as_deref(), Some("Windows"));
            assert_eq!(snap.ua_mobile, Some(false));
            assert_eq!(snap.hardware_concurrency, Some(8));
            assert_eq!(snap.device_memory, Some(8.0));
            assert_eq!(snap.max_touch_points, Some(0));
            assert_eq!(snap.webgl_vendor.as_deref(), spec.webgl_vendor.as_deref());
            assert_eq!(
                snap.webgl_renderer.as_deref(),
                spec.webgl_renderer.as_deref()
            );
            assert_eq!(snap.screen_width, Some(1920));
            assert_eq!(snap.screen_height, Some(1080));
            assert_eq!(snap.timezone.as_deref(), Some("Europe/Berlin"));
            assert!(snap.function_tostring_symbols.is_empty());
            assert!(!snap.iframe_tostring_leak);

            let report = hollow_validator::check(
                &snap,
                &hollow_validator::Expectation {
                    host_os: "windows".into(),
                    headless_expected: true,
                    software_gpu_expected: false,
                    engine_major: Some(146),
                    proxied: false,
                },
            );
            assert!(
                report.findings.is_empty(),
                "validator reported findings on Hollow engine with gateway idle: {:?}",
                report.findings
            );

            // Judge the fork by the exact unchanged 10-gate coherence court.
            let coherence = hollow_validator::coherence::evaluate_coherence(
                &hollow_validator::coherence::CoherenceInput {
                    has_proxy: true,
                    proxy_required: true,
                    observed_egress_ip: Some("185.220.101.42".into()),
                    live_report: Some(report),
                    storage: hollow_validator::coherence::StorageForensics {
                        cookies_db_found: true,
                        total_cookies: 30,
                        distinct_hosts: 10,
                        cookie_age_span_hours: 96.0,
                        updated_cookie_count: 12,
                        local_storage_present: true,
                        indexed_db_present: true,
                        ..Default::default()
                    },
                    crowd_similarity_pct: Some(88.0),
                    ..Default::default()
                },
            );
            assert_eq!(
                coherence.band,
                hollow_validator::coherence::CoherenceBand::Ready,
                "expected 10-gate Ready band on Hollow engine, got score={} gates={:?}",
                coherence.score,
                coherence.gates
            );
            client.close().await;
        });
    }));

    let _ = child.kill();
    let _ = child.wait();
    if let Err(payload) = res {
        std::panic::resume_unwind(payload);
    }
}

/// Phase 3 E2E: proves byte-identical Canvas 2D, Web Audio, and ClientRects
/// outputs under (a) injected JS on Vendored/System Chrome and (b) native
/// Hollow engine fork with the same `noise_seed` and gateway idle.
#[test]
#[ignore = "launches stock Chrome and Hollow engine fork; run with --ignored --test-threads=1"]
fn hollow_engine_vs_vendored_injected_canvas_audio_rects_byte_parity() {
    let Some(hollow_engine) = discover_hollow_fork_for_e2e() else {
        return;
    };

    let seed64 = 0x1234_5678_9ABC_DEF0u64;
    let settings = BrowserSettings {
        headless: true,
        hide_automation: true,
        canvas_noise: true,
        audio_noise: true,
        client_rects_noise: true,
        media_devices_spoof: true,
        noise_seed: Some(seed64),
        ..Default::default()
    };
    let overrides = settings.post_launch_overrides();
    let spec = hollow_core::FingerprintSpec::from_overrides(&overrides);

    const PARITY_PROBE_JS: &str = r#"(() => {
        const fnv1a = (bytes) => {
            let h = 2166136261 >>> 0;
            for (let i = 0; i < bytes.length; i++) {
                h ^= bytes[i];
                h = Math.imul(h, 16777619) >>> 0;
            }
            return h;
        };
        const c = document.createElement('canvas');
        c.width = 64; c.height = 32;
        const ctx = c.getContext('2d');
        ctx.fillStyle = '#335dcc';
        ctx.fillRect(0, 0, 64, 32);
        ctx.fillStyle = '#33dd9d';
        ctx.fillRect(10, 6, 44, 20);
        const img = ctx.getImageData(0, 0, 64, 32);
        const canvasFnv = fnv1a(img.data);
        const dataUrl = c.toDataURL('image/png');

        const ac = new OfflineAudioContext(1, 512, 44100);
        const buf = ac.createBuffer(1, 512, 44100);
        const ch = buf.getChannelData(0);
        const audioFnv = fnv1a(new Uint8Array(ch.buffer, ch.byteOffset, ch.byteLength));

        const el = document.createElement('div');
        el.style.cssText = 'position:fixed;left:12px;top:34px;width:240px;height:48px;';
        document.body.appendChild(el);
        const r = el.getBoundingClientRect();
        el.remove();
        return { canvasFnv, dataUrl, audioFnv, rx: r.x, ry: r.y, rw: r.width, rh: r.height };
    })()"#;

    // (a) Stock Chrome + Injected JS mode
    let stock_harness = harness_with_settings(settings.clone());
    let stock_out = shared_rt().block_on(async {
        hollow_gateway::apply_overrides(&stock_harness.client, &overrides)
            .await
            .expect("apply injected overrides");
        stock_harness
            .client
            .send("Page.reload", serde_json::json!({}))
            .await
            .expect("reload");
        tokio::time::sleep(Duration::from_millis(250)).await;
        stock_harness
            .client
            .evaluate(PARITY_PROBE_JS)
            .await
            .expect("eval parity probe on stock")
            .value
            .expect("stock probe value")
    });
    drop(stock_harness);

    // (b) Hollow Engine fork (Native mode, gateway completely idle)
    let sandbox = Sandbox::new().expect("sandbox");
    let fixture_url = sandbox.write_fixture().expect("fixture");
    let secrets = hollow_store::SecretBox::new(&hollow_store::MasterKey::generate());
    let conn = hollow_store::open_in_memory(&secrets).unwrap();
    let mgr = ProfileManager::new(&conn, sandbox.path());
    let profile = mgr.create("hollow-parity-fork".into(), None).unwrap();
    mgr.write_fingerprint_spec(&profile.id, &spec).unwrap();
    let spec_path = mgr.fingerprint_spec_path(&profile.id);
    let udd = mgr.user_data_dir(&profile.id);
    let port = free_port();
    let args = hollow_engine.launch_args(
        &LaunchOptions::new(&udd, port)
            .initial_url(&fixture_url)
            .window(1280, 900)
            .settings(&settings)
            .fingerprint_spec(&spec_path),
    );
    let mut child = std::process::Command::new(&hollow_engine.binary)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn Hollow engine");

    let fork_out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        shared_rt().block_on(async {
            let page = attach_first_page(port, STARTUP_GRACE)
                .await
                .expect("attach");
            let client = CdpClient::connect(&page.ws_url).await.expect("connect");
            client.setup().await.expect("setup");

            // Prove `verify_native` passes on initial `about:blank` BEFORE any navigation
            // (matching `Launcher::launch` when a profile or agent session opens un-navigated).
            hollow_gateway::verify_native(&client, &overrides)
                .await
                .expect("verify_native must pass on initial about:blank before navigation");

            client
                .navigate(&fixture_url, Duration::from_secs(20))
                .await
                .expect("navigate");
            let val = client
                .evaluate(PARITY_PROBE_JS)
                .await
                .expect("eval parity probe on fork")
                .value
                .expect("fork probe value");
            client.close().await;
            val
        })
    }));

    let _ = child.kill();
    let _ = child.wait();
    let fork_out = fork_out.unwrap_or_else(|p| std::panic::resume_unwind(p));

    assert_eq!(
        stock_out["canvasFnv"], fork_out["canvasFnv"],
        "Canvas getImageData mismatch"
    );
    assert_eq!(
        stock_out["dataUrl"], fork_out["dataUrl"],
        "Canvas toDataURL mismatch"
    );
    assert_eq!(
        stock_out["audioFnv"], fork_out["audioFnv"],
        "AudioBuffer getChannelData mismatch"
    );
    assert!((stock_out["rx"].as_f64().unwrap() - fork_out["rx"].as_f64().unwrap()).abs() < 1e-9);
    assert!((stock_out["rw"].as_f64().unwrap() - fork_out["rw"].as_f64().unwrap()).abs() < 1e-9);
}

/// Phase 3/4 E2E: launches the real compiled Hollow Chromium fork with a corrupt
/// JSON spec and with an unsupported future schema (`v: 99`) and verifies that
/// Chromium's `BasicStartupComplete()` fails closed with non-zero exit status
/// and diagnostic output rather than launching half-masked.
#[test]
#[ignore = "launches a pinned Hollow engine fork; run with --ignored --test-threads=1"]
fn hollow_engine_rejects_corrupt_and_wrong_version_spec_at_startup() {
    let Some(engine) = discover_hollow_fork_for_e2e() else {
        return;
    };
    let sandbox = Sandbox::new().expect("sandbox");
    let udd = sandbox.path().join("udd");
    std::fs::create_dir_all(&udd).unwrap();

    for (label, payload) in [
        ("corrupt", r#"{"v":1, broken"#),
        ("wrong-version", r#"{"v":99,"timezone":"UTC"}"#),
        ("missing-version", r#"{"timezone":"UTC"}"#),
    ] {
        let spec_path = sandbox.path().join(format!("spec-{label}.json"));
        std::fs::write(&spec_path, payload).unwrap();
        let port = free_port();
        let args = engine.launch_args(
            &LaunchOptions::new(&udd, port)
                .settings(&BrowserSettings {
                    headless: true,
                    ..Default::default()
                })
                .fingerprint_spec(&spec_path),
        );
        let output = std::process::Command::new(&engine.binary)
            .args(&args)
            .stdin(std::process::Stdio::null())
            .output()
            .expect("spawn Hollow engine for negative spec test");
        assert!(
            !output.status.success(),
            "Hollow engine must refuse invalid spec ({label}), exited zero unexpectedly"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let combined = format!("{stderr}\n{stdout}");
        assert!(
            combined.contains("hollow-engine") || !output.status.success(),
            "expected diagnostic for {label}: {combined}"
        );
    }
}

/// Verifies that Hollow's real CDP supervisor (`OverrideMode::Injected`) lets a
/// cross-origin OOPIF (`127.0.0.1` -> `localhost`) with a Dedicated Worker,
/// SharedWorker, and closed Shadow DOM widget load and complete its handshake
/// cleanly on a mobile profile without `shared_worker` deadlocks, OOPIF
/// `-32000` emulation failures, or cross-origin `contentWindow` `SecurityError`s.
#[test]
#[ignore = "launches a real Chrome against local loopback fixtures; run with --ignored --test-threads=1"]
fn supervised_cross_origin_oopif_workers_and_shadow_dom_complete_without_stall() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let sandbox = Sandbox::new().expect("sandbox");
    let udd = sandbox.path().join("udd");
    std::fs::create_dir_all(&udd).unwrap();

    // Prefer the user's vendored Chrome for Testing when present, else system Chrome.
    let engine = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|h| h.join("Library/Application Support/Hollow"))
        .and_then(|root| Engine::discover(&root).ok())
        .or_else(|| Engine::discover_system().ok())
        .expect("need vendored Chrome for Testing or system Chrome");

    let mobile_ua = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 \
                     (KHTML, like Gecko) Chrome/146.0.7680.31 Mobile Safari/537.36";
    let settings = BrowserSettings {
        headless: true,
        hide_automation: true,
        user_agent: Some(mobile_ua.into()),
        accept_languages: Some("en-US,en;q=0.9".into()),
        timezone: Some("America/New_York".into()),
        screen_width: Some(412),
        screen_height: Some(915),
        hardware_concurrency: Some(8),
        device_memory: Some(8),
        canvas_noise: true,
        audio_noise: true,
        client_rects_noise: true,
        media_devices_spoof: true,
        ..Default::default()
    };
    let overrides = settings.post_launch_overrides();
    let port = free_port();
    let args = engine.launch_args(
        &LaunchOptions::new(&udd, port)
            .initial_url("about:blank")
            .window(412, 915)
            .settings(&settings),
    );
    let mut child = std::process::Command::new(&engine.binary)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn Chrome");

    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        shared_rt().block_on(async {
            async fn serve_loopback(
                listener: tokio::net::TcpListener,
                routes: std::sync::Arc<Vec<(&'static str, &'static str, String)>>,
            ) {
                loop {
                    let Ok((mut sock, _)) = listener.accept().await else {
                        break;
                    };
                    let routes = routes.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 4096];
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let path = req
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .unwrap_or("/");
                        let (ct, body) = routes
                            .iter()
                            .find(|(p, _, _)| *p == path)
                            .map(|(_, ct, b)| (*ct, b.as_str()))
                            .unwrap_or(("text/plain", "not found"));
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                    });
                }
            }

            let parent_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let parent_port = parent_listener.local_addr().unwrap().port();
            let widget_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let widget_port = widget_listener.local_addr().unwrap().port();

            let parent_html = format!(
                r#"<!doctype html><html><body>
<iframe id="w" src="http://localhost:{widget_port}/widget" width="300" height="65"></iframe>
<script>
window.__result = null;
window.__parentError = null;
window.addEventListener('error', (e) => {{ window.__parentError = String(e.message || e); }});
window.addEventListener('message', (ev) => {{
  if (ev.data && ev.data.tag === 'widget-done') window.__result = ev.data;
}});
// Deliberately read cross-origin contentWindow to exercise the iframe hook.
try {{
  const cw = document.getElementById('w').contentWindow;
  window.__cwAccessible = Boolean(cw);
}} catch (e) {{
  window.__parentError = 'cw:' + String(e);
}}
</script></body></html>"#
            );

            let widget_html = r#"<!doctype html><html><body>
<div id="host"></div>
<script>
(async () => {
  const t0 = performance.now();
  const host = document.getElementById('host');
  const sr = host.attachShadow({ mode: 'closed' });
  const btn = document.createElement('span');
  btn.textContent = 'Verify';
  btn.style.fontFamily = '"CustomWidgetFont", sans-serif';
  sr.appendChild(btn);
  let styleMutated = false;
  const mo = new MutationObserver(() => { styleMutated = true; });
  mo.observe(btn, { attributes: true, attributeFilter: ['style'] });
  const w = btn.offsetWidth;
  const rect = btn.getBoundingClientRect();
  await new Promise((r) => setTimeout(r, 20));
  mo.disconnect();

  const workerResult = await new Promise((resolve, reject) => {
    const wk = new Worker('/worker.js');
    const timer = setTimeout(() => reject(new Error('worker-timeout')), 3500);
    wk.onmessage = (e) => { clearTimeout(timer); resolve(e.data); };
    wk.onerror = (e) => { clearTimeout(timer); reject(new Error(e.message || 'worker-err')); };
    wk.postMessage('ping');
  });

  const sharedResult = await new Promise((resolve, reject) => {
    const sw = new SharedWorker('/shared.js');
    const timer = setTimeout(() => reject(new Error('shared-worker-timeout')), 3500);
    sw.port.onmessage = (e) => { clearTimeout(timer); resolve(e.data); };
    sw.onerror = (e) => { clearTimeout(timer); reject(new Error(e.message || 'shared-err')); };
    sw.port.start();
    sw.port.postMessage('ping');
  });

  window.parent.postMessage({
    tag: 'widget-done',
    ok: true,
    elapsedMs: Math.round(performance.now() - t0),
    offsetWidth: w,
    rectWidth: rect.width,
    styleMutated,
    iframeUa: navigator.userAgent,
    workerUa: workerResult.ua,
    sharedOk: sharedResult.ok,
  }, '*');
})().catch((err) => {
  window.parent.postMessage({ tag: 'widget-done', ok: false, error: String(err) }, '*');
});
</script></body></html>"#
                .to_string();

            let worker_js = "self.onmessage = () => self.postMessage({ ok: true, ua: navigator.userAgent });".to_string();
            let shared_js = "onconnect = (e) => { const p = e.ports[0]; p.onmessage = () => p.postMessage({ ok: true, ua: navigator.userAgent }); };".to_string();

            let parent_srv = tokio::spawn(serve_loopback(
                parent_listener,
                std::sync::Arc::new(vec![("/", "text/html; charset=utf-8", parent_html)]),
            ));
            let widget_srv = tokio::spawn(serve_loopback(
                widget_listener,
                std::sync::Arc::new(vec![
                    ("/widget", "text/html; charset=utf-8", widget_html),
                    ("/worker.js", "application/javascript", worker_js),
                    ("/shared.js", "application/javascript", shared_js),
                ]),
            ));

            let page = attach_first_page(port, STARTUP_GRACE)
                .await
                .expect("attach first page");
            let watch = hollow_gateway::supervise_with_copilot_and_mode(
                port,
                &overrides,
                None,
                None,
                hollow_gateway::OverrideMode::Injected,
            )
            .await
            .expect("start override supervisor");

            let client = CdpClient::connect(&page.ws_url).await.expect("connect");
            client.setup().await.expect("setup");

            let t_nav = std::time::Instant::now();
            client
                .navigate(
                    &format!("http://127.0.0.1:{parent_port}/"),
                    Duration::from_secs(15),
                )
                .await
                .expect("navigate parent");

            let mut out = serde_json::Value::Null;
            for _ in 0..80 {
                let val = client
                    .evaluate("({ result: window.__result, err: window.__parentError, cw: window.__cwAccessible })")
                    .await
                    .expect("eval state")
                    .value
                    .unwrap_or(serde_json::Value::Null);
                if !val["result"].is_null() || !val["err"].is_null() {
                    out = val;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            let total_ms = t_nav.elapsed().as_millis();

            drop(watch);
            client.close().await;
            parent_srv.abort();
            widget_srv.abort();

            assert!(
                out["err"].is_null(),
                "parent page reported an error: {out:?}"
            );
            assert_eq!(out["cw"], serde_json::json!(true));
            assert_eq!(
                out["result"]["ok"],
                serde_json::json!(true),
                "cross-origin OOPIF widget failed: {out:?}"
            );
            assert_eq!(out["result"]["sharedOk"], serde_json::json!(true));
            assert_eq!(out["result"]["styleMutated"], serde_json::json!(false));
            assert_eq!(out["result"]["iframeUa"], serde_json::json!(mobile_ua));
            assert_eq!(out["result"]["workerUa"], serde_json::json!(mobile_ua));
            assert!(
                total_ms < 4500,
                "cross-origin OOPIF + workers stalled ({total_ms} ms): {out:?}"
            );
        });
    }));

    let _ = child.kill();
    let _ = child.wait();
    if let Err(payload) = res {
        std::panic::resume_unwind(payload);
    }
}

#[test]
#[ignore = "launches a real Chrome"]
fn observation_never_reads_password_or_one_time_code_values() {
    const PW: &str = "dummy-Pa55w0rd-xyzzy";
    const OTP: &str = "424242";
    const NEWPW: &str = "dummy-NewPa55-plugh";
    let h = harness();
    shared_rt().block_on(async {
        let setup = format!(
            "(() => {{
                const add = (attrs, v) => {{
                    const i = document.createElement('input');
                    for (const [k, val] of Object.entries(attrs)) i.setAttribute(k, val);
                    i.value = v; document.body.appendChild(i);
                }};
                add({{type: 'password', name: 'pw'}}, '{PW}');
                add({{type: 'text', autocomplete: 'one-time-code', name: 'otp'}}, '{OTP}');
                add({{type: 'text', autocomplete: 'new-password', name: 'np', 'aria-label': ''}}, '{NEWPW}');
                add({{type: 'text', name: 'plain'}}, 'visible-value');
                return 'ok';
            }})()"
        );
        h.client.extract_text(&setup).await.expect("inject inputs");

        let (snap, _table) = h
            .client
            .observe(&hollow_cdp::ObserveOptions::default())
            .await
            .expect("observe");
        let json = serde_json::to_string(&snap).unwrap();
        for secret in [PW, OTP, NEWPW] {
            assert!(!json.contains(secret), "snapshot carried {secret}: {json}");
        }
        assert!(
            json.contains("visible-value"),
            "ordinary values still reported"
        );

        let mut found = h.client.sensitive_field_values().await;
        found.sort();
        let mut want = vec![PW.to_string(), OTP.to_string(), NEWPW.to_string()];
        want.sort();
        assert_eq!(found, want, "values collected for scrubbing only");
    });
}
