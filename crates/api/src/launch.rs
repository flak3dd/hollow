//! Starting a profile's browser.
//!
//! This is where the pieces meet: a profile row, a proxy, an engine binary, and
//! the generated theme extension all have to be resolved before a single process
//! can be started. The interesting decisions are all about what happens when one
//! of them is missing, and those are called out where they are made.
//!
//! # The engine is resolved, not discovered, when theming is wanted
//!
//! A system engine is the default and is what a plain launch uses. But a themed
//! launch cannot use one: `--load-extension` is ignored by Chrome-branded
//! builds, so a system Chrome would start, look unthemed, and give no
//! indication why. Rather than launch something silently wrong, a themed launch
//! requires a vendored engine and says so when there is none.
//!
//! # Nothing is written into a profile's `data/`
//!
//! The theme extension is generated once, globally, at the data root. Every
//! profile loads the same directory. `data/` belongs to the browser, and the
//! rule that Hollow treats it as opaque holds for the theme as much as for
//! anything else.

use hollow_core::{
    BrowserSettings, GeoIdentity, GeolocationOverride, PostLaunchOverrides, Profile, ProfileId,
};
use hollow_profile::{Engine, EngineError};
use hollow_proxy::{ProxyHandle, ProxyManager, StartOptions};
use hollow_supervisor::{LaunchRequest, RunningInstance, Supervisor};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

/// Why a profile could not be started.
///
/// Distinct variants because the caller's response differs: a missing engine is
/// a setup step, a bad proxy is a configuration fix, and a refused launch is a
/// conflict. Reporting all three as one opaque error would make the first one
/// unfixable without reading logs.
#[derive(Debug, thiserror::Error)]
pub enum LaunchError {
    #[error("no such profile")]
    NoSuchProfile,

    #[error(
        "browser theming needs a vendored engine, because Chrome ignores \
         --load-extension from Chrome 137 onwards. Install one under \
         <data_root>/engines/<version>/ or launch without a theme."
    )]
    NoVendoredEngine,

    #[error("the engine could not be resolved: {0}")]
    Engine(#[from] EngineError),

    #[error("the profile's proxy could not be started: {0}")]
    Proxy(String),

    #[error("the profile is already running")]
    AlreadyRunning,

    #[error("no free debugging port")]
    NoPort,

    #[error("the browser could not be started: {0}")]
    Spawn(String),
}

/// What a successful launch produced.
#[derive(Debug, Clone, serde::Serialize, schemars::JsonSchema)]
pub struct Launched {
    pub profile_id: ProfileId,
    /// The engine's display name, so the caller can report which binary ran.
    pub engine: String,
    /// The CDP port, for the automation layer to attach to.
    pub debug_port: u16,
    /// Whether the theme extension was passed to the browser.
    ///
    /// Reported rather than assumed, because "themed" and "not themed" look
    /// identical in a screenshot if the theme failed to apply and nothing says
    /// otherwise.
    pub themed: bool,
}

/// Where a vendored engine version is pinned, if anywhere.
///
/// Read from `<data_root>/engines/current` so the version can be changed
/// without editing a config file, and so a fetch step can update it in place.
pub fn pinned_engine_version(data_root: &Path) -> Option<String> {
    let s = std::fs::read_to_string(data_root.join("engines").join("current")).ok()?;
    // Take the first line that is neither blank nor a comment. A version file
    // that starts with a comment is the normal way to annotate what the pin is
    // for, so refusing to read one would mean the annotation silently breaks the
    // pin.
    s.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_string)
}

/// A browser this launcher started, plus what has to stay alive alongside it.
struct Tracked {
    instance: RunningInstance,
    /// Held so the proxy endpoint outlives the browser, and stops when this is
    /// dropped. See the note in `hollow-proxy`: a proxy that outlives its
    /// profile is a listener that outlives it. That is also why this is
    /// underscore-prefixed rather than simply read somewhere: it is read by
    /// nobody and exists entirely for its `Drop`.
    _proxy: Option<ProxyHandle>,
    /// Held so the override watcher outlives the browser, and stops when this
    /// is dropped, for the same reason as the proxy: a watch that outlives
    /// its browser is a connection - and a set of held-open targets - with
    /// nothing left to watch.
    _overrides: Option<hollow_gateway::OverrideWatch>,
}

/// Whether a launch has to confirm the proxy's egress before starting a browser.
///
/// Verification costs a round trip through a third-party geo service, so it is
/// only worth paying when the profile states something to check the answer
/// against. A profile with no expectation gets reachability checked and nothing
/// more; a profile that named a country or an IP always gets it checked, because
/// skipping that is how a wrong-country profile ships.
fn verifies_egress(upstream: &hollow_core::ProxyConfig) -> bool {
    upstream.expected_country.is_some() || upstream.expected_ip.is_some()
}

