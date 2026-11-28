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

use hollow_core::{BrowserSettings, GeoIdentity, PostLaunchOverrides, Profile, ProfileId};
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

    #[error(
        "profile is currently running in another Hollow process (pid {0}); stop it there first"
    )]
    ForeignLease(u32),

    #[error(
        "this profile requires a proxy before launching; attach a proxy or \
         explicitly allow direct access"
    )]
    ProxyRequired,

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
    /// Verified proxy egress IP observed at launch, when a proxy with egress
    /// verification is attached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub egress_ip: Option<String>,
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
    /// The operating system token this profile is expected to report (`macos`,
    /// `windows`, `linux`, `android`, `ios`), derived from its effective
    /// overrides or attached [`GeoIdentity`].
    expected_os: String,
    /// Whether this profile was launched in headless mode.
    headless_expected: bool,
    /// Which proxy (if any) was bound into Chrome's `--proxy-server` flag at
    /// launch time.
    applied_proxy_id: Option<hollow_core::ProxyId>,
    /// Held so the proxy endpoint outlives the browser, and stops when this is
    /// dropped. See the note in `hollow-proxy`: a proxy that outlives its
    /// profile is a listener that outlives it. That is also why this is
    /// underscore-prefixed rather than simply read somewhere: it is read by
    /// nobody and exists entirely for its `Drop`.
    _proxy: Option<ProxyHandle>,
    /// Held so the override watcher outlives the browser and stops when this is
    /// dropped.
    _watch: Option<hollow_gateway::OverrideWatch>,
    /// Exclusive OS `flock` lease preventing concurrent launches across
    /// `hollow-api` and `hollow-mcp` processes.
    _lease: hollow_supervisor::CrossProcessLease,
    /// CDP attach budget for this instance (freshly branded copies need extra
    /// time for first-launch macOS code-signature verification).
    attach_timeout: Duration,
}

/// RAII guard serializing per-profile `Starting` / `Stopping` transitions
/// within a single `Launcher` before `running` has an entry.
struct TransitionGuard<'a> {
    set: &'a std::sync::Mutex<std::collections::HashSet<ProfileId>>,
    id: ProfileId,
}

impl<'a> TransitionGuard<'a> {
    fn try_enter(
        set: &'a std::sync::Mutex<std::collections::HashSet<ProfileId>>,
        id: ProfileId,
    ) -> Option<Self> {
        let mut guard = set.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.insert(id) {
            return None;
        }
        Some(Self { set, id })
    }
}

impl Drop for TransitionGuard<'_> {
    fn drop(&mut self) {
        let mut guard = self.set.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(&self.id);
    }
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

/// True when a proxy launch error string indicates missing or rejected upstream
/// authentication (HTTP 407 or SOCKS5 auth rejection).
pub(crate) fn is_proxy_auth_failure(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("407")
        || lower.contains("proxy authentication required")
        || lower.contains("requires authentication")
        || lower.contains("rejected its stored")
        || lower.contains("demanded credentials")
        || lower.contains("no acceptable authentication method")
        || lower.contains("credentials rejected")
}

/// Formats a [`hollow_proxy::ProxyError`] with the proxy's human-readable name
/// and `host:port`, and distinguishes missing vs rejected credentials on HTTP
/// 407 / SOCKS5 auth failures.
fn format_proxy_launch_error(
    up: &hollow_core::ProxyConfig,
    err: hollow_proxy::ProxyError,
) -> String {
    match &err {
        hollow_proxy::ProxyError::InvalidUpstream(_id, reason) => {
            if is_proxy_auth_failure(reason) {
                if up.credentials.is_none() {
                    format!(
                        "proxy '{}' ({}:{}) requires authentication ({reason}), but no username \
                         and password are saved for it — open Proxies → {} to enter its credentials",
                        up.name, up.host, up.port, up.name
                    )
                } else {
                    format!(
                        "proxy '{}' ({}:{}) rejected its stored credentials ({reason}) — open \
                         Proxies → {} to update its username and password",
                        up.name, up.host, up.port, up.name
                    )
                }
            } else {
                format!(
                    "proxy '{}' ({}:{}) is not a valid upstream: {reason}",
                    up.name, up.host, up.port
                )
            }
        }
        hollow_proxy::ProxyError::Wire(hollow_proxy::socks5::WireError::CredentialsRejected) => {
            format!(
                "proxy '{}' ({}:{}) rejected its stored SOCKS5 username and password — open \
                 Proxies → {} to update its credentials",
                up.name, up.host, up.port, up.name
            )
        }
        other => format!("proxy '{}' ({}:{}): {other}", up.name, up.host, up.port),
    }
}

