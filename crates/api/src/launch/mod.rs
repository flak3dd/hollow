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
    BrowserSettings, FingerprintAppliedBy, FingerprintSpec, GeoIdentity, PostLaunchOverrides,
    Profile, ProfileEngine, ProfileId,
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

    #[error(
        "profile requires the Hollow engine fork, but no Hollow engine is installed under \
         <data_root>/engines/ — run `just fetch-hollow-engine` or switch this profile to \
         the standard vendored engine."
    )]
    NoHollowEngine,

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

    #[error(
        "launch blocked because the exit country disagrees with this profile: {0}. \
         Align the timezone and language, or set allow_geo_mismatch to open anyway"
    )]
    GeoMismatch(String),

    #[error("no free debugging port")]
    NoPort,

    #[error("the browser could not be started: {0}")]
    Spawn(String),
}

/// Live element bounding box & pointer coordinates highlighted in the Mirrored
/// Focus Browser Container while an autonomous agent manoeuvres a page.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct AgentFocusReticle {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub cursor_x: f64,
    pub cursor_y: f64,
    pub action_verb: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ref_id: Option<String>,
    pub label: String,
    pub updated_at_ms: u64,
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
    /// Which layer applied this launch's fingerprint (`"engine"`, `"cdp"`, or `"none"`).
    #[serde(default)]
    pub fingerprint_applied_by: FingerprintAppliedBy,
}

/// Result of [`Launcher::open_window`].
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct OpenWindowView {
    pub mode: String,
    pub headless: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
}

fn activate_pid(pid: u32) {
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "tell application \"System Events\" to set frontmost of the first process whose unix id is {pid} to true"
        );
        let _ = std::process::Command::new("/usr/bin/osascript")
            .args(["-e", &script])
            .status();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
    }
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

/// Parses the major Chromium milestone (e.g. `146` from `146.0.7680.31`) pinned
/// in `<data_root>/engines/current`, when present.
pub fn pinned_engine_major(data_root: &Path) -> Option<u32> {
    let ver = pinned_engine_version(data_root)?;
    ver.split('.').next()?.trim().parse::<u32>().ok()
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
    /// Live egress geo (`ip`, `country`, `city`, `region`, `timezone`) observed
    /// through the proxy tunnel, used for city-level IANA timezone alignment.
    observed_egress: Option<hollow_proxy::Egress>,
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
    /// Override mode used for this launch (`Injected` vs `Native`).
    override_mode: hollow_gateway::OverrideMode,
    /// Which layer applied this launch's fingerprint (`"engine"`, `"cdp"`, or `"none"`).
    fingerprint_applied_by: FingerprintAppliedBy,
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

/// Armed RAII guard ensuring that if `Launcher::launch` returns an `Err` or its
/// future is cancelled/dropped before inserting into `self.running`, any spawned
/// browser process is terminated, any started local proxy is stopped, and the
/// reserved CDP debug port is released back to `Supervisor`.
struct PendingLaunchGuard<'a> {
    armed: bool,
    profile_id: ProfileId,
    port: u16,
    supervisor: Arc<Mutex<Supervisor>>,
    proxies: &'a ProxyManager,
    instance: Option<RunningInstance>,
}

impl PendingLaunchGuard<'_> {
    fn disarm(&mut self) -> Option<RunningInstance> {
        self.armed = false;
        self.instance.take()
    }
}

impl Drop for PendingLaunchGuard<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if let Some(mut instance) = self.instance.take() {
            let _ = hollow_supervisor::terminate_instance(&mut instance, 500);
        }
        self.proxies.stop(self.profile_id);
        let port = self.port;
        if let Ok(mut sup) = self.supervisor.try_lock() {
            sup.release_port(port);
        } else {
            let supervisor = self.supervisor.clone();
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    supervisor.lock().await.release_port(port);
                });
            }
        }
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
#[cfg(test)]
pub(crate) fn post_launch_overrides_for(
    settings: &BrowserSettings,
    identity: Option<&GeoIdentity>,
    proxy_country: Option<&str>,
) -> PostLaunchOverrides {
    hollow_core::resolve_post_launch_overrides(settings, identity, proxy_country)
}