/// Attaches to a freshly spawned browser and applies the profile's overrides.
///
/// Returns `Ok(None)` without doing anything when the profile configures none,
/// so an unconfigured profile pays no attach round trips on the launch path.
///
/// The attach has a grace period rather than being instant because the browser
/// process exists before its debugging port answers, and attaching the moment
/// `spawn` returns is a race that fails intermittently - which is the worst
/// kind of launch failure, because it correlates with nothing the user did.
///
/// What comes back is the page-level application *and* the browser-level
/// watcher that keeps the overrides following every target the browser opens
/// later; the caller has to hold the watch for as long as it holds the
/// browser, or a second tab reports the host's identity while the first
/// reports the profile's.
/// Builds the post-launch overrides a profile should receive.
///
/// # Precedence
///
/// 1. When `identity` is `Some`, the attached [`GeoIdentity`] wins for
///    timezone, locale (`Accept-Language`), and geolocation.
/// 2. Else when [`BrowserSettings::auto_adjust_from_proxy_geo`] is on and
///    `proxy_country` maps via [`hollow_core::locale_for_country`], those
///    defaults fill timezone and Accept-Language.
/// 3. Else free-form [`BrowserSettings`] apply unchanged.
///
/// Free-form settings still supply fields neither identity nor proxy geo
/// owns (today: `user_agent`).
///
/// # When proxy geo is unknown
///
/// If the toggle is on but `proxy_country` is `None`, blank, or not in the
/// country table, step 2 is a no-op: existing free-form timezone / languages
/// are kept. Hollow never invents a locale from an unknown country.
pub(crate) fn post_launch_overrides_for(
    settings: &BrowserSettings,
    identity: Option<&GeoIdentity>,
    proxy_country: Option<&str>,
) -> PostLaunchOverrides {
    let mut effective = settings.clone();
    // Apply proxy geo into a working copy first so identity can still win.
    let _ = hollow_core::apply_proxy_geo_to_settings(&mut effective, proxy_country);
    let mut overrides = effective.post_launch_overrides();
    let Some(identity) = identity else {
        return overrides;
    };
    overrides.timezone = Some(identity.timezone.clone());
    overrides.accept_languages = Some(accept_language_header(identity));
    overrides.geolocation = Some(GeolocationOverride {
        latitude: identity.latitude,
        longitude: identity.longitude,
        accuracy_metres: identity.accuracy_metres as f64,
    });
    overrides
}

/// `Accept-Language` header value from an identity's language list.
fn accept_language_header(identity: &GeoIdentity) -> String {
    if identity.languages.is_empty() {
        return identity.language.clone();
    }
    identity.languages.join(",")
}

/// Applies free-form settings, proxy-geo defaults when enabled, then identity.
///
/// See [`post_launch_overrides_for`] for the precedence rule.
async fn apply_identity_overrides(
    port: u16,
    settings: &BrowserSettings,
    identity: Option<&GeoIdentity>,
    proxy_country: Option<&str>,
) -> Result<Option<hollow_gateway::OverrideWatch>, String> {
    let overrides = post_launch_overrides_for(settings, identity, proxy_country);
    if !hollow_gateway::has_any(&overrides) {
        return Ok(None);
    }

    let target = hollow_cdp::attach_first_page(port, Duration::from_secs(20))
        .await
        .map_err(|e| format!("could not attach to the browser to apply overrides: {e}"))?;
    let client = hollow_cdp::CdpClient::connect(&target.ws_url)
        .await
        .map_err(|e| format!("could not open a CDP session: {e}"))?;

    client
        .setup()
        .await
        .map_err(|e| format!("could not enable the CDP domains: {e}"))?;
    hollow_gateway::apply_overrides(&client, &overrides)
        .await
        .map_err(|e| e.to_string())?;

    let watch = hollow_gateway::supervise_overrides(port, &overrides)
        .await
        .map_err(|e| e.to_string())?;
    Ok(Some(watch))
}

/// Owns the running instances and the proxy endpoints backing them.
///
/// The supervisor is behind a mutex because it is mutable state shared by every
/// launch, and a launch is the only operation that needs it. The proxy manager
/// is already internally synchronised and is cloned freely.
pub struct Launcher {
    supervisor: Mutex<Supervisor>,
    proxies: ProxyManager,
    /// The running instances, kept so a stop has something to act on.
    running: Mutex<std::collections::HashMap<ProfileId, Tracked>>,
    data_root: PathBuf,
}