fn singleton_lock_owned_pid(
    target_str: &str,
    current_pid: u32,
    local_host: Option<&str>,
    args_for_pid: &dyn Fn(u32) -> Option<String>,
    user_data_dir: &Path,
) -> Option<u32> {
    let (host_part, pid_str) = target_str.rsplit_once('-')?;
    let pid = pid_str.parse::<u32>().ok()?;
    if pid <= 1 || pid > i32::MAX as u32 || pid == current_pid {
        return None;
    }
    if let Some(local) = local_host {
        let local = local.trim();
        let host_part = host_part.trim();
        if !local.is_empty() && !host_part.is_empty() {
            let same_full = host_part.eq_ignore_ascii_case(local);
            let same_short = host_part
                .split('.')
                .next()
                .zip(local.split('.').next())
                .is_some_and(|(a, b)| !a.is_empty() && a.eq_ignore_ascii_case(b));
            if !same_full && !same_short {
                return None;
            }
        }
    }
    let args = args_for_pid(pid)?;
    let raw_dir = user_data_dir.to_string_lossy();
    let canonical_dir = std::fs::canonicalize(user_data_dir)
        .ok()
        .map(|p| p.to_string_lossy().into_owned());
    let matches_dir = args.contains(raw_dir.as_ref())
        || canonical_dir.as_deref().is_some_and(|c| args.contains(c));
    matches_dir.then_some(pid)
}

#[cfg(unix)]
fn local_hostname() -> Option<String> {
    let out = std::process::Command::new("/bin/hostname").output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}