pub(crate) fn post_launch_overrides_for_geo(
    settings: &BrowserSettings,
    identity: Option<&GeoIdentity>,
    proxy_geo: hollow_core::ProxyGeoHint<'_>,
) -> PostLaunchOverrides {
    hollow_core::resolve_post_launch_overrides_with_geo(settings, identity, proxy_geo)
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
    overrides: &PostLaunchOverrides,
    mode: hollow_gateway::OverrideMode,
    tap: Option<&hollow_gateway::OverlayTap>,
    copilot: Option<&hollow_gateway::CopilotTap>,
    attach_timeout: Duration,
) -> Result<Option<hollow_gateway::OverrideWatch>, String> {
    // Either half alone is a reason to watch: a profile with no overrides still
    // installs the isolated-world Co-Pilot UI when `hollow-api` is active.
    if !hollow_gateway::has_any(overrides) && tap.is_none() && copilot.is_none() {
        return Ok(None);
    }

    let effective_timeout = if hollow_gateway::has_any(overrides) {
        attach_timeout
    } else {
        attach_timeout.min(Duration::from_secs(4))
    };

    let target = hollow_cdp::attach_first_page(port, effective_timeout)
        .await
        .map_err(|e| format!("could not attach to the browser to apply overrides: {e}"))?;
    let client = hollow_cdp::CdpClient::connect(&target.ws_url)
        .await
        .map_err(|e| format!("could not open a CDP session: {e}"))?;

    if let Err(e) = client.setup().await {
        client.close().await;
        return Err(format!("could not enable the CDP domains: {e}"));
    }
    let apply_res = match mode {
        hollow_gateway::OverrideMode::Injected => {
            hollow_gateway::apply_overrides_with_mode(&client, overrides, mode).await
        }
        hollow_gateway::OverrideMode::Native => {
            hollow_gateway::verify_native(&client, overrides).await
        }
    };
    // Close the validation session before `supervise` attaches its persistent
    // browser-level session. Otherwise `client` still holds Chrome's
    // per-renderer locale/timezone/UA override lock when `Target.setAutoAttach`
    // fires, and dropping `client` asynchronously reverts `navigator.platform`
    // and `Intl` timezone back to host values.
    client.close().await;
    tokio::time::sleep(Duration::from_millis(90)).await;
    apply_res.map_err(|e| e.to_string())?;

    let needs_native_watch = mode == hollow_gateway::OverrideMode::Native
        && (overrides.accept_languages.is_some()
            || overrides.user_agent.as_deref().is_some_and(|ua| {
                let l = ua.to_ascii_lowercase();
                l.contains("android")
                    || l.contains("iphone")
                    || l.contains("ipad")
                    || l.contains("ipod")
            }));
    if mode == hollow_gateway::OverrideMode::Native
        && !needs_native_watch
        && tap.is_none()
        && copilot.is_none()
    {
        return Ok(None);
    }

    let watch =
        hollow_gateway::supervise_with_copilot_and_mode(port, overrides, tap, copilot, mode)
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
    supervisor: Arc<Mutex<Supervisor>>,
    proxies: ProxyManager,
    /// The running instances, kept so a stop has something to act on.
    running: Mutex<std::collections::HashMap<ProfileId, Tracked>>,
    /// Profiles currently mid-launch or mid-stop inside this process.
    in_transition: std::sync::Mutex<std::collections::HashSet<ProfileId>>,
    data_root: PathBuf,
    overlay_runs: Mutex<Option<tokio::sync::mpsc::UnboundedSender<hollow_gateway::OverlayRun>>>,
    copilot_events:
        Mutex<Option<tokio::sync::mpsc::UnboundedSender<hollow_gateway::CopilotEnvelope>>>,
    sidepanel_runtime: Mutex<Option<crate::sidepanel_extension::SidepanelRuntimeConfig>>,
    vault_aliases: Mutex<Vec<String>>,
    recent_prompts: Mutex<Vec<String>>,
    focus_reticles: Mutex<std::collections::HashMap<ProfileId, AgentFocusReticle>>,
    /// Active override watchers attached to cross-process leased browsers
    /// (e.g. profiles that stayed open across a `Hollow.app` restart).
    foreign_watches: Mutex<std::collections::HashMap<ProfileId, hollow_gateway::OverrideWatch>>,
}

impl Launcher {
    pub fn new(data_root: impl Into<PathBuf>) -> Self {
        Self {
            supervisor: Arc::new(Mutex::new(Supervisor::new())),
            proxies: ProxyManager::new(),
            running: Mutex::new(std::collections::HashMap::new()),
            in_transition: std::sync::Mutex::new(std::collections::HashSet::new()),
            data_root: data_root.into(),
            overlay_runs: Mutex::new(None),
            copilot_events: Mutex::new(None),
            sidepanel_runtime: Mutex::new(None),
            vault_aliases: Mutex::new(Vec::new()),
            recent_prompts: Mutex::new(Vec::new()),
            focus_reticles: Mutex::new(std::collections::HashMap::new()),
            foreign_watches: Mutex::new(std::collections::HashMap::new()),
        }
    }

