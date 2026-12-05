use super::*;
use hollow_core::{Accent, Theme};

/// A test's temporary data root, removed when the test ends.
///
/// This is not tidiness. Each of these roots holds a copy of the pinned
/// engine and a browser data directory, and `launch` tests that never call
/// `stop` leave a live process behind — so a suite that only cleared the
/// directory on the way *in* accumulated every root every run. That is how
/// a test run filled a 926 GB disk and why unrelated tests began failing
/// with `No space left on device` from a stub that could not write its own
/// arguments. Cleanup belongs to the end of the test, not the start.
///
/// Derefs to `PathBuf`, so a call site that passed `&root` to something
/// wanting a `&Path` still does, and `root.join(..)` still works.
pub(super) struct Scratch(PathBuf);

impl std::ops::Deref for Scratch {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Best effort: a browser still running out of a previous test can
        // still hold the directory open. What is left behind then is
        // small, and the next run of the same test removes it anyway.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl From<&Scratch> for PathBuf {
    fn from(s: &Scratch) -> Self {
        s.0.clone()
    }
}

pub(super) fn root(tag: &str) -> Scratch {
    let d = std::env::temp_dir().join(format!(
        "hollow-launch-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Scratch(d)
}

/// A stand-in engine that exits immediately.
///
/// A real browser would make these tests slow and would need a display; what
/// the launch path is responsible for is the command line, not Chrome's
/// behaviour, so a script that records its arguments tests exactly that.
pub(crate) fn stub_engine(dir: &Path, log: &Path) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let p = dir.join("stub-engine");
    std::fs::write(
        &p,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{log}.tmp' && mv '{log}.tmp' '{log}'\nsleep 30\n",
            log = log.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

/// A stand-in engine that exits at once.
///
/// This is what a closed browser window looks like to the launcher: the
/// process is gone, but nothing told Hollow about it. Sleeping instead would
/// mean killing it, and killing it by name would also kill the stubs
/// belonging to every other test in this binary running in parallel.
pub(super) fn stub_engine_exits(dir: &Path, log: &Path) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let p = dir.join("stub-engine-exits");
    std::fs::write(
        &p,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{log}.tmp' && mv '{log}.tmp' '{log}'\nexit 0\n",
            log = log.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

pub(crate) fn pin(root: &Path, binary: &Path) {
    let dir = root.join("engines").join("test-1");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(binary, dir.join("stub-engine")).unwrap();
    std::fs::write(root.join("engines").join("current"), "test-1\n").unwrap();
}

/// A stand-in engine that lives inside a `.app`, pinned as `bundled`.
///
/// The bare stubs above cannot exercise branding at all: there is no
/// bundle to copy, so every launch falls back to the unbranded engine. This
/// is the shape the launch path actually meets on macOS - a browser inside
/// a bundle - with a script instead of Chrome behind it.
pub(super) fn stub_bundle(root: &Path, name: &str, log: &Path) -> PathBuf {
    let bundle = root
        .join("engines")
        .join("bundled")
        .join(format!("{name}.app"));
    let macos = bundle.join("Contents").join("MacOS");
    std::fs::create_dir_all(&macos).unwrap();
    std::fs::create_dir_all(bundle.join("Contents").join("Resources")).unwrap();
    let exe = macos.join(name);
    std::fs::write(
        &exe,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{log}.tmp' && mv '{log}.tmp' '{log}'\nsleep 30\n",
            log = log.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(
        bundle.join("Contents").join("Info.plist"),
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
                 <plist version=\"1.0\"><dict>\
                 <key>CFBundleExecutable</key><string>{name}</string>\
                 <key>CFBundleIdentifier</key><string>com.example.browser</string>\
                 <key>CFBundleName</key><string>{name}</string>\
                 <key>CFBundleDisplayName</key><string>{name}</string>\
                 </dict></plist>\n"
        ),
    )
    .unwrap();
    std::fs::write(root.join("engines").join("current"), "bundled\n").unwrap();
    exe
}

/// The name a profile's branded copy is recorded under.
fn branded_name(root: &Path, id: &ProfileId, name: &str) -> Option<String> {
    let plist = root
        .join("branded")
        .join(id.to_string())
        .join(format!("{name}.app"))
        .join("Contents")
        .join("Info.plist");
    std::fs::read_to_string(plist).ok()
}

/// The arguments the stub recorded.
///
/// Waits for the file rather than reading it once: `spawn` returns as soon
/// as the child exists, so the child has not necessarily run far enough to
/// write anything yet.
///
/// It also waits for the file to *stop changing* rather than merely to be
/// non-empty. The stub's shell writes the whole argument list with one
/// `printf`, but a long argument — a `--user-data-dir` path, a
/// `--load-extension` path — can reach the file in more than one write, and
/// a reader arriving mid-write sees a genuine prefix. That is not a
/// theoretical race: "recorded no `--load-extension`" and "never recorded
/// anything" were both real failures from this one helper, on different
/// tests, depending only on how loaded the machine was. Two identical reads
/// in a row mean the write is over.
pub(super) fn args_of(log: &Path) -> Vec<String> {
    let mut previous: Option<String> = None;
    // 600 × 25 ms. Bounded, but well clear of the delay a loaded test run
    // can put between fork and exec.
    for _ in 0..600 {
        if let Ok(s) = std::fs::read_to_string(log) {
            if !s.is_empty() && previous.as_deref() == Some(s.as_str()) {
                return s.lines().map(str::to_string).collect();
            }
            previous = Some(s);
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    panic!(
        "the stub engine never finished recording its arguments at {}; last seen {:?}",
        log.display(),
        previous.unwrap_or_default()
    );
}

/// A profile's own settings must reach the command line. The launcher used
/// to hardcode `BrowserSettings::default()` and throw away everything the
/// profile carried, so `extraArgs` and `headless` were stored, returned by
/// the API, and then silently ignored at launch.
#[tokio::test]
async fn a_profiles_own_settings_reach_the_command_line() {
    let r = root("settings");
    let log = r.join("args.log");
    let binary = stub_engine(&r.join("src"), &log);
    pin(&r, &binary);

    let l = Launcher::new(&r);
    let mut profile = Profile::new("configured".into()).unwrap();
    profile.settings.extra_args = vec!["--hollow-marker=1".into()];
    profile.settings.headless = true;

    l.launch(&profile, None, None, false).await.unwrap();
    let args = args_of(&log);

    assert!(
        args.iter().any(|a| a == "--hollow-marker=1"),
        "the profile's extra argument was dropped: {args:?}"
    );
    assert!(
        args.iter().any(|a| a.starts_with("--headless")),
        "the profile's headless setting was dropped: {args:?}"
    );
    let _ = l.stop(&profile.id).await;
}

/// The CDP port of a live instance, which is what a caller attaches to.
#[tokio::test]
async fn a_running_profile_reports_its_debug_port() {
    let r = root("port");
    let log = r.join("args.log");
    let binary = stub_engine(&r.join("src"), &log);
    pin(&r, &binary);

    let l = Launcher::new(&r);
    let profile = Profile::new("ported".into()).unwrap();
    let launched = l.launch(&profile, None, None, false).await.unwrap();

    let port = l
        .debug_port(&profile.id)
        .await
        .expect("a live instance has a port");
    assert_eq!(port, launched.debug_port);

    let _ = l.stop(&profile.id).await;
    assert_eq!(
        l.debug_port(&profile.id).await,
        None,
        "a stopped profile has nothing to attach to"
    );
}

/// A profile that was never launched has no port, and saying so is what
/// keeps a fingerprint request from attaching to nothing for twenty seconds.
#[tokio::test]
async fn a_profile_that_never_ran_has_no_debug_port() {
    let r = root("no-port");
    let l = Launcher::new(&r);
    let profile = Profile::new("absent".into()).unwrap();
    assert_eq!(l.debug_port(&profile.id).await, None);
}

/// A browser that exited on its own must not keep reporting its old port.
/// The caller attaches to whatever this returns, so a stale entry would
/// turn every later request into a timeout that says nothing about why.
#[tokio::test]
async fn a_browser_that_exited_reports_no_port() {
    let r = root("exited-port");
    let log = r.join("args.log");
    let binary = stub_engine_exits(&r.join("src"), &log);
    pin(&r, &binary);

    let l = Launcher::new(&r);
    let profile = Profile::new("vanished".into()).unwrap();
    l.launch(&profile, None, None, false).await.unwrap();

    let mut gone = false;
    for _ in 0..200 {
        if l.debug_port(&profile.id).await.is_none() {
            gone = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(gone, "a dead browser kept reporting a live port");
}

#[test]
fn a_pinned_engine_is_read_from_a_version_file() {
    let r = root("pin");
    std::fs::create_dir_all(r.join("engines")).unwrap();
    std::fs::write(r.join("engines").join("current"), "154.0.8037.57\n").unwrap();
    assert_eq!(pinned_engine_version(&r).as_deref(), Some("154.0.8037.57"));
}

/// A version file with a comment or a blank line must not become part of a
/// directory name, or the lookup silently misses.
#[test]
fn a_pinned_version_tolerates_comments_and_blank_lines() {
    let r = root("pin-comments");
    std::fs::create_dir_all(r.join("engines")).unwrap();
    std::fs::write(
        r.join("engines").join("current"),
        "# the pinned engine\n\n 1.2.3 \n",
    )
    .unwrap();
    assert_eq!(pinned_engine_version(&r).as_deref(), Some("1.2.3"));
}

#[test]
fn an_absent_pin_is_not_a_version() {
    let r = root("pin-absent");
    assert_eq!(pinned_engine_version(&r), None);
}

/// The whole point of the check: a themed launch must refuse rather than
/// start an unthemed browser that looks like the skin failed.
#[tokio::test]
async fn a_themed_launch_refuses_without_a_vendored_engine() {
    let r = root("themed-no-engine");
    let l = Launcher::new(&r);
    let err = l.resolve_engine(true).unwrap_err();
    assert!(matches!(err, LaunchError::NoVendoredEngine));
    // The message has to name the reason, since this is the error a user
    // will hit first and it is not obvious from "no engine".
    assert!(err.to_string().contains("137"), "{}", err);
}

/// A pin that names a version with no binary must not fall back to the
/// system browser: that would defeat the pin silently.
#[tokio::test]
async fn a_pin_pointing_at_nothing_is_an_error() {
    let r = root("pin-broken");
    std::fs::create_dir_all(r.join("engines").join("9.9.9")).unwrap();
    std::fs::write(r.join("engines").join("current"), "9.9.9").unwrap();
    let l = Launcher::new(&r);
    assert!(matches!(
        l.resolve_engine(false),
        Err(LaunchError::Engine(_))
    ));
}

#[tokio::test]
async fn an_unthemed_launch_falls_back_to_a_system_engine() {
    let r = root("unthemed-system");
    let l = Launcher::new(&r);
    // Only meaningful on a machine that has a browser; the point is that a
    // missing pin does not become an error.
    if let Ok(e) = l.resolve_engine(false) {
        assert!(!e.binary.as_os_str().is_empty());
    }
}

/// The end-to-end case: a real launch, with the real command line, carrying
/// the real theme extension.
#[tokio::test]
async fn a_themed_launch_passes_the_generated_extension() {
    let r = root("themed-e2e");
    let log = r.join("args.log");
    let binary = stub_engine(&r.join("src"), &log);
    pin(&r, &binary);

    // A skin on disk, as the API would have written it.
    std::fs::write(
        r.join("appearance.json"),
        serde_json::to_vec(&hollow_core::Skin {
            theme: Theme::Dark,
            accent: Accent::Moss,
            ..Default::default()
        })
        .unwrap(),
    )
    .unwrap();

    let l = Launcher::new(&r);
    let profile = Profile::new("test".into()).unwrap();
    let out = l.launch(&profile, None, None, true).await.unwrap();
    assert!(out.themed, "the launch should report itself themed");

    let args = args_of(&log);
    let ext = args
        .iter()
        .find(|a| a.starts_with("--load-extension="))
        .expect("no --load-extension in the real command line");
    assert_eq!(
        ext,
        &format!(
            "--load-extension={}",
            crate::theme_extension::theme_dir(&r).display()
        )
    );
    // The extension the browser was pointed at must actually exist.
    assert!(
        crate::theme_extension::theme_manifest_path(&r).exists(),
        "the launch pointed at an extension that was never written"
    );
    // The browser is still isolated, and still debuggable.
    assert!(args.iter().any(|a| a.starts_with("--user-data-dir=")));
    assert!(args
        .iter()
        .any(|a| a.starts_with("--remote-debugging-port=")));
    l.stop(&profile.id).await.unwrap();
}

/// A profile with no theme must not get the flag at all, rather than getting
/// it with an empty value.
#[tokio::test]
async fn an_unthemed_launch_passes_no_extension() {
    let r = root("unthemed-e2e");
    let log = r.join("args.log");
    let binary = stub_engine(&r.join("src"), &log);
    pin(&r, &binary);

    let l = Launcher::new(&r);
    let profile = Profile::new("plain".into()).unwrap();
    let out = l.launch(&profile, None, None, false).await.unwrap();
    assert!(!out.themed);
    let args = args_of(&log);
    assert!(
        !args.iter().any(|a| a.starts_with("--load-extension")),
        "{args:?}"
    );
    l.stop(&profile.id).await.unwrap();
}

/// One browser per profile. A second launch must be refused rather than
/// starting a process that fights the first one over the same data dir.
#[tokio::test]
async fn a_profile_cannot_be_launched_twice() {
    let r = root("twice");
    let log = r.join("args.log");
    let binary = stub_engine(&r.join("src"), &log);
    pin(&r, &binary);

    let l = Launcher::new(&r);
    let profile = Profile::new("dup".into()).unwrap();
    l.launch(&profile, None, None, true).await.unwrap();
    let second = l.launch(&profile, None, None, true).await;
    assert!(matches!(second, Err(LaunchError::AlreadyRunning)));
    l.stop(&profile.id).await.unwrap();
}

#[tokio::test]
async fn stopping_something_not_running_is_not_an_error() {
    let r = root("stop-unknown");
    let l = Launcher::new(&r);
    let id = Profile::new("nope".into()).unwrap().id;
    l.stop(&id).await.unwrap();
}

#[tokio::test]
async fn an_untracked_profile_is_unknown_not_stopped() {
    let r = root("untracked");
    let l = Launcher::new(&r);
    let id = Profile::new("other".into()).unwrap().id;
    assert_eq!(l.is_running(&id).await, None);
}

/// The launch must not put anything in the browser's own directory. The
/// `data/` opacity rule is the reason the theme is generated at the root.
#[tokio::test]
async fn a_launch_writes_nothing_into_the_profile_data_dir() {
    let r = root("no-data-writes");
    let log = r.join("args.log");
    let binary = stub_engine(&r.join("src"), &log);
    pin(&r, &binary);
    std::fs::write(
        r.join("appearance.json"),
        serde_json::to_vec(&hollow_core::Skin::default()).unwrap(),
    )
    .unwrap();

    let l = Launcher::new(&r);
    let profile = Profile::new("isolated".into()).unwrap();
    l.launch(&profile, None, None, true).await.unwrap();

    let data = l.user_data_dir(&profile.id);
    let entries: Vec<_> = std::fs::read_dir(&data)
        .map(|d| d.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default();
    // Chrome creates its own scaffolding here; anything else is ours.
    let chrome_owns = |n: &std::ffi::OsStr| {
        let n = n.to_string_lossy();
        n == "Default" || n.starts_with("Singleton") || n == "Local State"
    };
    assert!(
        entries.iter().all(|n| chrome_owns(n)),
        "unexpected files in the browser's data dir: {entries:?}"
    );
    l.stop(&profile.id).await.unwrap();
}

/// The menu bar name comes from the bundle, so a launch has to run the
/// profile's own copy of the browser rather than the shared one.
#[tokio::test]
async fn a_launch_runs_the_copy_named_after_the_profile() {
    let r = root("branded");
    let log = r.join("args.log");
    stub_bundle(&r, "Test Browser", &log);

    let l = Launcher::new(&r);
    let profile = Profile::new("Work Two".into()).unwrap();
    let launched = l.launch(&profile, None, None, false).await.unwrap();

    // The stub writes its log only once it runs, so recorded arguments are
    // proof that the copy's own executable was the one started.
    let args = args_of(&log);
    assert!(
        args.iter().any(|a| a.starts_with("--user-data-dir=")),
        "the branded copy was not launched: {args:?}"
    );
    assert!(
        launched.engine.starts_with("Work Two"),
        "the launch did not report the branded name: {}",
        launched.engine
    );

    let plist = branded_name(&r, &profile.id, "Work Two")
        .expect("the launch produced no copy named after the profile");
    // plutil rewrites the file, so the check is on values rather than on
    // the exact bytes: both name keys the menu bar and the Dock read have
    // to carry the profile's name.
    for key in ["CFBundleName", "CFBundleDisplayName"] {
        assert!(
            plist.contains(&format!("<key>{key}</key>")),
            "the copy has no {key}: {plist}"
        );
    }
    assert_eq!(
        plist.matches("<string>Work Two</string>").count(),
        2,
        "the copy is not named for the menu bar: {plist}"
    );
    // The inner binary keeps the browser's name, so the bundle can be
    // renamed without Chrome failing to find itself.
    let exe = r
        .join("branded")
        .join(profile.id.to_string())
        .join("Work Two.app")
        .join("Contents")
        .join("MacOS")
        .join("Test Browser");
    assert!(exe.is_file(), "the copy has no executable at {exe:?}");

    let _ = l.stop(&profile.id).await;
}

/// Renaming a profile has to rename its copy, or the menu bar keeps
/// showing a name the user has already changed.
#[tokio::test]
async fn a_renamed_profile_gets_its_copy_renamed() {
    let r = root("branded-rename");
    let log = r.join("args.log");
    stub_bundle(&r, "Test Browser", &log);

    let l = Launcher::new(&r);
    let mut profile = Profile::new("Alice".into()).unwrap();
    l.launch(&profile, None, None, false).await.unwrap();
    let _ = l.stop(&profile.id).await;
    assert!(branded_name(&r, &profile.id, "Alice").is_some());

    profile.name = "Bob".into();
    l.launch(&profile, None, None, false).await.unwrap();

    assert!(
        branded_name(&r, &profile.id, "Bob").is_some(),
        "the renamed profile did not get a copy under its new name"
    );
    assert!(
        branded_name(&r, &profile.id, "Alice").is_none(),
        "the old name's copy is still on disk"
    );
    let _ = l.stop(&profile.id).await;
}

/// Branding is cosmetic: an engine with no bundle around it must still
/// launch, under the browser's own name.
#[tokio::test]
async fn an_engine_that_cannot_be_branded_still_launches() {
    let r = root("unbranded");
    let log = r.join("args.log");
    let binary = stub_engine(&r.join("src"), &log);
    pin(&r, &binary);

    let l = Launcher::new(&r);
    let profile = Profile::new("Plain".into()).unwrap();
    let launched = l.launch(&profile, None, None, false).await.unwrap();

    assert!(
        launched.engine.contains("hollow-engine"),
        "{}",
        launched.engine
    );
    assert!(
        !r.join("branded").exists(),
        "a bare engine produced a branded copy"
    );
    args_of(&log);
    let _ = l.stop(&profile.id).await;
}

/// A deleted profile's copy is a whole browser named after a profile that
/// no longer exists, so deleting the profile has to take it with it.
#[test]
fn deleting_a_profile_forgets_its_branded_copy() {
    let r = root("branded-forget");
    let l = Launcher::new(&r);
    let profile = Profile::new("Gone".into()).unwrap();
    let dir = r
        .join("branded")
        .join(profile.id.to_string())
        .join("Gone.app");
    std::fs::create_dir_all(&dir).unwrap();

    l.forget_branding(&profile.id);

    assert!(!r.join("branded").join(profile.id.to_string()).exists());
    // A client that retries a delete must not get an error for the second
    // one: there is simply nothing left to remove.
    l.forget_branding(&profile.id);
}

/// Every variant needs a machine-readable kind, because a front end that
/// has to string-match a message to tell "install an engine" from "fix your
/// proxy" is a front end that will get it wrong.
#[test]
fn every_error_has_a_stable_kind() {
    let cases = [
        (LaunchError::NoSuchProfile, "no_such_profile"),
        (LaunchError::NoVendoredEngine, "no_vendored_engine"),
        (LaunchError::NoHollowEngine, "no_hollow_engine"),
        (LaunchError::Proxy("x".into()), "proxy"),
        (LaunchError::ProxyRequired, "proxy_required"),
        (LaunchError::GeoMismatch("x".into()), "geo_mismatch"),
        (LaunchError::AlreadyRunning, "already_running"),
        (LaunchError::NoPort, "no_port"),
        (LaunchError::Spawn("x".into()), "spawn"),
    ];
    for (e, kind) in cases {
        let j = Launcher::error_json(&e);
        assert_eq!(j["error"], kind, "{e:?}");
        assert!(!j["message"].as_str().unwrap().is_empty());
    }
}

#[test]
fn hollow_profile_engine_refuses_cleanly_when_no_fork_is_installed() {
    let r = root("no-hollow-fork");
    // Even with a stock vendored engine pinned, an explicit `hollow` profile
    // refuses with `NoHollowEngine` rather than silently falling back to JS injection.
    let stock_dir = r.join("engines").join("146.0.7680.31");
    std::fs::create_dir_all(&stock_dir).unwrap();
    let bin = stock_dir.join("chrome");
    std::fs::write(&bin, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::write(r.join("engines").join("current"), "146.0.7680.31\n").unwrap();

    let l = Launcher::new(&r);
    let err = l
        .resolve_engine_for(hollow_core::ProfileEngine::Hollow, false)
        .unwrap_err();
    assert!(matches!(err, LaunchError::NoHollowEngine), "got {err:?}");
    assert_eq!(Launcher::error_json(&err)["error"], "no_hollow_engine");
}

#[test]
fn hollow_profile_engine_resolves_marked_fork_and_pins_native_kind() {
    let r = root("marked-hollow-fork");
    let fork_dir = r.join("engines").join("146.0.7680.31-hollow.1");
    std::fs::create_dir_all(&fork_dir).unwrap();
    let bin = fork_dir.join("chrome");
    std::fs::write(&bin, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::write(
        fork_dir.join(hollow_profile::HOLLOW_ENGINE_MARKER),
        r#"{"fork":"hollow.1","spec_schema":1,"chromium":"146.0.7680.31"}"#,
    )
    .unwrap();

    let l = Launcher::new(&r);
    let engine = l
        .resolve_engine_for(hollow_core::ProfileEngine::Hollow, false)
        .unwrap();
    assert_eq!(engine.kind, hollow_profile::EngineKind::Hollow);
    assert_eq!(
        hollow_gateway::OverrideMode::from_engine_kind(engine.kind),
        hollow_gateway::OverrideMode::Native
    );
}

#[test]
fn vendored_auto_prefers_unpinned_hollow_and_stock_forces_injected_fallback() {
    let r = root("phase4-auto-and-stock");
    let stock_dir = r.join("engines").join("154.0.8037.57");
    std::fs::create_dir_all(&stock_dir).unwrap();
    let stock_bin = stock_dir.join("chrome");
    std::fs::write(&stock_bin, "#!/bin/sh\n").unwrap();

    let hollow_dir = r.join("engines").join("146.0.7680.31-hollow.1");
    std::fs::create_dir_all(&hollow_dir).unwrap();
    let hollow_bin = hollow_dir.join("chrome");
    std::fs::write(&hollow_bin, "#!/bin/sh\n").unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for bin in [&stock_bin, &hollow_bin] {
            std::fs::set_permissions(bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    std::fs::write(
        hollow_dir.join(hollow_profile::HOLLOW_ENGINE_MARKER),
        r#"{"fork":"hollow.1","spec_schema":1,"chromium":"146.0.7680.31"}"#,
    )
    .unwrap();

    let l = Launcher::new(&r);

    // Unpinned + ProfileEngine::Vendored -> auto-uses installed Hollow fork natively.
    let auto_engine = l
        .resolve_engine_for(hollow_core::ProfileEngine::Vendored, true)
        .unwrap();
    assert_eq!(auto_engine.kind, hollow_profile::EngineKind::Hollow);
    assert_eq!(auto_engine.binary, hollow_bin);

    // Even when pinned globally to Hollow, ProfileEngine::Stock forces stock CDP engine.
    std::fs::write(
        r.join("engines").join("current"),
        "146.0.7680.31-hollow.1\n",
    )
    .unwrap();
    let stock_engine = l
        .resolve_engine_for(hollow_core::ProfileEngine::Stock, true)
        .unwrap();
    assert_eq!(stock_engine.kind, hollow_profile::EngineKind::Vendored);
    assert_eq!(stock_engine.binary, stock_bin);
    assert_eq!(
        hollow_gateway::OverrideMode::from_engine_kind(stock_engine.kind),
        hollow_gateway::OverrideMode::Injected
    );
}