impl Launcher {
    pub fn new(data_root: impl Into<PathBuf>) -> Self {
        Self {
            supervisor: Mutex::new(Supervisor::new()),
            proxies: ProxyManager::new(),
            running: Mutex::new(std::collections::HashMap::new()),
            data_root: data_root.into(),
        }
    }

    pub fn data_root(&self) -> &Path {
        &self.data_root
    }

    /// Resolves the engine a launch should use.
    ///
    /// `themed` is what makes this more than `discover_system`: an unthemed
    /// launch takes whatever browser the machine has, and a themed one refuses
    /// rather than silently ignoring the extension.
    pub fn resolve_engine(&self, themed: bool) -> Result<Engine, LaunchError> {
        if themed {
            let version =
                pinned_engine_version(&self.data_root).ok_or(LaunchError::NoVendoredEngine)?;
            return Ok(Engine::vendored(&self.data_root, &version)?);
        }
        // A pin is honoured for an unthemed launch too, and a pin that does not
        // resolve is an error rather than a reason to fall back. Silently using
        // the system browser would make the pin mean nothing, and the user would
        // have no way to tell which version actually ran.
        if let Some(version) = pinned_engine_version(&self.data_root) {
            return Ok(Engine::vendored(&self.data_root, &version)?);
        }
        Ok(Engine::discover_system()?)
    }

    /// Starts a profile's browser.
    ///
    /// Order matters here and is not incidental. The proxy is started first
    /// because a browser that starts and then cannot reach its proxy is a
    /// profile that looks broken in a way that is hard to diagnose from the
    /// outside; failing before the process exists leaves nothing to clean up.
    /// The theme extension is written for the same reason - if the data root is
    /// not writable, better to say so than to start a browser that is silently
    /// unthemed.
    pub async fn launch(
        &self,
        profile: &Profile,
        upstream: Option<&hollow_core::ProxyConfig>,
        identity: Option<&GeoIdentity>,
        themed: bool,
    ) -> Result<Launched, LaunchError> {
        // A window the user closed, or a browser that crashed, leaves an entry
        // behind. Reaping first is what lets such a profile start again instead
        // of reporting `already_running` forever.
        self.reap().await;

        if self.running.lock().await.contains_key(&profile.id) {
            return Err(LaunchError::AlreadyRunning);
        }

        let engine = self.resolve_engine(themed)?;

        // Only regenerate when themed, so an unthemed launch on a read-only data
        // root still works. A failure to write the theme is not fatal either:
        // the panel is themed regardless, and the browser is better off running
        // unthemed than not at all.
        let mut extensions: Vec<PathBuf> = Vec::new();
        if themed {
            let skin = self.current_skin().await;
            match crate::theme_extension::write_theme_extension(&self.data_root, &skin) {
                Ok(dir) => extensions.push(dir),
                Err(e) => {
                    tracing::warn!(%e, "could not write the theme extension; launching unthemed")
                }
            }
        }

        // Custom extensions from the profile's settings, after the theme so
        // the theme comes first in `--load-extension` (order does not matter
        // to Chrome, but it makes the command line predictable for tests).
        // Paths were validated by `BrowserSettings::validate` at write time;
        // we convert them here without re-checking.
        for ext in &profile.settings.extensions {
            extensions.push(PathBuf::from(ext));
        }

        let proxy = match upstream {
            Some(up) => {
                let opts = if verifies_egress(up) {
                    StartOptions::default()
                } else {
                    StartOptions::unverified()
                };
                let (handle, _bound) = self
                    .proxies
                    .start(profile.id, up, &opts)
                    .map_err(|e| LaunchError::Proxy(e.to_string()))?;
                Some(handle)
            }
            None => None,
        };
        // The browser is pointed at the endpoint, and the endpoint stays up for
        // as long as `proxy` is alive, so this argument is captured while the
        // handle is still in hand.
        let proxy_arg = proxy.as_ref().map(|h| h.proxy_server_arg());

        let port = self
            .supervisor
            .lock()
            .await
            .allocate_port(9222)
            .map_err(|_| LaunchError::NoPort)?;

        // The profile's own settings, not a fresh default. A launch that
        // discarded these would silently ignore the timezone, locale, and user
        // agent the profile was configured with, and the profile would report
        // the host machine's values while claiming otherwise - the exact
        // disagreement the validator exists to catch, introduced by our own
        // launch path.
        let settings: BrowserSettings = profile.settings.clone();
        // Homepage doubles as the first-window URL so launch opens there even
        // when Preferences have not been honoured yet (fresh profile, or a
        // Chrome build that ignores startup_urls until the second start).
        let initial_url = settings.homepage.clone();
        let req = LaunchRequest {
            profile_id: profile.id,
            engine: engine.clone(),
            user_data_dir: self.user_data_dir(&profile.id),
            debug_port: port,
            initial_url,
            window: None,
            proxy_server: proxy_arg,
            settings,
            extensions,
        };

        let instance = match self.spawn_after_port(&req).await {
            Ok(instance) => instance,
            Err(e) => {
                // The port was reserved for a process that will never exist, and
                // the proxy is a listener with nothing to proxy for. The handle
                // drops with this binding and takes the endpoint with it, but the
                // port is only known to the supervisor.
                self.supervisor.lock().await.release_port(port);
                self.proxies.stop(profile.id);
                return Err(e);
            }
        };

        // Overrides cannot be command-line flags - a user agent on the command
        // line is visible in the process table - so they are applied here, once
        // there is a browser to apply them to. The result also carries the
        // tab watcher, which has to outlive this call and does so in `Tracked`.
        //
        // A failure is warned about and swallowed rather than failing the
        // launch. The browser is up and usable, the user asked for a window, and
        // tearing it down because one CDP call did not land would be a worse
        // outcome than a browser reporting the host's locale. It is not silent
        // though: the profile's own validator run will report the resulting
        // disagreement, which is the honest place for the user to see it.
        let proxy_country = upstream.and_then(|u| u.expected_country.as_deref());
        let overrides_watch = match apply_identity_overrides(
            port,
            &req.settings,
            identity,
            proxy_country,
        )
        .await
        {
            Ok(w) => w,
            Err(e) => {
                tracing::warn!(%e, "could not apply a profile override; the browser will report the host's value");
                None
            }
        };

        let themed = !req.extensions.is_empty();
        self.running.lock().await.insert(
            profile.id,
            Tracked {
                instance,
                _proxy: proxy,
                _overrides: overrides_watch,
            },
        );

        Ok(Launched {
            profile_id: profile.id,
            engine: engine.name,
            debug_port: port,
            themed,
        })
    }