    pub async fn set_focus_reticle(&self, id: ProfileId, reticle: AgentFocusReticle) {
        self.focus_reticles.lock().await.insert(id, reticle);
    }

    pub async fn clear_focus_reticle(&self, id: &ProfileId) {
        self.focus_reticles.lock().await.remove(id);
    }

    pub async fn get_focus_reticle(&self, id: &ProfileId) -> Option<AgentFocusReticle> {
        self.focus_reticles.lock().await.get(id).cloned()
    }

    /// Kept for API compatibility; page-world agent bar injection is disabled.
    pub async fn set_overlay_runs(
        &self,
        runs: tokio::sync::mpsc::UnboundedSender<hollow_gateway::OverlayRun>,
    ) {
        *self.overlay_runs.lock().await = Some(runs);
    }

    /// Wires the isolated-world Co-Pilot channel (`Page.createIsolatedWorld` +
    /// scoped `__hollowCopilot` binding) so every launched page gets `⌘K`,
    /// `⌥Click`, selection pills, `⌘⇧E` snip, and the demonstration recorder.
    pub async fn set_copilot_sender(
        &self,
        tx: tokio::sync::mpsc::UnboundedSender<hollow_gateway::CopilotEnvelope>,
    ) {
        *self.copilot_events.lock().await = Some(tx);
    }

    /// Updates the list of Vault aliases surfaced as `@vault:<alias>` chips in the
    /// isolated-world `⌘K` bar (aliases only, never secret material).
    pub async fn set_vault_aliases(&self, aliases: Vec<String>) {
        *self.vault_aliases.lock().await = aliases;
    }

    /// Updates recent task prompts surfaced for fuzzy recall inside `⌘K` Spotlight.
    pub async fn set_recent_prompts(&self, prompts: Vec<String>) {
        *self.recent_prompts.lock().await = prompts;
    }

    /// Configures the Chrome Side Panel MV3 extension (`⌘⇧A`) loaded alongside
    /// vendored themed Chrome launches when `hollow-api` is active.
    pub async fn set_sidepanel_runtime(
        &self,
        cfg: crate::sidepanel_extension::SidepanelRuntimeConfig,
    ) {
        *self.sidepanel_runtime.lock().await = Some(cfg);
    }

    /// Pushes a live Surface Arbiter message (e.g. `presence` or `workspace`) into
    /// the currently focused page of a running profile.
    pub async fn push_copilot_to_profile(&self, id: &ProfileId, message: &serde_json::Value) {
        let Some(port) = self.debug_port(id).await else {
            return;
        };
        let Ok(target) = hollow_cdp::attach_active_page(port, Duration::from_millis(800)).await
        else {
            return;
        };
        let Ok(client) = hollow_cdp::CdpClient::connect(&target.ws_url).await else {
            return;
        };
        hollow_gateway::copilot::push_to_page(&client, message).await;
        client.close().await;
    }

    /// In-page CDP Co-Pilot (`Runtime.enable` + `Runtime.addBinding`) is disabled
    /// by default to preserve Hollow's passive no-`Runtime.enable` invariant (which
    /// otherwise activates V8 console/Error serialization on visited pages and breaks
    /// third-party challenge widgets like Cloudflare Turnstile). Hollow's native MV3
    /// Chrome Side Panel extension (`⌘⇧A`) provides the full in-browser Co-Pilot UI
    /// with zero `Runtime.enable` overhead. Set `HOLLOW_ENABLE_CDP_COPILOT=1` only
    /// when explicitly testing the legacy CDP isolated-world overlay.
    async fn copilot_tap(&self, profile: &Profile) -> Option<hollow_gateway::CopilotTap> {
        let enabled = std::env::var("HOLLOW_ENABLE_CDP_COPILOT")
            .map(|v| matches!(v.trim(), "1" | "true" | "yes"))
            .unwrap_or(false);
        if !enabled {
            return None;
        }
        let tx = self.copilot_events.lock().await.clone()?;
        let aliases = self.vault_aliases.lock().await.clone();
        let recent = self.recent_prompts.lock().await.clone();
        Some(hollow_gateway::CopilotTap::new(
            hollow_gateway::CopilotConfig::new(profile.id, profile.name.clone(), aliases)
                .with_presence_and_recall(profile.settings.agent_presence, recent),
            tx,
        ))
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
        self.resolve_engine_for(ProfileEngine::Vendored, themed)
    }

