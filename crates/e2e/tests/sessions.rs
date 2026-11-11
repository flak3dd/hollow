//! End-to-end tests for the session lifecycle, against a real Chrome.
//!
//! These are `#[ignore]`d by default, for the same reasons as `browser.rs`:
//! Chrome is slow, needs a display, and these tests write to a temp directory.
//! Enable with:
//!
//! ```text
//! cargo test -p hollow-e2e --test sessions -- --ignored --test-threads=1
//! ```
//!
//! `--test-threads=1` is required, not a nicety. Every test here launches a
//! real browser through a real [`SessionManager`], and the manager is
//! process-wide state - two of these running at once would fight over the same
//! ports and profile rows.
//!
//! # What these prove
//!
//! The lower layers each have their own e2e coverage: `browser.rs` proves a
//! browser launches and can be driven, `proxy.rs` proves the endpoint behaves.
//! What nothing else covers is *the gateway's own contribution* - the ordering,
//! the cleanup, and the promise that a launch either comes back attached or
//! leaves nothing running. That is what this file is for.

use hollow_cdp::ObserveOptions;
use hollow_core::{BrowserSettings, Profile, ProfileId, WindowColor, WindowGeometry};
use hollow_e2e::Sandbox;
use hollow_gateway::{LaunchOptions, SessionManager};
use hollow_store::{MasterKey, SecretBox};
use std::sync::Arc;
use std::time::Duration;

/// The process-wide runtime.
///
/// Shared for the reason documented in `browser.rs`: a `CdpClient` spawns its
/// reader task on the runtime that made it, so a second runtime dropped mid-test
/// makes every later CDP command fail with a confusing shutdown error.
fn shared_rt() -> &'static tokio::runtime::Runtime {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("build runtime")
    })
}

/// A manager, a real data root, and a profile with its directory in place.
struct Fixture {
    mgr: SessionManager,
    profile_id: ProfileId,
    _sandbox: Sandbox,
    fixture_url: String,
}

fn fixture_with(settings: BrowserSettings) -> Fixture {
    let sandbox = Sandbox::new().expect("sandbox");
    let fixture_url = sandbox.write_observe_fixture().expect("write fixture");

    let secrets = Arc::new(SecretBox::new(&MasterKey::from_bytes([9u8; 32])));
    let conn = hollow_store::open_in_memory(&secrets).expect("store");

    let profile_id = ProfileId::new();
    let mut profile = Profile {
        id: profile_id,
        name: "session-e2e".into(),
        settings,
        ..Profile::new("session-e2e".into()).expect("valid name")
    };
    profile.geometry = WindowGeometry {
        max_width: 1200,
        max_height: 800,
        min_width: Some(400),
        min_height: Some(300),
    };
    profile.color = WindowColor::default();
    hollow_store::upsert_profile(&conn, &profile).expect("insert profile");

    // The manager derives the data directory from the data root, and Chrome
    // will not create it for us.
    let udd = sandbox
        .path()
        .join("profiles")
        .join(profile_id.to_string())
        .join("data");
    std::fs::create_dir_all(&udd).expect("create user data dir");

    Fixture {
        mgr: SessionManager::new(conn, sandbox.path(), secrets),
        profile_id,
        _sandbox: sandbox,
        fixture_url,
    }
}

fn fixture() -> Fixture {
    fixture_with(BrowserSettings::default())
}

fn opts(url: &str) -> LaunchOptions {
    LaunchOptions {
        url: Some(url.to_string()),
        ..Default::default()
    }
}

/// What a Permissions API query reports for `name`, as the page sees it.
async fn perm_state(client: &hollow_cdp::CdpClient, name: &str) -> String {
    client
        .send(
            "Runtime.evaluate",
            serde_json::json!({
                "expression": format!(
                    "navigator.permissions.query({{name:'{name}'}}).then(r=>r.state)"
                ),
                "returnByValue": true,
                "awaitPromise": true,
            }),
        )
        .await
        .ok()
        .and_then(|v| {
            v.pointer("/result/value")
                .and_then(|s| s.as_str())
                .map(String::from)
        })
        .unwrap_or_else(|| "<unreadable>".into())
}