#[cfg(unix)]
fn process_args_for_pid(pid: u32) -> Option<String> {
    let out = std::process::Command::new("/bin/ps")
        .args(["-p", &pid.to_string(), "-o", "args="])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Terminates an orphaned Chrome instance still holding `SingletonLock` on
/// `user_data_dir` from a previous `hollow-api` process, and removes stale
/// singleton lock symlinks so the new launch does not hand off into a dead
/// debugger session and exit.
fn cleanup_stale_singleton_lock(user_data_dir: &Path) {
    let lock_path = user_data_dir.join("SingletonLock");
    if let Ok(target) = std::fs::read_link(&lock_path) {
        if let Some(target_str) = target.to_str() {
            #[cfg(unix)]
            {
                let host = local_hostname();
                if let Some(pid) = singleton_lock_owned_pid(
                    target_str,
                    std::process::id(),
                    host.as_deref(),
                    &process_args_for_pid,
                    user_data_dir,
                ) {
                    let pid_str = pid.to_string();
                    let _ = std::process::Command::new("/bin/kill")
                        .args(["-TERM", &pid_str])
                        .status();
                    let deadline =
                        std::time::Instant::now() + std::time::Duration::from_millis(500);
                    while std::time::Instant::now() < deadline {
                        let alive = std::process::Command::new("/bin/kill")
                            .args(["-0", &pid_str])
                            .status()
                            .is_ok_and(|s| s.success());
                        if !alive {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    let still_alive = std::process::Command::new("/bin/kill")
                        .args(["-0", &pid_str])
                        .status()
                        .is_ok_and(|s| s.success());
                    if still_alive {
                        let _ = std::process::Command::new("/bin/kill")
                            .args(["-9", &pid_str])
                            .status();
                    }
                }
            }
        }
    }
    for name in ["SingletonLock", "SingletonCookie", "SingletonSocket"] {
        let _ = std::fs::remove_file(user_data_dir.join(name));
    }
}

/// Attaches to a freshly spawned browser and applies the profile's overrides.
///
/// Returns `Ok(None)` without doing anything when the profile configures none
/// and there is no agent bar to install, so an unconfigured profile with no
/// launcher to hand tasks to pays no attach round trips on the launch path.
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
    hollow_core::resolve_post_launch_overrides(settings, identity, proxy_country)
}

/// Infers the OS token (`macos`, `windows`, `linux`, `android`, `ios`) a
/// running profile is expected to present based on its resolved overrides and
/// attached identity.
fn infer_expected_os(overrides: &PostLaunchOverrides, identity: Option<&GeoIdentity>) -> String {
    if let Some(ua) = overrides.user_agent.as_deref() {
        let lower = ua.to_ascii_lowercase();
        if lower.contains("android") {
            return "android".to_string();
        }
        if lower.contains("iphone") || lower.contains("ipad") || lower.contains("ipod") {
            return "ios".to_string();
        }
        if lower.contains("windows") {
            return "windows".to_string();
        }
        if lower.contains("mac os x") || lower.contains("macintosh") {
            return "macos".to_string();
        }
        if lower.contains("linux") || lower.contains("x11") || lower.contains("cros") {
            return "linux".to_string();
        }
    }
    if let Some(id) = identity {
        return id.claimed_os.as_str().to_string();
    }
    std::env::consts::OS.to_string()
}

/// Applies free-form settings, proxy-geo defaults when enabled, then identity.
///
/// See [`post_launch_overrides_for`] for the precedence rule.
async fn apply_identity_overrides(
    port: u16,
    settings: &BrowserSettings,
    identity: Option<&GeoIdentity>,
    proxy_country: Option<&str>,
    tap: Option<&hollow_gateway::OverlayTap>,
    attach_timeout: Duration,
) -> Result<Option<hollow_gateway::OverrideWatch>, String> {
    let overrides = post_launch_overrides_for(settings, identity, proxy_country);
    // Either half alone is a reason to watch: a profile with no overrides but
    // a task field still needs the bar in its pages.
    if !hollow_gateway::has_any(&overrides) && tap.is_none() {
        return Ok(None);
    }

    let target = hollow_cdp::attach_first_page(port, attach_timeout)
        .await
        .map_err(|e| format!("could not attach to the browser to apply overrides: {e}"))?;
    let client = hollow_cdp::CdpClient::connect(&target.ws_url)
        .await
        .map_err(|e| format!("could not open a CDP session: {e}"))?;

    if let Err(e) = client.setup().await {
        client.close().await;
        return Err(format!("could not enable the CDP domains: {e}"));
    }
    let apply_res = hollow_gateway::apply_overrides(&client, &overrides).await;
    // Close the validation session before `supervise` attaches its persistent
    // browser-level session. Otherwise `client` still holds Chrome's
    // per-renderer locale/timezone override lock when `Target.setAutoAttach`
    // fires, and dropping `client` on return reverts them.
    client.close().await;
    apply_res.map_err(|e| e.to_string())?;

    let watch = hollow_gateway::supervise(port, &overrides, tap)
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
    /// Profiles currently mid-launch or mid-stop inside this process.
    in_transition: std::sync::Mutex<std::collections::HashSet<ProfileId>>,
    data_root: PathBuf,
    overlay_runs: Mutex<Option<tokio::sync::mpsc::UnboundedSender<hollow_gateway::OverlayRun>>>,
}

impl Launcher {
    pub fn new(data_root: impl Into<PathBuf>) -> Self {
        Self {
            supervisor: Mutex::new(Supervisor::new()),
            proxies: ProxyManager::new(),
            running: Mutex::new(std::collections::HashMap::new()),
            in_transition: std::sync::Mutex::new(std::collections::HashSet::new()),
            data_root: data_root.into(),
            overlay_runs: Mutex::new(None),
        }
    }

    /// Kept for API compatibility; page-world agent bar injection is disabled.
    pub async fn set_overlay_runs(
        &self,
        runs: tokio::sync::mpsc::UnboundedSender<hollow_gateway::OverlayRun>,
    ) {
        *self.overlay_runs.lock().await = Some(runs);
    }

    /// Page-world agent bar (`__hollowRun`) is disabled so untrusted pages and
    /// iframes cannot invoke browser tasks or inspect prompts.
    async fn overlay_tap(&self, _profile: &Profile) -> Option<hollow_gateway::OverlayTap> {
        let _ = &self.overlay_runs;
        None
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

    /// The engine a launch should actually run: the profile's own branded copy
    /// of the browser where one can be built.
    ///
    /// # Why every launch, not just the first
    ///
    /// Branding is cheap when nothing changed - a stamp comparison - and the
    /// call is what notices a profile that was renamed, a browser that was
    /// updated, or an icon that moved. Caching the decision in the launcher
    /// instead would mean a rename took effect on the next restart.
    ///
    /// # Best effort by design
    ///
    /// The menu bar name identifies the window; a browser that starts under
    /// the browser's own name is still a usable browser, while one that does
    /// not start because a cosmetic step failed is not. So a failure here warns
    /// and launches unbranded. The one exception to the noise level is a bare
    /// executable with no bundle around it - a vendored engine can legitimately
    /// be one - which is a known shape rather than a problem, and is logged at
    /// debug.
    fn branded_engine(&self, engine: Engine, profile: &Profile) -> (Engine, bool) {
        let dir = self.data_root.join("branded").join(profile.id.to_string());
        let icon = self.brand_icon();
        match hollow_profile::brand(&engine, &profile.name, &dir, icon.as_deref()) {
            Ok(branded) => {
                tracing::info!(
                    profile = %profile.name,
                    bundle = %branded.bundle.display(),
                    reused = branded.reused,
                    iconed = branded.iconed,
                    "browser branded for this profile"
                );
                let freshly_branded = !branded.reused;
                (branded.engine, freshly_branded)
            }
            Err(e @ EngineError::NotABundle { .. }) => {
                tracing::debug!(
                    profile = %profile.name,
                    error = %e,
                    "the engine is not inside a .app bundle, so it cannot be named for \
                     this profile"
                );
                (engine, false)
            }
            Err(e) => {
                tracing::warn!(
                    profile = %profile.name,
                    error = %e,
                    "could not brand the browser for this profile; its window will carry \
                     the browser's own name"
                );
                (engine, false)
            }
        }
    }

    /// Hollow's icon, wherever this build of the server put it.
    ///
    /// The app bundle is the shipped case: `hollow-api` lives in
    /// `Hollow.app/Contents/Resources/`, beside `AppIcon.icns`, so the icon is
    /// found by looking next to the running binary rather than by hard-coding
    /// an install path. The rest of the list covers a server run out of
    /// `target/` during development and a data root a user keeps their own
    /// copy in. A missing icon is not fatal - the copy still gets the profile's
    /// name - so the first existing candidate wins and `None` is a normal
    /// answer.
    fn brand_icon(&self) -> Option<PathBuf> {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(from_env) = std::env::var_os("HOLLOW_BRAND_ICON") {
            candidates.push(PathBuf::from(from_env));
        }
        candidates.push(self.data_root.join("AppIcon.icns"));
        if let Ok(exe) = std::env::current_exe() {
            if let Some(bin_dir) = exe.parent() {
                candidates.push(bin_dir.join("AppIcon.icns"));
                // target/debug/hollow-api -> the source tree it was built from.
                candidates.push(bin_dir.join("../../../apps/HollowApp/Resources/AppIcon.icns"));
            }
        }
        candidates.push(PathBuf::from("apps/HollowApp/Resources/AppIcon.icns"));
        candidates.into_iter().find(|p| p.is_file())
    }

    /// Removes a deleted profile's branded copy.
    ///
    /// It lives outside `profiles/<id>/` because it is not the profile's data:
    /// it is a whole browser, and the profile directory is meant to hold what
    /// the profile owns rather than a copy of the engine. Left behind, it is a
    /// couple of gigabytes named after a profile that no longer exists.
    pub fn forget_branding(&self, id: &ProfileId) {
        let dir = self.data_root.join("branded").join(id.to_string());
        if let Err(e) = std::fs::remove_dir_all(&dir) {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(
                    profile = %id,
                    error = %e,
                    "could not remove a deleted profile's branded browser"
                );
            }
        }
    }

    /// Removes a deleted profile's on-disk user-data directory (`profiles/<id>/`).
    pub fn forget_profile_data(&self, id: &ProfileId) {
        let dir = self.data_root.join("profiles").join(id.to_string());
        if let Err(e) = std::fs::remove_dir_all(&dir) {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(
                    profile = %id,
                    error = %e,
                    "could not remove a deleted profile's data directory"
                );
            }
        }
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
        if profile.proxy_required && upstream.is_none() {
            return Err(LaunchError::ProxyRequired);
        }

        // A window the user closed, or a browser that crashed, leaves an entry
        // behind. Reaping first is what lets such a profile start again instead
        // of reporting `already_running` forever.
        self.reap().await;

        let _transition = TransitionGuard::try_enter(&self.in_transition, profile.id)
            .ok_or(LaunchError::AlreadyRunning)?;

        if self.running.lock().await.contains_key(&profile.id) {
            return Err(LaunchError::AlreadyRunning);
        }

        let mut lease =
            hollow_supervisor::CrossProcessLease::try_acquire(&self.data_root, profile.id)
                .map_err(|e| LaunchError::Spawn(format!("could not acquire profile lease: {e}")))?
                .ok_or(LaunchError::AlreadyRunning)?;

        let engine = self.resolve_engine(themed)?;
        // Named after the profile, so ten open windows are ten identifiable
        // menu bar entries rather than ten browsers called "Chrome". See
        // `branded_engine` for why this is best effort.
        let (engine, freshly_branded) = self.branded_engine(engine, profile);
        let attach_timeout = if freshly_branded {
            Duration::from_secs(90)
        } else {
            Duration::from_secs(20)
        };

        // Only regenerate when themed, so an unthemed launch on a read-only data
        // root still works. A failure to write the theme is not fatal either:
        // the panel is themed regardless, and the browser is better off running
        // unthemed than not at all.
        let mut extensions: Vec<PathBuf> = Vec::new();
        let mut theme_written = false;
        if themed {
            let skin = self.current_skin().await;
            match crate::theme_extension::write_theme_extension(&self.data_root, &skin) {
                Ok(dir) => {
                    extensions.push(dir);
                    theme_written = true;
                }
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
                    .map_err(|e| LaunchError::Proxy(format_proxy_launch_error(up, e)))?;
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
        // Start on `about:blank` so Chrome never navigates to an external
        // homepage before CDP identity overrides and staged cookies have been
        // applied. Callers invoke `open_homepage` after `apply_staged`.
        let initial_url = Some("about:blank".to_string());
        let req = LaunchRequest {
            profile_id: profile.id,
            engine: engine.clone(),
            user_data_dir: self.user_data_dir(&profile.id),
            debug_port: port,
            initial_url,
            window: (profile.geometry.max_width > 0 && profile.geometry.max_height > 0)
                .then_some((profile.geometry.max_width, profile.geometry.max_height)),
            proxy_server: proxy_arg,
            settings,
            extensions,
        };

        cleanup_stale_singleton_lock(&req.user_data_dir);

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
        let _ = lease.record_running(instance.pid, port, &req.user_data_dir);

        // Overrides cannot be command-line flags - a user agent on the command
        // line is visible in the process table - so they are applied here, once
        // there is a browser to apply them to. The result also carries the
        // tab watcher, which has to outlive this call and does so in `Tracked`,
        // and the watcher is also what puts the agent bar on every page: the
        // task field in the browser is installed here or nowhere.
        //
        // A failure is warned about and swallowed rather than failing the
        // launch. The browser is up and usable, the user asked for a window, and
        // tearing it down because one CDP call did not land would be a worse
        // outcome than a browser reporting the host's locale. It is not silent
        // though: the profile's own validator run will report the resulting
        // disagreement, which is the honest place for the user to see it.
        let proxy_country = upstream.and_then(|u| u.expected_country.as_deref());
        // The bar is built from the profile as it was launched, and is what
        // makes the launched browser's task field answer for *this* profile.
        let tap = self.overlay_tap(profile).await;
        let watch = match apply_identity_overrides(
            port,
            &req.settings,
            identity,
            proxy_country,
            tap.as_ref(),
            attach_timeout,
        )
        .await
        {
            Ok(w) => w,
            Err(e) => {
                tracing::warn!(%e, "could not apply a profile override; the browser will report the host's value");
                None
            }
        };

        // What was actually passed, not what was asked for: the theme
        // extension is one of possibly several in `req.extensions`, so the
        // profile's own extensions must not be able to make an unthemed launch
        // report itself themed — nor a failed theme write hide behind them.
        let themed = theme_written;
        let resolved_overrides = post_launch_overrides_for(&req.settings, identity, proxy_country);
        let expected_os = infer_expected_os(&resolved_overrides, identity);
        let headless_expected = req.settings.headless;
        let egress_ip = proxy
            .as_ref()
            .and_then(|h| h.egress())
            .map(|e| e.ip.to_string());
        self.running.lock().await.insert(
            profile.id,
            Tracked {
                instance,
                expected_os,
                headless_expected,
                applied_proxy_id: upstream.map(|u| u.id),
                _proxy: proxy,
                _watch: watch,
                _lease: lease,
                attach_timeout,
            },
        );

        Ok(Launched {
            profile_id: profile.id,
            engine: engine.name,
            debug_port: port,
            themed,
            egress_ip,
        })
    }

    /// Unified post-launch pipeline shared by HTTP (`POST /profiles/{id}/launch`)
    /// and MCP (`launch_profile`):
    ///
    /// 1. Detects whether the verified proxy egress IP rotated vs `profile.observed_egress_ip`.
    /// 2. Persists the new `observed_egress_ip` and records the launch velocity event.
    /// 3. Hydrates any offline-staged cookie imports into the running browser.
    /// 4. When `auto_purge_waf_on_egress_change` is enabled and the egress IP changed,
    ///    selectively purges stale WAF clearance tokens before opening the homepage.
    /// 5. Navigates the initial tab to the profile's configured homepage.
    pub async fn finalize_post_launch(
        &self,
        service: &crate::service::Service,
        profile: &Profile,
        launched: &Launched,
    ) {
        let egress_changed = match (
            profile
                .observed_egress_ip
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
            launched
                .egress_ip
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
        ) {
            (Some(prev), Some(next)) => prev != next,
            _ => false,
        };

        let _ = service
            .record_observed_egress_ip(&profile.id, launched.egress_ip.clone())
            .await;
        let _ = service
            .record_velocity_event(&profile.id, "launch", "ok")
            .await;

        crate::cookies::apply_staged(service, self, &profile.id).await;

        if egress_changed && profile.settings.auto_purge_waf_on_egress_change {
            match crate::cookies::purge_waf_tokens(self, &profile.id).await {
                Ok(res) if !res.purged.is_empty() => {
                    tracing::info!(
                        profile = %profile.id,
                        purged = res.purged.len(),
                        "auto-purged stale WAF clearance tokens after proxy egress IP change"
                    );
                }
                Ok(_) => {}
                Err(e) => {
                    tracing::warn!(
                        profile = %profile.id,
                        error = %e,
                        "could not auto-purge WAF tokens after egress IP change"
                    );
                }
            }
        }

        self.open_homepage(&profile.id, profile.settings.homepage.as_deref())
            .await;
    }

    /// Re-applies post-launch overrides and refreshes the target watcher on a
    /// running profile when its settings or attached identity change.
    pub async fn refresh_running_profile(
        &self,
        profile: &Profile,
        upstream: Option<&hollow_core::ProxyConfig>,
        identity: Option<&GeoIdentity>,
    ) {
        self.reap().await;
        let (port, attach_timeout) = {
            let mut running = self.running.lock().await;
            let Some(tracked) = running.get_mut(&profile.id) else {
                return;
            };
            // Drop the existing watch first so its browser-level CDP session
            // closes and releases per-renderer locale/timezone locks.
            tracked._watch = None;
            (tracked.instance.debug_port, tracked.attach_timeout)
        };
        tokio::time::sleep(Duration::from_millis(40)).await;

        let proxy_country = upstream.and_then(|u| u.expected_country.as_deref());
        let tap = self.overlay_tap(profile).await;
        let watch = match apply_identity_overrides(
            port,
            &profile.settings,
            identity,
            proxy_country,
            tap.as_ref(),
            attach_timeout,
        )
        .await
        {
            Ok(w) => w,
            Err(e) => {
                tracing::warn!(
                    profile = %profile.id,
                    %e,
                    "could not refresh overrides on running profile"
                );
                None
            }
        };

        let resolved_overrides =
            post_launch_overrides_for(&profile.settings, identity, proxy_country);
        let expected_os = infer_expected_os(&resolved_overrides, identity);
        let headless_expected = profile.settings.headless;
        if let Some(tracked) = self.running.lock().await.get_mut(&profile.id) {
            tracked.expected_os = expected_os;
            tracked.headless_expected = headless_expected;
            tracked._watch = watch;
        }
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
    /// Navigates the first page of a running profile to its configured homepage
    /// after identity overrides and staged cookies have been applied.
    pub async fn open_homepage(&self, id: &ProfileId, homepage: Option<&str>) {
        let Some(url) = homepage.map(str::trim).filter(|u| !u.is_empty()) else {
            return;
        };
        if url.eq_ignore_ascii_case("about:blank") {
            return;
        }
        let (port, has_watch) = {
            let running = self.running.lock().await;
            let Some(tracked) = running.get(id) else {
                return;
            };
            (tracked.instance.debug_port, tracked._watch.is_some())
        };
        // Real Chrome instances already attached during `apply_identity_overrides`;
        // non-CDP test stubs will have `has_watch == false` and fail fast here.
        let timeout = if has_watch {
            Duration::from_secs(5)
        } else {
            Duration::from_millis(150)
        };
        let Ok(target) = hollow_cdp::attach_first_page(port, timeout).await else {
            return;
        };
        let Ok(client) = hollow_cdp::CdpClient::connect(&target.ws_url).await else {
            return;
        };
        if let Err(e) = client.send("Page.navigate", json!({ "url": url })).await {
            tracing::warn!(profile = %id, %url, error = %e, "could not navigate to profile homepage after launch");
        }
        client.close().await;
    }

    pub async fn stop(&self, id: &ProfileId) -> Result<(), LaunchError> {
        let _transition = TransitionGuard::try_enter(&self.in_transition, *id)
            .ok_or(LaunchError::AlreadyRunning)?;
        let Some(tracked) = self.running.lock().await.remove(id) else {
            let foreign = hollow_supervisor::inspect_active_leases(&self.data_root);
            if let Some(record) = foreign.get(id) {
                if record.owner_pid != std::process::id()
                    && record
                        .browser_pid
                        .is_none_or(hollow_supervisor::pid_is_alive)
                {
                    return Err(LaunchError::ForeignLease(record.owner_pid));
                }
            }
            return Ok(());
        };
        let Tracked {
            mut instance,
            _proxy,
            _watch,
            mut _lease,
            ..
        } = tracked;
        let _ = _lease.record_stopping(instance.pid);
        self.supervisor
            .lock()
            .await
            .release_port(instance.debug_port);
        tokio::task::spawn_blocking(move || {
            hollow_supervisor::terminate_instance(&mut instance, 2000)
        })
        .await
        .map_err(|e| LaunchError::Spawn(format!("stop task failed: {e}")))?
        .map_err(|e| LaunchError::Spawn(e.to_string()))?;
        drop(_watch);
        drop(_proxy);
        self.proxies.stop(*id);
        drop(_lease);
        Ok(())
    }

    /// Whether a profile has a live local proxy endpoint.
    ///
    /// Exposed for the same reason [`is_running`] is: an endpoint that outlives
    /// its profile has no other observable symptom. It still holds its port and
    /// its connection to the upstream, and nothing in the API would report it.
    pub fn has_live_proxy(&self, id: ProfileId) -> bool {
        self.proxies.port_for(id).is_some()
    }

    /// Whether a profile has a browser this launcher (or another active Hollow
    /// process sharing `data_root`) started.
    ///
    /// `None` for a profile with no local tracking and no active lease. A
    /// locally tracked-but-exited process answers `Some(false)`.
    pub async fn is_running(&self, id: &ProfileId) -> Option<bool> {
        if let Some(tracked) = self.running.lock().await.get_mut(id) {
            return Some(!tracked.instance.has_exited());
        }
        let foreign = hollow_supervisor::inspect_active_leases(&self.data_root);
        foreign.get(id).and_then(|record| {
            record
                .browser_pid
                .is_none_or(hollow_supervisor::pid_is_alive)
                .then_some(true)
        })
    }

    /// Returns `Some(applied_proxy_id)` if `id` is currently running in this
    /// launcher, or `None` if stopped or untracked locally.
    pub async fn applied_proxy_id(&self, id: &ProfileId) -> Option<Option<hollow_core::ProxyId>> {
        self.reap().await;
        let mut running = self.running.lock().await;
        let tracked = running.get_mut(id)?;
        if tracked.instance.has_exited() {
            return None;
        }
        Some(tracked.applied_proxy_id)
    }

    /// Returns locally running profiles whose launched `--proxy-server` route
    /// uses `proxy_id`.
    pub async fn profiles_using_proxy(&self, proxy_id: &hollow_core::ProxyId) -> Vec<ProfileId> {
        self.reap().await;
        let mut running = self.running.lock().await;
        running
            .iter_mut()
            .filter_map(|(id, t)| {
                if !t.instance.has_exited() && t.applied_proxy_id == Some(*proxy_id) {
                    Some(*id)
                } else {
                    None
                }
            })
            .collect()
    }

    /// Rejects proxy route changes on a profile while its browser is running.
    pub async fn ensure_profile_route_mutable(
        &self,
        existing: &Profile,
        spec: &crate::service::ProfileSpec,
    ) -> Result<(), crate::service::ApiError> {
        if self.is_running(&existing.id).await != Some(true) {
            return Ok(());
        }
        if let Some(next_proxy) = spec.proxy_id {
            if next_proxy != existing.proxy_id {
                return Err(crate::service::ApiError::Conflict {
                    message: "cannot change proxy routing while this profile's browser is running; stop the profile first so traffic never stays on the previous route".into(),
                    detail: None,
                });
            }
        }
        if spec.proxy_required == Some(true) && existing.proxy_id.is_none() {
            return Err(crate::service::ApiError::Conflict {
                message: "cannot require a proxy while this profile is running on a direct connection; stop the profile first".into(),
                detail: None,
            });
        }
        Ok(())
    }

    /// Rejects updating or deleting a proxy while any running profile is
    /// actively routing through it.
    pub async fn ensure_proxy_mutable(
        &self,
        service: &crate::service::Service,
        proxy_id: &hollow_core::ProxyId,
    ) -> Result<(), crate::service::ApiError> {
        if !self.profiles_using_proxy(proxy_id).await.is_empty() {
            return Err(crate::service::ApiError::Conflict {
                message: "cannot modify or delete a proxy while a running profile is actively routing through it; stop the profile first".into(),
                detail: None,
            });
        }
        if let Ok(profiles) = service.list_profiles().await {
            for p in profiles
                .into_iter()
                .filter(|p| p.proxy_id == Some(*proxy_id))
            {
                if self.is_running(&p.id).await == Some(true) {
                    return Err(crate::service::ApiError::Conflict {
                        message: "cannot modify or delete a proxy while a running profile is actively routing through it; stop the profile first".into(),
                        detail: None,
                    });
                }
            }
        }
        Ok(())
    }

    /// Every live profile and its CDP debug port.
    ///
    /// Reaps first so a browser that exited on its own is not reported as
    /// running, and merges active cross-process leases under `data_root`.
    pub async fn running_ports(&self) -> std::collections::HashMap<ProfileId, u16> {
        self.reap().await;
        let mut ports: std::collections::HashMap<ProfileId, u16> = {
            let mut running = self.running.lock().await;
            running
                .iter_mut()
                .filter_map(|(id, t)| {
                    if t.instance.has_exited() {
                        None
                    } else {
                        Some((*id, t.instance.debug_port))
                    }
                })
                .collect()
        };
        for (id, record) in hollow_supervisor::inspect_active_leases(&self.data_root) {
            if let Some(port) = record.debug_port {
                if record
                    .browser_pid
                    .is_none_or(hollow_supervisor::pid_is_alive)
                {
                    ports.entry(id).or_insert(port);
                }
            }
        }
        ports
    }

    /// The CDP port of a live instance, or `None` if the profile is not
    /// running.
    ///
    /// Reaps first, so a browser that exited on its own reports as not running
    /// rather than handing back a port nothing is listening on.
    pub async fn debug_port(&self, id: &ProfileId) -> Option<u16> {
        self.reap().await;
        if let Some(tracked) = self.running.lock().await.get_mut(id) {
            if tracked.instance.has_exited() {
                return None;
            }
            return Some(tracked.instance.debug_port);
        }
        let foreign = hollow_supervisor::inspect_active_leases(&self.data_root);
        let record = foreign.get(id)?;
        if !record
            .browser_pid
            .is_none_or(hollow_supervisor::pid_is_alive)
        {
            return None;
        }
        record.debug_port
    }

    /// CDP attach timeout configured for a live instance (longer when its
    /// application bundle was freshly created for first-launch macOS checks).
    pub async fn attach_timeout(&self, id: &ProfileId) -> Duration {
        self.running
            .lock()
            .await
            .get(id)
            .map(|t| t.attach_timeout)
            .unwrap_or_else(|| Duration::from_secs(20))
    }

    /// Returns `(expected_os, headless_expected)` for a running profile so the
    /// validator checks the browser against the profile's own configured
    /// target OS and headless state rather than always assuming the host's.
    pub async fn expected_environment(&self, id: &ProfileId) -> Option<(String, bool)> {
        let running = self.running.lock().await;
        let tracked = running.get(id)?;
        Some((tracked.expected_os.clone(), tracked.headless_expected))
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
            LaunchError::ForeignLease(_) => "foreign_lease",
            LaunchError::ProxyRequired => "proxy_required",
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
pub(crate) mod tests;
#[cfg(test)]
mod proxy_lifetime_tests;