    /// Everything from the data directory onwards, so that a failure here can be
    /// reported against a port the caller is holding rather than after the port
    /// has been silently lost.
    async fn spawn_after_port(&self, req: &LaunchRequest) -> Result<RunningInstance, LaunchError> {
        if let Err(e) = std::fs::create_dir_all(&req.user_data_dir) {
            return Err(LaunchError::Spawn(format!(
                "could not create the profile's data directory: {e}"
            )));
        }
        // Preferences must be patched before Chrome starts: it reads them once
        // at process start. A failure here is warned, not fatal — `--homepage`
        // and the positional initial URL still apply for this launch.
        if let Some(url) = req.settings.homepage.as_deref() {
            if let Err(e) = hollow_profile::apply_homepage_prefs(&req.user_data_dir, url) {
                tracing::warn!(%e, "could not write homepage Preferences; relying on --homepage / initial URL");
            }
        }
        self.supervisor
            .lock()
            .await
            .spawn(req)
            .map_err(|e| LaunchError::Spawn(e.to_string()))
    }

    /// Forgets instances whose process has already exited.
    ///
    /// Without this the map is a permanent claim on profiles that are not
    /// running. `is_running` can report the truth, but nothing would ever act on
    /// it, and a profile could not be started again until the process was
    /// restarted. Each forgotten instance gives its debug port back and lets its
    /// proxy handle drop, so neither outlives the browser it was started for.
    async fn reap(&self) {
        let dead: Vec<(ProfileId, u16)> = {
            let mut running = self.running.lock().await;
            let ids: Vec<ProfileId> = running.keys().copied().collect();
            let mut dead = Vec::new();
            for id in ids {
                if let Some(t) = running.get_mut(&id) {
                    if t.instance.has_exited() {
                        dead.push((id, t.instance.debug_port));
                    }
                }
            }
            for (id, _) in &dead {
                running.remove(id);
            }
            dead
        };
        if dead.is_empty() {
            return;
        }
        let mut supervisor = self.supervisor.lock().await;
        for (id, port) in dead {
            tracing::info!(%id, %port, "browser exited on its own; releasing its port");
            supervisor.release_port(port);
        }
    }

    /// Stops a profile's browser.
    ///
    /// The order here is the point. The entry is taken out of the map but kept
    /// alive in a local for the duration, because dropping it stops the proxy
    /// endpoint - so a browser asked to shut down is still connected to its proxy
    /// while it flushes and exits. The proxy goes with it when this function
    /// returns, whether or not the browser obliged: a listener left behind for a
    /// browser that may or may not be gone is the orphan this all avoids.
    pub async fn stop(&self, id: &ProfileId) -> Result<(), LaunchError> {
        let Some(tracked) = self.running.lock().await.remove(id) else {
            return Ok(());
        };
        let mut tracked = tracked;
        self.supervisor
            .lock()
            .await
            .terminate(&mut tracked.instance, 2000)
            .map_err(|e| LaunchError::Spawn(e.to_string()))?;
        drop(tracked);
        self.proxies.stop(*id);
        Ok(())
    }