    /// Resolves the engine honoring a profile's explicit [`ProfileEngine`] choice.
    ///
    /// - `ProfileEngine::Hollow`: requires a `hollow-engine.json`-marked fork
    ///   under `<data_root>/engines/` (returning [`LaunchError::NoHollowEngine`]
    ///   if none is installed rather than silently degrading to JS injection).
    /// - `ProfileEngine::Stock`: forces a stock Chrome for Testing or system
    ///   browser with CDP overrides (`OverrideMode::Injected`), ignoring any
    ///   installed/pinned Hollow fork.
    /// - `ProfileEngine::Vendored` (default): honours `<data_root>/engines/current`
    ///   when pinned (returning `Kind::Hollow` if pinned to a Hollow fork, or
    ///   `Kind::Vendored` for Chrome for Testing). When unpinned, auto-uses an
    ///   installed Hollow fork if present, otherwise refuses `themed` launches
    ///   with [`LaunchError::NoVendoredEngine`] or falls back to system Chrome.
    pub fn resolve_engine_for(
        &self,
        preference: ProfileEngine,
        themed: bool,
    ) -> Result<Engine, LaunchError> {
        if preference == ProfileEngine::Hollow {
            return Engine::discover_hollow(&self.data_root).map_err(|e| match e {
                EngineError::NoHollowEngine { .. } => LaunchError::NoHollowEngine,
                other => LaunchError::Engine(other),
            });
        }
        if preference == ProfileEngine::Stock {
            return Engine::discover_stock(&self.data_root, themed).map_err(|e| match e {
                EngineError::NotFound { .. } if themed => LaunchError::NoVendoredEngine,
                other => LaunchError::Engine(other),
            });
        }
        // A pin is honoured for both themed and unthemed launches, and a pin
        // that does not resolve is an error rather than a reason to fall back.
        if let Some(version) = pinned_engine_version(&self.data_root) {
            return Ok(Engine::vendored(&self.data_root, &version)?);
        }
        match Engine::discover_hollow(&self.data_root) {
            Ok(hollow) => Ok(hollow),
            Err(EngineError::NoHollowEngine { .. }) => {
                if themed {
                    Err(LaunchError::NoVendoredEngine)
                } else {
                    Ok(Engine::discover_system()?)
                }
            }
            Err(e) => Err(LaunchError::Engine(e)),
        }
    }

    /// Reports the active [`hollow_gateway::OverrideMode`] for a running profile.
    pub async fn override_mode(&self, id: &ProfileId) -> hollow_gateway::OverrideMode {
        self.running
            .lock()
            .await
            .get(id)
            .map(|t| t.override_mode)
            .unwrap_or(hollow_gateway::OverrideMode::Injected)
    }