#[test]
#[ignore = "launches a real Chrome"]
fn a_launched_session_is_attached_and_drivable() {
    shared_rt().block_on(async {
        let f = fixture();
        let status = f
            .mgr
            .launch(f.profile_id, &opts(&f.fixture_url))
            .await
            .expect("launch");

        assert!(
            !status.proxied,
            "an unproxied profile must not claim a proxy"
        );
        assert_eq!(status.actions_used, 0);
        assert_eq!(
            status.refs_held, 0,
            "nothing is observed until something asks"
        );

        // The real point: the session returned by the manager is attached to a live
        // page, not merely that a process exists.
        let session = f.mgr.get(status.id).expect("session");
        let (snapshot, _refs) = session
            .client
            .observe(&ObserveOptions::default())
            .await
            .expect("observe");
        assert!(
            snapshot.elements.iter().any(|e| e.role == "button"),
            "the observed fixture should expose its button, saw {:?}",
            snapshot.elements.len()
        );

        f.mgr.stop(status.id).await.expect("stop");
    })
}

/// The gateway's central promise: a profile gets one session at a time.
///
/// Two browsers on one data directory corrupt each other's profile, and Chrome
/// enforces this with a lock file that the failure surfaces from nowhere
/// useful. Catching it here gives a message that names the session to stop.
#[test]
#[ignore = "launches a real Chrome"]
fn a_second_launch_of_the_same_profile_is_refused() {
    shared_rt().block_on(async {
        let f = fixture();
        let first = f
            .mgr
            .launch(f.profile_id, &opts(&f.fixture_url))
            .await
            .expect("launch");

        let err = f
            .mgr
            .launch(f.profile_id, &opts(&f.fixture_url))
            .await
            .expect_err("a second launch must be refused");

        // The message has to tell the caller what to do about it.
        let text = err.to_string();
        assert!(text.contains(&first.id.to_string()), "unhelpful: {text}");
        assert!(text.contains("stop"), "unhelpful: {text}");

        f.mgr.stop(first.id).await.expect("stop");
    })
}

/// Stopping, then relaunching, has to work. This is the case that a leaked
/// Chrome or a stale lock row would break, and it is why `stop` clears the row
/// rather than leaving it for the next launch to trip over.
#[test]
#[ignore = "launches a real Chrome"]
fn a_profile_can_be_relaunched_after_being_stopped() {
    shared_rt().block_on(async {
        let f = fixture();
        let first = f
            .mgr
            .launch(f.profile_id, &opts(&f.fixture_url))
            .await
            .expect("first launch");
        f.mgr.stop(first.id).await.expect("stop");

        // A moment for the port to come free, which is what a real relaunch needs.
        tokio::time::sleep(Duration::from_millis(500)).await;

        let second = f
            .mgr
            .launch(f.profile_id, &opts(&f.fixture_url))
            .await
            .expect("relaunch");

        assert_ne!(first.id, second.id, "a new session needs a new id");
        f.mgr.stop(second.id).await.expect("stop");
    })
}

/// Stopping twice must fail rather than tear down a session that is already
/// gone, so a retrying caller is not told it worked when nothing happened.
#[test]
#[ignore = "launches a real Chrome"]
fn stopping_an_unknown_session_reports_it() {
    shared_rt().block_on(async {
        let f = fixture();
        let status = f
            .mgr
            .launch(f.profile_id, &opts(&f.fixture_url))
            .await
            .expect("launch");
        f.mgr.stop(status.id).await.expect("first stop");

        let err = f
            .mgr
            .stop(status.id)
            .await
            .expect_err("a second stop must be refused");
        assert!(err.to_string().contains("no live session"), "got: {err}");
    })
}

/// The overrides are the whole reason [`SessionManager`] applies anything after
/// attach rather than putting it in the launch flags. This is the test that
/// would catch the order-of-operations bug described in `overrides`: if the
/// user agent were sent before the locale, the latter would silently win.
#[test]
#[ignore = "launches a real Chrome"]
fn post_launch_overrides_reach_the_page() {
    shared_rt().block_on(async {
        let f = fixture_with(BrowserSettings {
            user_agent: Some("HollowE2E/1.0 (override probe)".into()),
            accept_languages: Some("de-DE,de;q=0.9".into()),
            timezone: Some("Europe/Berlin".into()),
            ..Default::default()
        });

        let status = f
            .mgr
            .launch_profile(f.profile_id, &opts(&f.fixture_url))
            .await
            .expect("launch with overrides");
        let session = f.mgr.get(status.id).expect("session");

        let ua: String = session
            .client
            .send(
                "Runtime.evaluate",
                serde_json::json!({ "expression": "navigator.userAgent", "returnByValue": true }),
            )
            .await
            .expect("read user agent")
            .pointer("/result/value")
            .and_then(|v| v.as_str())
            .expect("a user agent string")
            .to_string();
        assert!(ua.contains("HollowE2E/1.0"), "override did not apply: {ua}");

        // Notifications are deliberately *not* covered here. Hollow used to
        // offer a `block_notifications` setting, and it was removed rather than
        // shipped: Chrome 153's `Browser.setPermission` rejects every permission
        // with `Invalid parameters (-32602)`, and the only route that does work
        // - `Browser.grantPermissions` with an empty list - denies every
        // permission, so "block notifications" would have quietly taken
        // geolocation and the camera with it. If a future Chrome fixes
        // `setPermission`, this is the place to add the test back.
        assert_eq!(
            perm_state(&session.client, "notifications").await,
            "prompt",
            "no override should touch permissions"
        );

        f.mgr.stop(status.id).await.expect("stop");
    })
}