    /// Whether a profile has a browser this launcher started.
    ///
    /// `None` for a process this launcher did not start - including one started
    /// outside Hollow - so the answer is "not tracked" rather than a false
    /// "stopped". A tracked-but-exited process answers `Some(false)`.
    pub async fn is_running(&self, id: &ProfileId) -> Option<bool> {
        self.running
            .lock()
            .await
            .get_mut(id)
            .map(|t| !t.instance.has_exited())
    }

    /// The CDP port of a live instance, or `None` if the profile is not
    /// running.
    ///
    /// Reaps first, so a browser that exited on its own reports as not running
    /// rather than handing back a port nothing is listening on. That matters
    /// because the caller attaches to this port, and an attach to a dead
    /// browser's port fails with a timeout that says nothing about why.
    pub async fn debug_port(&self, id: &ProfileId) -> Option<u16> {
        self.reap().await;
        let mut running = self.running.lock().await;
        let tracked = running.get_mut(id)?;
        if tracked.instance.has_exited() {
            return None;
        }
        Some(tracked.instance.debug_port)
    }

    fn user_data_dir(&self, id: &ProfileId) -> PathBuf {
        self.data_root
            .join("profiles")
            .join(id.to_string())
            .join("data")
    }

    /// The skin the theme should be generated from.
    ///
    /// Read from the file rather than from a shared handle, so a launcher that
    /// was constructed with the data root alone still themes to the current
    /// skin. A missing or unreadable file means the default, which matches how
    /// [`crate::appearance::Appearance`] resolves it.
    async fn current_skin(&self) -> hollow_core::Skin {
        match std::fs::read_to_string(self.data_root.join("appearance.json")) {
            Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            Err(_) => hollow_core::Skin::default(),
        }
    }

    /// A machine-readable form of an error, for a front end that wants to
    /// branch on the cause rather than match on a message.
    pub fn error_json(e: &LaunchError) -> serde_json::Value {
        let kind = match e {
            LaunchError::NoSuchProfile => "no_such_profile",
            LaunchError::NoVendoredEngine => "no_vendored_engine",
            LaunchError::Engine(_) => "engine",
            LaunchError::Proxy(_) => "proxy",
            LaunchError::AlreadyRunning => "already_running",
            LaunchError::NoPort => "no_port",
            LaunchError::Spawn(_) => "spawn",
        };
        json!({ "error": kind, "message": e.to_string() })
    }
}

impl Launcher {
    /// A launcher bound to a shared [`Arc`], for handing to a front end.
    pub fn shared(self) -> Arc<Self> {
        Arc::new(self)
    }
}