    /// Reports which layer applied the fingerprint for a running profile
    /// (`"engine"`, `"cdp"`, or `"none"`).
    pub async fn fingerprint_applied_by(&self, id: &ProfileId) -> FingerprintAppliedBy {
        self.running
            .lock()
            .await
            .get(id)
            .map(|t| t.fingerprint_applied_by)
            .unwrap_or(FingerprintAppliedBy::None)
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

    /// Removes a deleted profile's on-disk user-data directory (`profiles/<id>/`),
    /// lease file (`locks/<id>.lease`), and per-profile Side Panel directory.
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
        let _ = std::fs::remove_file(self.data_root.join("locks").join(format!("{id}.lease")));
        let _ = std::fs::remove_dir_all(crate::sidepanel_extension::profile_sidepanel_dir(
            &self.data_root,
            id,
        ));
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
        // Every proxy launch enforces remote DNS: Chrome connects to Hollow's
        // local SOCKS5 listener with `--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1`,
        // and any SOCKS5 upstream always forwards domain names (SOCKS5h / ATYP 0x03)
        // rather than resolving on the host network.
        let normalized_upstream = upstream.map(|u| {
            let mut copy = u.clone();
            if copy.kind == hollow_core::ProxyKind::Socks5 {
                copy.socks_remote_dns = true;
            }
            copy
        });
        let upstream = normalized_upstream.as_ref();

        if profile.proxy_required && upstream.is_none() {
            return Err(LaunchError::ProxyRequired);
        }
        if let Some(why) = crate::fleet::geo_launch_conflict(profile, upstream, identity) {
            return Err(LaunchError::GeoMismatch(why));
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

        let engine = self.resolve_engine_for(profile.engine, themed)?;
        let override_mode = hollow_gateway::OverrideMode::from_engine_kind(engine.kind);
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
            if let Some(mut sp_cfg) = self.sidepanel_runtime.lock().await.clone() {
                sp_cfg.default_profile_id = Some(profile.id);
                sp_cfg.default_profile_name = Some(profile.name.clone());
                sp_cfg.default_presence =
                    Some(profile.settings.agent_presence.as_str().to_string());
                let sp_dir =
                    crate::sidepanel_extension::profile_sidepanel_dir(&self.data_root, &profile.id);
                match crate::sidepanel_extension::write_sidepanel_extension_at(&sp_dir, &sp_cfg) {
                    Ok(dir) => extensions.push(dir),
                    Err(e) => {
                        tracing::warn!(%e, "could not write sidepanel companion extension")
                    }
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

        let mut launch_guard = PendingLaunchGuard {
            armed: true,
            profile_id: profile.id,
            port,
            supervisor: self.supervisor.clone(),
            proxies: &self.proxies,
            instance: None,
        };

        // The profile's own settings, not a fresh default. A launch that
        // discarded these would silently ignore the timezone, locale, and user
        // agent the profile was configured with, and the profile would report
        // the host machine's values while claiming otherwise - the exact
        // disagreement the validator exists to catch, introduced by our own
        // launch path.
        let mut settings: BrowserSettings = profile.settings.clone();
        if !settings.headless
            && std::env::var("HOLLOW_HEADLESS").ok().is_some_and(|v| {
                matches!(
                    v.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes" | "on"
                )
            })
        {
            settings.headless = true;
        }
        // Start on `about:blank` so Chrome never navigates to an external
        // homepage before CDP identity overrides and staged cookies have been
        // applied. Callers invoke `open_homepage` after `apply_staged`.
        let initial_url = Some("about:blank".to_string());
        let is_mobile = settings.user_agent.as_deref().is_some_and(|ua| {
            let l = ua.to_ascii_lowercase();
            l.contains("android")
                || l.contains("iphone")
                || l.contains("ipad")
                || l.contains("ipod")
                || l.contains("mobile")
        });
        let user_data_dir = self.user_data_dir(&profile.id);
        let mut window = (profile.geometry.max_width > 0 && profile.geometry.max_height > 0)
            .then_some((profile.geometry.max_width, profile.geometry.max_height));
        if let (Some(sw), Some(sh)) = (
            settings.screen_width.filter(|&w| w > 0),
            settings.screen_height.filter(|&h| h > 0),
        ) {
            if is_mobile {
                window = Some((sw, sh));
            } else {
                match window {
                    Some((mw, _)) if mw < 600 || mw > sw => {
                        window = Some((sw, sh));
                    }
                    None => {
                        window = Some((sw, sh));
                    }
                    _ => {}
                }
            }
        }
        if !settings.headless {
            if let Some((w, h)) = window {
                let outer_h = if is_mobile {
                    h.saturating_add(hollow_core::CHROME_TOP_UI_HEIGHT)
                } else {
                    h
                };
                window = Some(hollow_profile::fit_profile_window_size(
                    &user_data_dir,
                    w,
                    outer_h,
                ));
            }
        }
        // Resolve effective proxy-geo hints & overrides BEFORE spawn so the
        // atomic `fingerprint.json` contract written beside the manifest always
        // reflects the exact effective overrides (written for every engine kind;
        // stock engines ignore it, while `EngineKind::Hollow` reads it via
        // `--hollow-fingerprint=<path>`).
        let mut live_egress = proxy.as_ref().and_then(|h| h.egress());
        if live_egress.is_none() && settings.auto_adjust_from_proxy_geo {
            if let Some(up) = upstream.cloned() {
                live_egress = tokio::task::spawn_blocking(move || {
                    hollow_proxy::geo::resolve_with_timeout(&up, Duration::from_secs(4)).ok()
                })
                .await
                .ok()
                .flatten();
            }
        }
        let proxy_geo = hollow_core::ProxyGeoHint {
            country: live_egress
                .as_ref()
                .and_then(|e| e.country.as_deref())
                .or_else(|| upstream.and_then(|u| u.expected_country.as_deref())),
            timezone: live_egress.as_ref().and_then(|e| e.timezone.as_deref()),
            region: live_egress.as_ref().and_then(|e| e.region.as_deref()),
            city: live_egress.as_ref().and_then(|e| e.city.as_deref()),
        };
        let resolved_overrides = post_launch_overrides_for_geo(&settings, identity, proxy_geo);
        let spec_path = hollow_profile::write_fingerprint_spec_at(
            &self.data_root,
            &profile.id,
            &FingerprintSpec::from_overrides(&resolved_overrides),
        )
        .map_err(|e| LaunchError::Spawn(format!("could not write fingerprint.json: {e}")))?;

        let req = LaunchRequest {
            profile_id: profile.id,
            engine: engine.clone(),
            user_data_dir,
            debug_port: port,
            initial_url,
            window,
            proxy_server: proxy_arg,
            settings,
            extensions,
            fingerprint_spec: Some(spec_path),
        };

        cleanup_stale_singleton_lock(&req.user_data_dir);
        if let Err(e) = std::fs::create_dir_all(&req.user_data_dir) {
            return Err(LaunchError::Spawn(format!(
                "could not create the profile's data directory: {e}"
            )));
        }
        if let Err(e) = hollow_profile::apply_fingerprint_prefs(
            &req.user_data_dir,
            resolved_overrides.accept_languages.as_deref(),
            is_mobile,
        ) {
            tracing::warn!(%e, "could not write fingerprint Preferences before launch");
        }

        let instance = self.spawn_after_port(&req).await?;
        let _ = lease.record_running(instance.pid, port, &req.user_data_dir);
        launch_guard.instance = Some(instance);

        // Overrides cannot be command-line flags - a user agent on the command
        // line is visible in the process table - so in `Injected` mode they are
        // applied here over CDP, while in `Native` mode (`EngineKind::Hollow`)
        // `verify_native()` confirms the engine applied `fingerprint.json`.
        //
        // In `Native` mode a verification mismatch ALWAYS fails and unwinds the
        // launch (never run half-masked). In `Injected` mode, failure is warned
        // unless `require_coherence_ready` is enabled.
        let tap = self.overlay_tap(profile).await;
        let copilot = self.copilot_tap(profile).await;
        let watch = match apply_identity_overrides(
            port,
            &resolved_overrides,
            override_mode,
            tap.as_ref(),
            copilot.as_ref(),
            attach_timeout,
        )
        .await
        {
            Ok(w) => w,
            Err(e) => {
                if override_mode == hollow_gateway::OverrideMode::Native
                    || profile.settings.require_coherence_ready
                {
                    return Err(LaunchError::Spawn(format!(
                        "identity overrides failed: {e}"
                    )));
                }
                tracing::warn!(%e, "could not apply a profile override; the browser will report the host's value");
                None
            }
        };

        // What was actually passed, not what was asked for: the theme
        // extension is one of possibly several in `req.extensions`, so the
        // profile's own extensions must not be able to make an unthemed launch
        // report itself themed — nor a failed theme write hide behind them.
        let themed = theme_written;
        let expected_os = infer_expected_os(&resolved_overrides, identity);
        let headless_expected = req.settings.headless;
        let egress_ip = live_egress.as_ref().map(|e| e.ip.clone());
        let fingerprint_applied_by = override_mode.applied_by(&resolved_overrides);
        let mut running = self.running.lock().await;
        let instance = launch_guard
            .disarm()
            .expect("launch_guard holds spawned instance");
        running.insert(
            profile.id,
            Tracked {
                instance,
                expected_os,
                headless_expected,
                applied_proxy_id: upstream.map(|u| u.id),
                observed_egress: live_egress,
                _proxy: proxy,
                _watch: watch,
                _lease: lease,
                attach_timeout,
                override_mode,
                fingerprint_applied_by,
            },
        );
        drop(running);

        Ok(Launched {
            profile_id: profile.id,
            engine: engine.name,
            debug_port: port,
            themed,
            egress_ip,
            fingerprint_applied_by,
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
    pub async fn set_running_observed_egress(&self, id: &ProfileId, egress: hollow_proxy::Egress) {
        if let Some(tracked) = self.running.lock().await.get_mut(id) {
            tracked.observed_egress = Some(egress);
        }
    }

    pub async fn refresh_running_profile(
        &self,
        profile: &Profile,
        upstream: Option<&hollow_core::ProxyConfig>,
        identity: Option<&GeoIdentity>,
    ) {
        self.reap().await;
        let prev_foreign_watch = self.foreign_watches.lock().await.remove(&profile.id);
        let (target_state, prev_local_watch) = {
            let mut running = self.running.lock().await;
            if let Some(tracked) = running.get_mut(&profile.id) {
                // Take the existing watch so we can await its deterministic CDP
                // socket close and release per-renderer locale/timezone/UA locks
                // before attaching the replacement watcher.
                let old_watch = tracked._watch.take();
                (
                    Some((
                        true,
                        tracked.instance.debug_port,
                        tracked.attach_timeout,
                        tracked.observed_egress.clone(),
                        tracked.override_mode,
                    )),
                    old_watch,
                )
            } else {
                (None, None)
            }
        };
        let had_any_watch = prev_foreign_watch.is_some() || prev_local_watch.is_some();
        if let Some(w) = prev_foreign_watch {
            w.shutdown().await;
        }
        if let Some(w) = prev_local_watch {
            w.shutdown().await;
        }
        let (in_process, port, attach_timeout, cached_egress, mut effective_mode) =
            match target_state {
                Some(state) => state,
                None => match self.debug_port(&profile.id).await {
                    Some(port) => {
                        let mode = self
                            .resolve_engine_for(profile.engine, false)
                            .map(|e| hollow_gateway::OverrideMode::from_engine_kind(e.kind))
                            .unwrap_or(hollow_gateway::OverrideMode::Injected);
                        (false, port, Duration::from_secs(10), None, mode)
                    }
                    None => return,
                },
            };
        if had_any_watch {
            tokio::time::sleep(Duration::from_millis(60)).await;
        }

        let proxy_geo = hollow_core::ProxyGeoHint {
            country: cached_egress
                .as_ref()
                .and_then(|e| e.country.as_deref())
                .or_else(|| upstream.and_then(|u| u.expected_country.as_deref())),
            timezone: cached_egress.as_ref().and_then(|e| e.timezone.as_deref()),
            region: cached_egress.as_ref().and_then(|e| e.region.as_deref()),
            city: cached_egress.as_ref().and_then(|e| e.city.as_deref()),
        };
        let resolved_overrides =
            post_launch_overrides_for_geo(&profile.settings, identity, proxy_geo);
        let _ = hollow_profile::write_fingerprint_spec_at(
            &self.data_root,
            &profile.id,
            &FingerprintSpec::from_overrides(&resolved_overrides),
        );
        let is_mobile = resolved_overrides.user_agent.as_deref().is_some_and(|ua| {
            let l = ua.to_ascii_lowercase();
            l.contains("android")
                || l.contains("iphone")
                || l.contains("ipad")
                || l.contains("ipod")
                || l.contains("mobile")
        });
        let _ = hollow_profile::apply_fingerprint_prefs(
            &self.user_data_dir(&profile.id),
            resolved_overrides.accept_languages.as_deref(),
            is_mobile,
        );
        let tap = self.overlay_tap(profile).await;
        let copilot = self.copilot_tap(profile).await;
        // In `Injected` mode, attach `supervise_with_copilot_and_mode` directly
        // without opening a throwaway validation session first—otherwise closing
        // that validation session asynchronously triggers `EmulationAgent::Disable()`
        // in Chromium and reverts `navigator.platform` right after `supervise` runs.
        //
        // In `Native` mode (`EngineKind::Hollow`), `fingerprint.json` was loaded
        // into the C++ `ConfigStore` once at process startup. If `verify_native`
        // detects that the user hot-switched blueprints while the browser is
        // already open, seamlessly promote this live session to `OverrideMode::Injected`
        // so open tabs immediately adopt the new blueprint without losing tabs,
        // while the next cold launch uses `OverrideMode::Native` from disk.
        let watch_res = match effective_mode {
            hollow_gateway::OverrideMode::Injected => {
                if !hollow_gateway::has_any(&resolved_overrides)
                    && tap.is_none()
                    && copilot.is_none()
                {
                    Ok(None)
                } else {
                    hollow_gateway::supervise_with_copilot_and_mode(
                        port,
                        &resolved_overrides,
                        tap.as_ref(),
                        copilot.as_ref(),
                        effective_mode,
                    )
                    .await
                    .map(Some)
                    .map_err(|e| e.to_string())
                }
            }
            hollow_gateway::OverrideMode::Native => {
                match apply_identity_overrides(
                    port,
                    &resolved_overrides,
                    effective_mode,
                    tap.as_ref(),
                    copilot.as_ref(),
                    attach_timeout,
                )
                .await
                {
                    Ok(w) => Ok(w),
                    Err(native_mismatch) => {
                        tracing::info!(
                            profile = %profile.id,
                            reason = %native_mismatch,
                            "live Hollow engine ConfigStore differs after hot-switch; applying updated blueprint over CDP until next relaunch"
                        );
                        effective_mode = hollow_gateway::OverrideMode::Injected;
                        hollow_gateway::supervise_with_copilot_and_mode(
                            port,
                            &resolved_overrides,
                            tap.as_ref(),
                            copilot.as_ref(),
                            effective_mode,
                        )
                        .await
                        .map(Some)
                        .map_err(|e| e.to_string())
                    }
                }
            }
        };
        let watch = match watch_res {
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

        let expected_os = infer_expected_os(&resolved_overrides, identity);
        let headless_expected = profile.settings.headless;
        let fingerprint_applied_by = effective_mode.applied_by(&resolved_overrides);
        if in_process {
            if let Some(tracked) = self.running.lock().await.get_mut(&profile.id) {
                tracked.expected_os = expected_os;
                tracked.headless_expected = headless_expected;
                tracked.override_mode = effective_mode;
                tracked.fingerprint_applied_by = fingerprint_applied_by;
                tracked._watch = watch;
            }
        } else if let Some(w) = watch {
            self.foreign_watches.lock().await.insert(profile.id, w);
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
        } else {
            let _ = hollow_profile::apply_homepage_prefs(&req.user_data_dir, "about:blank");
        }
        if let Some((w, h)) = req.window {
            if !req.settings.headless {
                if let Err(e) = hollow_profile::apply_window_prefs(&req.user_data_dir, w, h) {
                    tracing::warn!(%e, "could not write window_placement Preferences");
                }
            }
        }
        let downloads_dir = req
            .user_data_dir
            .parent()
            .unwrap_or(&req.user_data_dir)
            .join("task-downloads");
        if let Err(e) = hollow_profile::apply_download_prefs(&req.user_data_dir, &downloads_dir) {
            tracing::warn!(%e, "could not write download.default_directory Preferences");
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
        self.foreign_watches.lock().await.remove(id);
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

    /// Bring a headed browser to the front, or relaunch a headless profile
    /// headed for this session without changing the saved setting.
    pub async fn open_window(
        &self,
        profile: &Profile,
        upstream: Option<&hollow_core::ProxyConfig>,
        identity: Option<&GeoIdentity>,
    ) -> Result<OpenWindowView, LaunchError> {
        let id = profile.id;
        let (pid, headless) = {
            let running = self.running.lock().await;
            match running.get(&id) {
                Some(t) => (t.instance.pid, t.headless_expected),
                None => {
                    return Ok(OpenWindowView {
                        mode: "not_running".into(),
                        headless: profile.settings.headless,
                        pid: None,
                    });
                }
            }
        };
        if !headless {
            if let Some(pid) = pid {
                activate_pid(pid);
            }
            return Ok(OpenWindowView {
                mode: "activated".into(),
                headless: false,
                pid,
            });
        }
        // Headless: stop and relaunch headed on the same profile data, without
        // writing the saved headless setting.
        self.stop(&id).await?;
        let mut headed = profile.clone();
        headed.settings.headless = false;
        self.launch(&headed, upstream, identity, false).await?;
        let pid = self
            .running
            .lock()
            .await
            .get(&id)
            .and_then(|t| t.instance.pid);
        Ok(OpenWindowView {
            mode: "relaunched_headed".into(),
            headless: false,
            pid,
        })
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

    /// Clamps any currently running (including cross-process leased) non-headless
    /// browser windows so they fit cleanly within the host display's work area.
    pub async fn fit_running_windows_to_screen(&self) {
        let ports = self.running_ports().await;
        for (id, port) in ports {
            hollow_gateway::fit_browser_windows_to_host_screen(port).await;
            let udd = self.user_data_dir(&id);
            let work = hollow_profile::resolve_profile_work_area(&udd);
            let prefs_path = udd.join("Default").join("Preferences");
            if let Ok(bytes) = std::fs::read(&prefs_path) {
                if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                    if let Some(wp) = val.pointer("/browser/window_placement") {
                        let l = wp.get("left").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                        let t = wp.get("top").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                        let r = wp.get("right").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                        let b = wp.get("bottom").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                        let cw = (r - l).max(320) as u32;
                        let ch = (b - t).max(480) as u32;
                        if work.overflows(l, t, cw, ch) {
                            let _ = hollow_profile::apply_window_prefs(&udd, cw, ch);
                        }
                    }
                }
            }
        }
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
            LaunchError::NoHollowEngine => "no_hollow_engine",
            LaunchError::Engine(_) => "engine",
            LaunchError::Proxy(_) => "proxy",
            LaunchError::AlreadyRunning => "already_running",
            LaunchError::ForeignLease(_) => "foreign_lease",
            LaunchError::ProxyRequired => "proxy_required",
            LaunchError::GeoMismatch(_) => "geo_mismatch",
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
mod proxy_lifetime_tests;
#[cfg(test)]
pub(crate) mod tests;