/// The antidetect contract: overrides must follow tabs, not only the page
/// that existed at attach.
///
/// `apply_overrides` reaches one target. Without the browser-level watcher a
/// tab opened after launch - Ctrl+T, a `target="_blank"` link, a
/// `window.open` - reports the host's real user agent, platform and client
/// hints while the first page reports the profile's, and a fingerprinting
/// page that reads both (or just the second) sees a browser contradicting
/// itself. This test opens a tab the way a page does and reads its identity.
#[test]
#[ignore = "launches a real Chrome"]
fn user_agent_overrides_follow_new_tabs() {
    shared_rt().block_on(async {
        let f = fixture_with(BrowserSettings {
            user_agent: Some(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                 (KHTML, like Gecko) Chrome/133.0.6778.86 Safari/537.36"
                    .into(),
            ),
            accept_languages: Some("de-DE,de;q=0.9".into()),
            timezone: Some("Europe/Berlin".into()),
            ..Default::default()
        });

        let status = f
            .mgr
            .launch_profile(f.profile_id, &LaunchOptions::default())
            .await
            .expect("launch with overrides");
        let session = f.mgr.get(status.id).expect("session");

        // A tab the way a page opens one. It arrives paused at startup (the
        // watcher attaches with waitForDebuggerOnStart), gets the profile's
        // overrides applied in that state, and is released; the assertions
        // below therefore also prove the release happened, because a tab left
        // waiting never answers an evaluate at all.
        //
        // The tab opens on the fixture rather than about:blank because
        // `navigator.userAgentData` is exposed only in a secure context, and
        // about:blank - the one page every other test can use - reports it
        // as null even on an unoverridden browser. Asserting client hints
        // there would test the page, not the override.
        let new_id = session
            .client
            .send(
                "Target.createTarget",
                serde_json::json!({ "url": f.fixture_url }),
            )
            .await
            .expect("open a tab")
            .get("targetId")
            .and_then(|v| v.as_str())
            .expect("a target id")
            .to_string();

        let tab = hollow_cdp::attach_tab(session.debug_port, &new_id, Duration::from_secs(10))
            .await
            .expect("attach the new tab");

        // The tab's navigation lands after its release, so poll until the
        // override is visible rather than asserting against a page that has
        // not committed yet.
        let mut ua = String::new();
        for _ in 0..100 {
            ua = js_string(&tab, "navigator.userAgent").await;
            if ua.contains("Windows NT 10.0") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            ua.contains("Windows NT 10.0"),
            "the new tab does not carry the user agent override: {ua}"
        );

        // The platform and the client hints must agree with that string, not
        // with the host: a Mac claiming a Windows footprint reports Win32 and
        // Windows here, and anything else is the contradiction the metadata
        // derivation exists to prevent.
        assert_eq!(js_string(&tab, "navigator.platform").await, "Win32");
        assert_eq!(
            js_string(
                &tab,
                "navigator.userAgentData && navigator.userAgentData.platform"
            )
            .await,
            "Windows"
        );
        let hints = js_string(
            &tab,
            "navigator.userAgentData.getHighEntropyValues(['platformVersion'])\
             .then(v => v.platformVersion)",
        )
        .await;
        assert_eq!(
            hints, "10.0.0",
            "the client hint must repeat the UA's NT version"
        );

        // The timezone and locale travelled with the tab too.
        assert_eq!(
            js_string(&tab, "Intl.DateTimeFormat().resolvedOptions().timeZone").await,
            "Europe/Berlin"
        );
        assert_eq!(js_string(&tab, "navigator.language").await, "de-DE");

        f.mgr.stop(status.id).await.expect("stop");
    })
}