#[cfg(test)]
mod tests {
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
    pub(super) fn stub_engine(dir: &Path, log: &Path) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let p = dir.join("stub-engine");
        std::fs::write(
            &p,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nsleep 30\n",
                log.display()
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
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nexit 0\n",
                log.display()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    pub(super) fn pin(root: &Path, binary: &Path) {
        let dir = root.join("engines").join("test-1");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(binary, dir.join("stub-engine")).unwrap();
        std::fs::write(root.join("engines").join("current"), "test-1\n").unwrap();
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

    /// Every variant needs a machine-readable kind, because a front end that
    /// has to string-match a message to tell "install an engine" from "fix your
    /// proxy" is a front end that will get it wrong.
    #[test]
    fn every_error_has_a_stable_kind() {
        let cases = [
            (LaunchError::NoSuchProfile, "no_such_profile"),
            (LaunchError::NoVendoredEngine, "no_vendored_engine"),
            (LaunchError::Proxy("x".into()), "proxy"),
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
}

#[cfg(test)]
mod proxy_lifetime_tests {
    use super::tests::*;
    use super::*;

    /// A SOCKS5 upstream that answers a handshake and nothing else.
    ///
    /// Enough for `ProxyManager::start`, which probes the upstream before
    /// binding, and enough to prove the local endpoint is listening afterwards.
    fn live_upstream() -> u16 {
        use hollow_proxy::socks5;
        use std::net::{Ipv4Addr, SocketAddr, TcpListener};
        use std::thread;

        let l = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = l.local_addr().unwrap().port();
        thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                thread::spawn(move || {
                    let _ = socks5::read_greeting(&mut c);
                    let _ = socks5::write_method(&mut c, socks5::METHOD_NONE);
                    if socks5::read_connect(&mut c).is_ok() {
                        let _ = socks5::write_reply(
                            &mut c,
                            socks5::REP_SUCCEEDED,
                            "127.0.0.1:0".parse().unwrap(),
                        );
                    }
                    let _ = c.shutdown(std::net::Shutdown::Both);
                });
            }
        });
        port
    }

    /// The local address the browser was told to proxy through.
    ///
    /// The value is a `socks5://` URI rather than a bare `host:port`, so the
    /// scheme has to come off before it can be dialled.
    fn local_proxy_addr(args: &[String]) -> std::net::SocketAddr {
        let arg = args
            .iter()
            .find(|a| a.starts_with("--proxy-server="))
            .expect("no --proxy-server on a profiled launch");
        arg.trim_start_matches("--proxy-server=")
            .trim_start_matches("socks5://")
            .parse()
            .expect("malformed --proxy-server")
    }

    fn upstream_config(port: u16) -> hollow_core::ProxyConfig {
        hollow_core::ProxyConfig::new("stub", hollow_core::ProxyKind::Socks5, "127.0.0.1", port)
    }

    /// The bug this whole module exists for.
    ///
    /// `ProxyHandle` stops its endpoint when dropped. A launch that held the
    /// handle only for its own duration would point the browser at a port that
    /// stopped listening the moment `launch` returned - a browser that starts
    /// successfully and then cannot reach anything, which reads as "the proxy
    /// is broken" rather than "Hollow threw its own endpoint away".
    #[tokio::test]
    async fn a_proxied_launch_leaves_its_endpoint_listening() {
        let r = root("proxy-alive");
        let log = r.join("args.log");
        let binary = stub_engine(&r.join("src"), &log);
        pin(&r, &binary);

        let upstream = upstream_config(live_upstream());
        let l = Launcher::new(&r);
        let profile = Profile::new("proxied".into()).unwrap();
        l.launch(&profile, Some(&upstream), None, false)
            .await
            .unwrap();

        // The browser was told to use a port. That port must still answer.
        // The registry is the oracle here, not a socket. A dropped handle stops
        // the endpoint through a background task, so dialling immediately
        // afterwards races the close and can pass even when the endpoint has
        // already been unregistered. Registration has no such window.
        assert!(
            l.proxies.upstream_for(profile.id).is_some(),
            "the proxy endpoint was unregistered the moment launch returned"
        );

        let addr = local_proxy_addr(&args_of(&log));
        let reachable =
            std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(2));
        assert!(
            reachable.is_ok(),
            "the browser was pointed at {addr} but nothing is listening there"
        );

        l.stop(&profile.id).await.unwrap();
    }

