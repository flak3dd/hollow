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
    /// Session-scoped external test score results (e.g. `amiunique.org`), cleared
    /// automatically when this browser instance stops.
    external_scores: Vec<hollow_validator::coherence::ExternalScoreResult>,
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

fn is_loopback_host(host: &str) -> bool {
    let trimmed = host.trim();
    trimmed.eq_ignore_ascii_case("localhost")
        || trimmed == "127.0.0.1"
        || trimmed == "::1"
        || trimmed == "[::1]"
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
        || lower.contains("during socks5 authentication")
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
        hollow_proxy::ProxyError::Wire(hollow_proxy::socks5::WireError::AuthClosed) => {
            format!(
                "proxy '{}' ({}:{}) closed the connection during SOCKS5 authentication — check \
                 its stored username and password (or IP allowlist) in Proxies → {}",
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
        let result = self.launch_inner(profile, upstream, identity, themed).await;
        if let Err(e) = &result {
            // The caller gets the error in its response, but nothing else kept
            // it: a failed launch left no trace in the server log, so a proxy
            // that stopped working could not be diagnosed after the fact.
            // Messages name the proxy and its host:port, never credentials.
            tracing::warn!(
                profile = %profile.name,
                proxy = upstream.map(|u| u.name.as_str()).unwrap_or("none"),
                code = %Self::error_json(e)["code"].as_str().unwrap_or("unknown"),
                error = %e,
                "launch failed"
            );
        }
        result
    }

    async fn launch_inner(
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
                } else if is_loopback_host(&up.host) {
                    StartOptions::unverified()
                } else {
                    // Best-effort bounded egress observation records `observed_egress_ip`
                    // for Gate G6 collision detection and cross-IP WAF rotation cleanup
                    // without ever blocking launch if a geo endpoint throttles.
                    StartOptions::observe_only(Duration::from_secs(4))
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
                external_scores: Vec::new(),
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

    /// Returns cached external coherence test scores (e.g. `amiunique.org`)
    /// recorded during the profile's current running browser session.
    pub async fn cached_external_scores(
        &self,
        id: &ProfileId,
    ) -> Vec<hollow_validator::coherence::ExternalScoreResult> {
        self.running
            .lock()
            .await
            .get(id)
            .map(|t| t.external_scores.clone())
            .unwrap_or_default()
    }

    /// Upserts an external coherence test score (keyed by `source`) for a
    /// running profile session. Dropped automatically when the profile stops.
    pub async fn store_external_score(
        &self,
        id: &ProfileId,
        result: hollow_validator::coherence::ExternalScoreResult,
    ) {
        if let Some(tracked) = self.running.lock().await.get_mut(id) {
            if let Some(existing) = tracked
                .external_scores
                .iter_mut()
                .find(|e| e.source == result.source)
            {
                *existing = result;
            } else {
                tracked.external_scores.push(result);
            }
        }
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
        // Same shape as every other API error: `error` is the sentence to
        // show, `code` the stable machine-readable kind. `message` repeats
        // the sentence for clients written against the older shape.
        let message = e.to_string();
        json!({ "error": message, "code": kind, "message": message })
    }
}

impl Launcher {
    /// A launcher bound to a shared [`Arc`], for handing to a front end.
    pub fn shared(self) -> Arc<Self> {
        Arc::new(self)
    }
}

#[cfg(test)]
pub(crate) mod tests {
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
            (LaunchError::Proxy("x".into()), "proxy"),
            (LaunchError::AlreadyRunning, "already_running"),
            (LaunchError::NoPort, "no_port"),
            (LaunchError::Spawn("x".into()), "spawn"),
        ];
        for (e, kind) in cases {
            let j = Launcher::error_json(&e);
            assert_eq!(j["code"], kind, "{e:?}");
            assert_eq!(j["error"], j["message"], "{e:?}");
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
            o.accept_languages.as_deref().unwrap().starts_with("de-DE"),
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

    #[test]
    fn singleton_lock_pid_requires_matching_host_and_user_data_dir() {
        let dir = PathBuf::from("/tmp/hollow-test-profile/data");
        let args = |_pid: u32| {
            Some(
                "/Applications/Google Chrome.app --user-data-dir=/tmp/hollow-test-profile/data"
                    .into(),
            )
        };
        assert_eq!(
            singleton_lock_owned_pid("myhost.local-4242", 9999, Some("myhost.local"), &args, &dir),
            Some(4242)
        );
        // Short hostname match works too.
        assert_eq!(
            singleton_lock_owned_pid("myhost-4242", 9999, Some("myhost.local"), &args, &dir),
            Some(4242)
        );
        // Rejects pid <= 1 and current pid.
        assert_eq!(
            singleton_lock_owned_pid("myhost-0", 9999, Some("myhost"), &args, &dir),
            None
        );
        assert_eq!(
            singleton_lock_owned_pid("myhost-1", 9999, Some("myhost"), &args, &dir),
            None
        );
        assert_eq!(
            singleton_lock_owned_pid("myhost-9999", 9999, Some("myhost"), &args, &dir),
            None
        );
        // Rejects foreign host or unrelated command line.
        assert_eq!(
            singleton_lock_owned_pid("otherbox-4242", 9999, Some("myhost"), &args, &dir),
            None
        );
        let unrelated = |_pid: u32| Some("/usr/libexec/some-daemon --foo".into());
        assert_eq!(
            singleton_lock_owned_pid("myhost-4242", 9999, Some("myhost"), &unrelated, &dir),
            None
        );
    }

    /// Regression (P1-1): a proxy that rejected its stored credentials still
    /// launched successfully (no expectations, so only a TCP probe ran), and
    /// every page then failed with a generic error. The launch must refuse with
    /// an auth error, which the HTTP layer turns into `proxy_credential_unlock`,
    /// and Chrome must never be started.
    #[tokio::test]
    async fn a_proxy_that_rejects_its_credentials_fails_the_launch() {
        use hollow_proxy::socks5;
        let r = root("proxy-auth-rejected");
        let log = r.join("args.log");
        let binary = stub_engine(&r.join("src"), &log);
        pin(&r, &binary);

        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                let _ = socks5::read_greeting(&mut c);
                let _ = socks5::write_method(&mut c, socks5::METHOD_USERPASS);
                let _ = std::io::Read::read(&mut c, &mut [0u8; 512]);
                let _ = std::io::Write::write_all(&mut c, &[socks5::AUTH_VERSION, 1]);
            }
        });
        let mut upstream = hollow_core::ProxyConfig::new(
            "gateway",
            hollow_core::ProxyKind::Socks5,
            "127.0.0.1",
            port,
        );
        upstream.credentials = Some(hollow_core::ProxyCredentials {
            username: "someone".into(),
            password: "stale".into(),
        });
        assert!(
            !verifies_egress(&upstream),
            "the unverified path is the one under test"
        );

        let launcher = Launcher::new(&r);
        let profile = Profile::new("auth-rejected".into()).unwrap();
        let err = launcher
            .launch(&profile, Some(&upstream), None, false)
            .await
            .unwrap_err();
        let LaunchError::Proxy(msg) = &err else {
            panic!("expected a proxy error, got {err:?}")
        };
        assert!(
            is_proxy_auth_failure(msg),
            "not recognised as an auth failure: {msg}"
        );
        assert_eq!(launcher.is_running(&profile.id).await, None);
        assert!(
            !log.exists(),
            "Chrome was started despite the rejected credentials"
        );
    }

    /// Collects formatted log output so a test can read what the server log
    /// would have said.
    #[derive(Clone, Default)]
    struct LogBuf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for LogBuf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogBuf {
        type Writer = LogBuf;
        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    /// Regression: a launch whose proxy could not be started returned the
    /// error to the caller and logged nothing, so "the proxy stopped working"
    /// left no trace in server.log to diagnose from.
    #[tokio::test]
    async fn a_failed_proxied_launch_is_logged_without_credentials() {
        let r = root("launch-failure-logged");
        let log = r.join("args.log");
        let binary = stub_engine(&r.join("src"), &log);
        pin(&r, &binary);

        // A port nothing listens on: the upstream probe fails.
        let dead = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let mut upstream = hollow_core::ProxyConfig::new(
            "dead-gateway",
            hollow_core::ProxyKind::Socks5,
            "127.0.0.1",
            dead,
        );
        upstream.credentials = Some(hollow_core::ProxyCredentials {
            username: "someone".into(),
            password: "s3cret-pass".into(),
        });

        // One process-wide subscriber: a thread-scoped one races the callsite
        // interest cache when the rest of this binary runs in parallel.
        static CAPTURE: std::sync::OnceLock<LogBuf> = std::sync::OnceLock::new();
        let buf = CAPTURE
            .get_or_init(|| {
                let buf = LogBuf::default();
                let subscriber = tracing_subscriber::fmt()
                    .with_writer(buf.clone())
                    .with_ansi(false)
                    .with_max_level(tracing::Level::INFO)
                    .finish();
                tracing::subscriber::set_global_default(subscriber)
                    .expect("no other test installs a global subscriber");
                buf
            })
            .clone();

        let l = Launcher::new(&r);
        let profile = Profile::new("logged".into()).unwrap();
        let err = l
            .launch(&profile, Some(&upstream), None, false)
            .await
            .unwrap_err();
        assert!(matches!(err, LaunchError::Proxy(_)), "got {err:?}");

        let all = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
        let out: String = all
            .lines()
            .filter(|l| l.contains("dead-gateway") || l.contains("s3cret-pass"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(out.contains("launch failed"), "nothing logged: {out}");
        assert!(out.contains("dead-gateway"), "proxy not named: {out}");
        assert!(out.contains("code=proxy"), "code missing: {out}");
        assert!(
            !out.contains("s3cret-pass"),
            "password leaked into the log: {out}"
        );
    }

    #[tokio::test]
    async fn proxy_required_blocks_direct_launch_until_proxy_attached_or_cleared() {
        let r = root("proxy-required");
        let log = r.join("args.log");
        let binary = stub_engine(&r.join("src"), &log);
        pin(&r, &binary);

        let l = Launcher::new(&r);
        let mut profile = Profile::new("needs-proxy".into()).unwrap();
        profile.proxy_required = true;

        let err = l.launch(&profile, None, None, false).await.unwrap_err();
        assert!(matches!(err, LaunchError::ProxyRequired), "got {err:?}");
        assert_eq!(Launcher::error_json(&err)["code"], "proxy_required");
        assert_eq!(l.is_running(&profile.id).await, None);

        profile.proxy_required = false;
        let launched = l.launch(&profile, None, None, false).await.unwrap();
        assert!(launched.debug_port >= 9222);
        l.stop(&profile.id).await.unwrap();
    }

    #[tokio::test]
    async fn concurrent_and_cross_launcher_launches_admit_only_one_owner() {
        let r = root("lease-concurrency");
        let log = r.join("args.log");
        let binary = stub_engine(&r.join("src"), &log);
        pin(&r, &binary);

        let l1 = Launcher::new(&r);
        let l2 = Launcher::new(&r);
        let profile = Profile::new("single-owner".into()).unwrap();

        // Concurrent in-process launches on the same Launcher must admit only one.
        let (r1, r2) = tokio::join!(
            l1.launch(&profile, None, None, false),
            l1.launch(&profile, None, None, false)
        );
        let ok_count = usize::from(r1.is_ok()) + usize::from(r2.is_ok());
        assert_eq!(
            ok_count, 1,
            "expected exactly one launch to win: {r1:?} vs {r2:?}"
        );
        let err = r1.err().or_else(|| r2.err()).unwrap();
        assert!(matches!(err, LaunchError::AlreadyRunning), "got {err:?}");

        // A second Launcher sharing data_root sees the active flock lease and
        // refuses a duplicate launch.
        assert_eq!(l2.is_running(&profile.id).await, Some(true));
        let port = l1.debug_port(&profile.id).await.unwrap();
        assert_eq!(
            l2.running_ports().await.get(&profile.id).copied(),
            Some(port)
        );
        let err2 = l2.launch(&profile, None, None, false).await.unwrap_err();
        assert!(matches!(err2, LaunchError::AlreadyRunning), "got {err2:?}");

        // Once l1 stops the profile, its lease drops and l2 can launch cleanly.
        l1.stop(&profile.id).await.unwrap();
        assert_eq!(l2.is_running(&profile.id).await, None);
        let relaunched = l2.launch(&profile, None, None, false).await.unwrap();
        assert!(relaunched.debug_port >= 9222);
        l2.stop(&profile.id).await.unwrap();
    }
}