/// Reads a string out of a page, failing the test on anything else.
async fn js_string(client: &hollow_cdp::CdpClient, expr: &str) -> String {
    let v = client
        .send(
            "Runtime.evaluate",
            serde_json::json!({
                "expression": expr,
                "returnByValue": true,
                "awaitPromise": true,
            }),
        )
        .await
        .expect("evaluate")
        .pointer("/result/value")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    v.as_str()
        .map(str::to_string)
        .unwrap_or_else(|| v.to_string())
}

/// Stopping everything must leave no session behind, including on the path
/// where one of several teardowns fails. Shutdown depends on this.
#[test]
#[ignore = "launches a real Chrome"]
fn stop_all_clears_every_session() {
    shared_rt().block_on(async {
        let f = fixture();
        let a = f
            .mgr
            .launch(f.profile_id, &opts(&f.fixture_url))
            .await
            .expect("launch");
        assert_eq!(f.mgr.status().len(), 1);

        f.mgr.stop_all().await;
        assert!(f.mgr.status().is_empty(), "a session survived stop_all");
        assert!(f.mgr.get(a.id).is_err());
    })
}

/// A crash leaves a lock row whose process is gone. The documented recovery is
/// that the next launch clears it, because a state the system can reason about
/// should not need a human to clear a database by hand.
#[test]
#[ignore = "launches a real Chrome"]
fn a_lock_left_by_a_dead_process_is_cleared_on_launch() {
    shared_rt().block_on(async {
        let f = fixture();
        // Scoped, because the guard holds the manager's connection mutex and the
        // launch below needs that same mutex. Holding it across the launch is a
        // self-deadlock, not a slow test.
        {
            let conn = f.mgr.connection_for_test();
            hollow_supervisor::write_lock(
                &conn,
                &hollow_supervisor::ProfileLock::new(
                    f.profile_id,
                    // A pid that cannot be alive: the highest plausible pid on
                    // macOS is well below this, so liveness is false for the
                    // right reason.
                    999_999,
                    String::new(),
                ),
            )
            .expect("write a stale lock");
        }

        let status = f
            .mgr
            .launch(f.profile_id, &opts(&f.fixture_url))
            .await
            .expect("a stale lock must not block a launch");

        f.mgr.stop(status.id).await.expect("stop");
    })
}

/// An external SIGKILL leaves a live session row and a lock whose pid is gone.
/// Documented recovery: `stop` still tears down (terminate tolerates an
/// already-dead child), releases the debug port, and clears the lock so the
/// next launch is not blocked by debris. This is the dead-browser path beyond
/// the planted stale-lock test above.
#[test]
#[ignore = "launches a real Chrome"]
fn a_killed_browser_releases_its_port_and_can_be_relaunched() {
    shared_rt().block_on(async {
        let f = fixture();
        let first = f
            .mgr
            .launch(f.profile_id, &opts(&f.fixture_url))
            .await
            .expect("launch");

        let port = {
            let session = f.mgr.get(first.id).expect("session");
            session.debug_port
        };

        let pid = {
            let conn = f.mgr.connection_for_test();
            hollow_supervisor::read_lock(&conn, &f.profile_id)
                .expect("read lock")
                .expect("lock row after launch")
                .pid
        };

        hollow_supervisor::kill_pid(pid).expect("SIGKILL the browser");

        // The Session still holds the `Child`, so the pid can remain a zombie
        // until `stop` reaps it — `pid_is_alive` would still be true here.
        // Brief pause so the kernel finishes the kill before terminate races it.
        tokio::time::sleep(Duration::from_millis(200)).await;

        f.mgr.stop(first.id).await.expect("stop after kill");

        let mut reaped = false;
        for _ in 0..100 {
            if !hollow_supervisor::pid_is_alive(pid) {
                reaped = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(
            reaped,
            "browser pid {pid} still alive after stop reaped the Child"
        );

        assert!(
            std::net::TcpListener::bind(("127.0.0.1", port)).is_ok(),
            "debug port {port} still held after stop of a killed browser"
        );

        // Brief pause so the OS finishes reclaiming the prior CDP listener
        // before the next launch allocates and attaches.
        tokio::time::sleep(Duration::from_millis(500)).await;

        let second = f
            .mgr
            .launch(f.profile_id, &opts(&f.fixture_url))
            .await
            .expect("relaunch after killed browser + stop");

        assert_ne!(first.id, second.id, "a new session needs a new id");
        f.mgr.stop(second.id).await.expect("stop");
    })
}