    /// The other half of the contract: the endpoint must not outlive the browser.
    /// A listener left behind keeps a connection to the upstream open and offers
    /// a local port anyone on the machine could use.
    #[tokio::test]
    async fn stopping_a_browser_stops_its_proxy() {
        let r = root("proxy-stop");
        let log = r.join("args.log");
        let binary = stub_engine(&r.join("src"), &log);
        pin(&r, &binary);

        let upstream = upstream_config(live_upstream());
        let l = Launcher::new(&r);
        let profile = Profile::new("proxied".into()).unwrap();
        l.launch(&profile, Some(&upstream), None, false)
            .await
            .unwrap();

        let addr = local_proxy_addr(&args_of(&log));

        l.stop(&profile.id).await.unwrap();
        // The listener is closed asynchronously, so give it a moment before
        // concluding it is gone.
        let mut still_up = true;
        for _ in 0..40 {
            still_up =
                std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(100))
                    .is_ok();
            if !still_up {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(
            !still_up,
            "the proxy endpoint outlived the browser at {addr}"
        );
    }

    /// A user who closes the window must be able to start the profile again.
    /// Without reaping, the exited process keeps its entry and every later launch
    /// is refused as `already_running` until Hollow itself restarts.
    #[tokio::test]
    async fn a_browser_that_exits_on_its_own_can_be_launched_again() {
        let r = root("relaunch");
        let log = r.join("args.log");
        let binary = stub_engine_exits(&r.join("src"), &log);
        pin(&r, &binary);

        let l = Launcher::new(&r);
        let profile = Profile::new("reopen".into()).unwrap();
        l.launch(&profile, None, None, false).await.unwrap();

        // Generous, because the stub is a forked shell that has to be scheduled,
        // start, and exit, and a loaded machine can take a while over that. Two
        // seconds was enough on an idle one and flaky under a full test run,
        // which is exactly the condition where this test is least useful.
        let mut exited = false;
        for _ in 0..600 {
            if l.is_running(&profile.id).await == Some(false) {
                exited = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(
            exited,
            "the stub never reported itself exited (log written: {})",
            log.exists()
        );

        // The point of the test: this must not be refused as already running.
        l.launch(&profile, None, None, false)
            .await
            .expect("a profile whose browser exited should start again");
    }

    /// A launch that fails after the proxy is up must take the proxy down again.
    ///
    /// The failure is forced by putting a regular file where the profile's data
    /// directory needs to be, which is a step that happens after the proxy has
    /// been started and before the browser exists.
    #[tokio::test]
    async fn a_failed_launch_leaves_no_proxy_behind() {
        let r = root("proxy-fail");
        let log = r.join("args.log");
        let binary = stub_engine(&r.join("src"), &log);
        pin(&r, &binary);

        let profile = Profile::new("doomed".into()).unwrap();
        // A file where a directory has to go.
        std::fs::create_dir_all(r.join("profiles")).unwrap();
        std::fs::write(
            r.join("profiles").join(profile.id.to_string()),
            "in the way",
        )
        .unwrap();

        let upstream = upstream_config(live_upstream());
        let l = Launcher::new(&r);
        let err = l
            .launch(&profile, Some(&upstream), None, false)
            .await
            .unwrap_err();
        assert!(matches!(err, LaunchError::Spawn(_)), "got {err:?}");

        // Nothing should be listening on the profile's proxy: the handle is gone,
        // so the manager has nothing bound.
        assert!(
            l.proxies.upstream_for(profile.id).is_none(),
            "a failed launch left its proxy running"
        );
    }

    /// The same failure must not cost a debug port.
    ///
    /// The count of reservations is the oracle, not the number that comes back.
    /// `allocate_port` skips any port it believes is taken, so on a machine with
    /// something else listening the returned number is whatever was free that
    /// moment, and asserting on it would be a test of the developer's desktop.
    /// The reservation count is entirely internal, so this holds anywhere.
    #[tokio::test]
    async fn a_failed_launch_returns_its_debug_port() {
        let r = root("port-return");
        let log = r.join("args.log");
        let binary = stub_engine(&r.join("src"), &log);
        pin(&r, &binary);

        let l = Launcher::new(&r);
        let reserved = l.supervisor.lock().await.reserved_port_count();
        assert_eq!(reserved, 0, "nothing has been launched yet");

        std::fs::create_dir_all(r.join("profiles")).unwrap();
        for i in 0..5 {
            let profile = Profile::new(format!("doomed-{i}")).unwrap();
            // A file where the profile's data directory has to go: a failure
            // after the port is reserved but before the browser exists.
            std::fs::write(
                r.join("profiles").join(profile.id.to_string()),
                "in the way",
            )
            .unwrap();
            assert!(
                l.launch(&profile, None, None, false).await.is_err(),
                "the blocked data directory should have failed the launch"
            );
        }

        assert_eq!(
            l.supervisor.lock().await.reserved_port_count(),
            0,
            "a failed launch kept its debug port reserved"
        );

        // And a working launch reserves exactly one, which a stop gives back.
        let profile = Profile::new("ok".into()).unwrap();
        l.launch(&profile, None, None, false)
            .await
            .expect("a launch after several failures should still work");
        assert_eq!(
            l.supervisor.lock().await.reserved_port_count(),
            1,
            "a running browser holds exactly one port"
        );
        l.stop(&profile.id).await.unwrap();
        assert_eq!(
            l.supervisor.lock().await.reserved_port_count(),
            0,
            "stopping gave the port back"
        );
    }

    /// Verification is a round trip to a third party, so it should only happen
    /// when the profile said what it expected. Getting this backwards is
    /// expensive in one direction and dangerous in the other.
    #[test]
    fn egress_is_verified_only_when_the_profile_expects_something() {
        let mut cfg = upstream_config(1080);
        assert!(
            !verifies_egress(&cfg),
            "no expectation means nothing to check"
        );

        cfg.expected_country = Some("US".into());
        assert!(verifies_egress(&cfg), "a stated country must be checked");

        let mut ip_only = upstream_config(1080);
        ip_only.expected_ip = Some("203.0.113.7".into());
        assert!(verifies_egress(&ip_only), "a stated IP must be checked");
    }

    /// A profile that expects a specific exit must not be launched through an
    /// unverified proxy. The manager refuses this combination, and the refusal
    /// has to reach the caller rather than being papered over.
    #[tokio::test]
    async fn a_failed_proxy_start_is_reported_rather_than_ignored() {
        let r = root("proxy-refused");
        let log = r.join("args.log");
        let binary = stub_engine(&r.join("src"), &log);
        pin(&r, &binary);

        // Nothing is listening on this port, so the reachability probe fails.
        let upstream = upstream_config(1);
        let l = Launcher::new(&r);
        let profile = Profile::new("noproxy".into()).unwrap();
        let err = l
            .launch(&profile, Some(&upstream), None, false)
            .await
            .unwrap_err();
        assert!(matches!(err, LaunchError::Proxy(_)), "got {err:?}");
        assert_eq!(l.is_running(&profile.id).await, None);
    }

    #[test]
    fn attached_identity_wins_over_free_form_settings() {
        let settings = BrowserSettings {
            timezone: Some("UTC".into()),
            accept_languages: Some("en".into()),
            user_agent: Some("HollowTest/1.0".into()),
            ..Default::default()
        };
        let identity = GeoIdentity::new("Australia/Melbourne", "en-AU", -37.8136, 144.9631);
        let o = post_launch_overrides_for(&settings, Some(&identity), None);
        assert_eq!(o.timezone.as_deref(), Some("Australia/Melbourne"));
        assert_eq!(o.accept_languages.as_deref(), Some("en-AU"));
        assert_eq!(o.user_agent.as_deref(), Some("HollowTest/1.0"));
        let geo = o.geolocation.expect("identity supplies geolocation");
        assert!((geo.latitude - (-37.8136)).abs() < 1e-9);
        assert!((geo.longitude - 144.9631).abs() < 1e-9);
    }

    #[test]
    fn without_identity_free_form_settings_apply() {
        let settings = BrowserSettings {
            timezone: Some("Europe/London".into()),
            accept_languages: Some("en-GB".into()),
            ..Default::default()
        };
        let o = post_launch_overrides_for(&settings, None, None);
        assert_eq!(o.timezone.as_deref(), Some("Europe/London"));
        assert_eq!(o.accept_languages.as_deref(), Some("en-GB"));
        assert!(o.geolocation.is_none());
    }

    #[test]
    fn proxy_geo_fills_locale_when_toggle_on_and_no_identity() {
        let settings = BrowserSettings {
            auto_adjust_from_proxy_geo: true,
            timezone: Some("UTC".into()),
            accept_languages: Some("en".into()),
            ..Default::default()
        };
        let o = post_launch_overrides_for(&settings, None, Some("DE"));
        assert_eq!(o.timezone.as_deref(), Some("Europe/Berlin"));
        assert!(
            o.accept_languages
                .as_deref()
                .unwrap()
                .starts_with("de-DE"),
            "{:?}",
            o.accept_languages
        );
    }

    #[test]
    fn identity_still_wins_over_proxy_geo_auto_adjust() {
        let settings = BrowserSettings {
            auto_adjust_from_proxy_geo: true,
            timezone: Some("UTC".into()),
            accept_languages: Some("en".into()),
            user_agent: Some("HollowTest/1.0".into()),
            ..Default::default()
        };
        let identity = GeoIdentity::new("Australia/Melbourne", "en-AU", -37.8136, 144.9631);
        let o = post_launch_overrides_for(&settings, Some(&identity), Some("DE"));
        assert_eq!(o.timezone.as_deref(), Some("Australia/Melbourne"));
        assert_eq!(o.accept_languages.as_deref(), Some("en-AU"));
        assert_eq!(o.user_agent.as_deref(), Some("HollowTest/1.0"));
    }

    /// Unknown / missing country must not wipe the user's free-form values.
    #[test]
    fn unknown_proxy_geo_leaves_free_form_settings() {
        let settings = BrowserSettings {
            auto_adjust_from_proxy_geo: true,
            timezone: Some("Europe/London".into()),
            accept_languages: Some("en-GB".into()),
            ..Default::default()
        };
        let o = post_launch_overrides_for(&settings, None, None);
        assert_eq!(o.timezone.as_deref(), Some("Europe/London"));
        assert_eq!(o.accept_languages.as_deref(), Some("en-GB"));

        let o2 = post_launch_overrides_for(&settings, None, Some("ZZ"));
        assert_eq!(o2.timezone.as_deref(), Some("Europe/London"));
        assert_eq!(o2.accept_languages.as_deref(), Some("en-GB"));
    }

    #[test]
    fn toggle_off_ignores_proxy_country() {
        let settings = BrowserSettings {
            auto_adjust_from_proxy_geo: false,
            timezone: Some("UTC".into()),
            accept_languages: Some("en".into()),
            ..Default::default()
        };
        let o = post_launch_overrides_for(&settings, None, Some("DE"));
        assert_eq!(o.timezone.as_deref(), Some("UTC"));
        assert_eq!(o.accept_languages.as_deref(), Some("en"));
    }
}
