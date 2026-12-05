//! Engine discovery and launch-argument construction.
//!
//! Three engine kinds are supported. `System` drives an already-installed
//! browser, which keeps the download footprint at zero but drifts as the user
//! updates. `Vendored` points at a pinned stock binary under the data root,
//! which is reproducible but relies on CDP/JS overrides. `Hollow` points at
//! Hollow's native fingerprinting Chromium fork identified by a
//! `hollow-engine.json` marker beside the binary, applying `fingerprint.json`
//! natively before any page script runs. All are opt-in per install; nothing
//! is downloaded implicitly.

use std::path::{Path, PathBuf};

/// Marker file placed inside `<data_root>/engines/<version>/` by a Hollow
/// engine fork build.
pub const HOLLOW_ENGINE_MARKER: &str = "hollow-engine.json";

/// Metadata stored inside [`HOLLOW_ENGINE_MARKER`] describing a Hollow fork.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HollowEngineManifest {
    /// Fork release identifier, e.g. `"hollow.1"`.
    pub fork: String,
    /// `FingerprintSpec` schema version this engine build reads.
    /// Must equal [`hollow_core::FINGERPRINT_SPEC_VERSION`].
    pub spec_schema: u32,
    /// Upstream Chromium milestone/version, e.g. `"146.0.7680.31"`.
    pub chromium: String,
}

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("no browser engine found: looked in {searched:?}")]
    NotFound { searched: Vec<PathBuf> },

    #[error("engine at {path} is not executable")]
    NotExecutable { path: PathBuf },

    #[error("vendored engine directory {0} is empty")]
    EmptyVendoredDir(PathBuf),

    #[error("hollow engine marker at {path} is unreadable: {reason}")]
    InvalidHollowMarker { path: PathBuf, reason: String },

    #[error(
        "hollow engine at {path} expects fingerprint spec schema v{found}, \
         but this build requires v{expected}"
    )]
    UnsupportedSpecSchema {
        path: PathBuf,
        found: u32,
        expected: u32,
    },

    #[error(
        "profile requires the Hollow engine fork, but no Hollow engine is installed under \
         {engines_dir} (install one with `just fetch-hollow-engine` or switch this profile \
         to the standard vendored engine)"
    )]
    NoHollowEngine { engines_dir: PathBuf },

    #[error("io error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    /// The engine binary is not inside a macOS `.app`, so there is no bundle
    /// to rename. A bare vendored executable is the case this happens for.
    #[error("{path} is not inside a .app bundle, so it cannot be branded")]
    NotABundle { path: PathBuf },

    /// Building the per-profile copy failed, with what the copy step said.
    #[error("branding {path}: {message}")]
    Branding { path: PathBuf, message: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineKind {
    /// An installed browser on the host.
    System,
    /// A pinned stock binary under `<data_root>/engines/`.
    Vendored,
    /// Hollow's native fingerprinting Chromium fork (`hollow-engine.json` present).
    Hollow,
}

impl Engine {
    /// Where a system browser is found on macOS, in preference order.
    #[cfg(target_os = "macos")]
    const SYSTEM_CANDIDATES: &'static [(&'static str, &'static str)] = &[
        (
            "Google Chrome",
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        ),
        (
            "Chromium",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
        ),
        (
            "Brave Browser",
            "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
        ),
        (
            "Microsoft Edge",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        ),
    ];

    /// Where a system browser is found on Linux/other Unix hosts.
    #[cfg(all(unix, not(target_os = "macos")))]
    const SYSTEM_CANDIDATES: &'static [(&'static str, &'static str)] = &[
        ("Google Chrome", "/usr/bin/google-chrome"),
        ("Google Chrome", "/usr/bin/google-chrome-stable"),
        ("Chromium", "/usr/bin/chromium"),
        ("Chromium", "/usr/bin/chromium-browser"),
        ("Brave Browser", "/usr/bin/brave-browser"),
        ("Microsoft Edge", "/usr/bin/microsoft-edge"),
    ];

    /// Finds an installed browser.
    ///
    /// Returns the first candidate that exists and is executable. Searched
    /// paths are reported in the error so a user on an unusual setup can see
    /// what was tried.
    #[cfg(unix)]
    pub fn discover_system() -> Result<Self, EngineError> {
        let mut searched = Vec::new();
        for (name, path) in Self::SYSTEM_CANDIDATES {
            let p = PathBuf::from(path);
            if p.exists() {
                if is_executable(&p) {
                    return Ok(Self {
                        kind: EngineKind::System,
                        name: (*name).to_string(),
                        binary: p,
                    });
                }
                return Err(EngineError::NotExecutable { path: p });
            }
            searched.push(p);
        }
        Err(EngineError::NotFound { searched })
    }

    /// Finds an installed Chromium-based browser on Windows.
    #[cfg(windows)]
    pub fn discover_system() -> Result<Self, EngineError> {
        let mut roots: Vec<PathBuf> = Vec::new();
        for key in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Some(val) = std::env::var_os(key) {
                let p = PathBuf::from(val);
                if !p.as_os_str().is_empty() && !roots.contains(&p) {
                    roots.push(p);
                }
            }
        }
        let rel_candidates: &[(&str, &str)] = &[
            ("Google Chrome", r"Google\Chrome\Application\chrome.exe"),
            ("Microsoft Edge", r"Microsoft\Edge\Application\msedge.exe"),
            (
                "Brave Browser",
                r"BraveSoftware\Brave-Browser\Application\brave.exe",
            ),
            ("Chromium", r"Chromium\Application\chrome.exe"),
        ];
        let mut searched = Vec::new();
        for (name, rel) in rel_candidates {
            for root in &roots {
                let p = root.join(rel);
                if p.is_file() {
                    return Ok(Self {
                        kind: EngineKind::System,
                        name: (*name).to_string(),
                        binary: p,
                    });
                }
                searched.push(p);
            }
        }
        Err(EngineError::NotFound { searched })
    }

    /// Resolves a vendored engine pinned at `version`.
    ///
    /// Accepts both layouts a vendored engine arrives in:
    ///
    /// * a bare executable directly in the directory,
    /// * a macOS `.app` bundle, where the real binary is at
    ///   `Foo.app/Contents/MacOS/Foo`, and
    /// * that same bundle one level down, as `chrome-mac-arm64/Foo.app`.
    ///
    /// The bundle case is not optional on macOS: Chrome cannot be run from a
    /// copied-out binary, because it resolves its framework and resource paths
    /// relative to the bundle. So the zip has to be extracted with the `.app`
    /// intact, which means the binary ends up several directories deep and a
    /// one-level scan would report the engine directory as empty.
    ///
    /// The one-level-deep case is the shape a Chrome-for-Testing archive has
    /// when it is extracted in place, which is the natural thing to do and so the
    /// one that will actually be there. The fetch step normalises it, but a
    /// directory someone unpacked by hand should not silently read as empty.
    pub fn vendored(data_root: &Path, version: &str) -> Result<Self, EngineError> {
        let dir = data_root.join("engines").join(version);
        let entries = std::fs::read_dir(&dir)
            .map_err(|source| EngineError::Io {
                path: dir.clone(),
                source,
            })?
            .flatten()
            .map(|e| e.path())
            .collect::<Vec<_>>();
        let found = entries.iter().find_map(|e| vendored_binary(e)).or_else(|| {
            // Second pass: one level down, for an archive extracted in place.
            entries
                .iter()
                .filter(|p| p.is_dir())
                .flat_map(|d| std::fs::read_dir(d).ok().into_iter().flatten().flatten())
                .filter_map(|e| vendored_binary(&e.path()))
                .next()
        });
        let Some(binary) = found else {
            return Err(EngineError::EmptyVendoredDir(dir));
        };
        if let Some(marker) = read_hollow_marker(&dir, &entries)? {
            return Ok(Self {
                kind: EngineKind::Hollow,
                name: format!("hollow-engine {version} ({})", marker.fork),
                binary,
            });
        }
        Ok(Self {
            kind: EngineKind::Vendored,
            name: format!("hollow-engine {version}"),
            binary,
        })
    }

    /// Reads the pinned engine version from `<data_root>/engines/current`, if set.
    pub fn pinned_version(data_root: &Path) -> Option<String> {
        let s = std::fs::read_to_string(data_root.join("engines").join("current")).ok()?;
        s.lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#'))
            .map(str::to_string)
    }

    /// Discovers a Hollow engine fork under `<data_root>/engines/`.
    ///
    /// Checks `<data_root>/engines/current` first; if the pin is not a Hollow
    /// fork, scans `<data_root>/engines/*` (newest lexicographical version
    /// first) for a directory carrying a valid [`HOLLOW_ENGINE_MARKER`].
    /// Refuses loudly on schema mismatch or missing fork.
    pub fn discover_hollow(data_root: &Path) -> Result<Self, EngineError> {
        let engines_dir = data_root.join("engines");
        if let Some(pinned) = Self::pinned_version(data_root) {
            let dir = engines_dir.join(&pinned);
            if find_hollow_marker_path(&dir).is_some() {
                return Self::vendored(data_root, &pinned);
            }
        }
        if let Ok(read_dir) = std::fs::read_dir(&engines_dir) {
            let mut versions: Vec<String> = read_dir
                .flatten()
                .filter(|e| e.path().is_dir())
                .filter_map(|e| e.file_name().into_string().ok())
                .collect();
            versions.sort_by(|a, b| b.cmp(a));
            for version in versions {
                let dir = engines_dir.join(&version);
                if find_hollow_marker_path(&dir).is_some() {
                    return Self::vendored(data_root, &version);
                }
            }
        }
        Err(EngineError::NoHollowEngine { engines_dir })
    }

    /// Inspects `<data_root>/engines/` for an installed Hollow engine fork,
    /// returning `(version, manifest, binary_path)` when present (checking
    /// `engines/current` first, then newest lexicographical version directory).
    pub fn inspect_installed_hollow(
        data_root: &Path,
    ) -> Result<Option<(String, HollowEngineManifest, PathBuf)>, EngineError> {
        let engines_dir = data_root.join("engines");
        let inspect_version = |version: &str| -> Result<
            Option<(String, HollowEngineManifest, PathBuf)>,
            EngineError,
        > {
            let dir = engines_dir.join(version);
            if find_hollow_marker_path(&dir).is_none() {
                return Ok(None);
            }
            let engine = Self::vendored(data_root, version)?;
            let entries: Vec<PathBuf> = std::fs::read_dir(&dir)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .collect();
            let manifest =
                read_hollow_marker(&dir, &entries)?.ok_or_else(|| EngineError::NoHollowEngine {
                    engines_dir: engines_dir.clone(),
                })?;
            Ok(Some((version.to_string(), manifest, engine.binary)))
        };

        if let Some(pinned) = Self::pinned_version(data_root) {
            if let Some(hit) = inspect_version(&pinned)? {
                return Ok(Some(hit));
            }
        }
        if let Ok(read_dir) = std::fs::read_dir(&engines_dir) {
            let mut versions: Vec<String> = read_dir
                .flatten()
                .filter(|e| e.path().is_dir())
                .filter_map(|e| e.file_name().into_string().ok())
                .collect();
            versions.sort_by(|a, b| b.cmp(a));
            for version in versions {
                if let Some(hit) = inspect_version(&version)? {
                    return Ok(Some(hit));
                }
            }
        }
        Ok(None)
    }

    /// Discovers a stock (non-Hollow) Chrome for Testing / Chromium engine
    /// under `<data_root>/engines/`, falling back to `discover_system()` when
    /// `require_vendored` is `false`.
    pub fn discover_stock(data_root: &Path, require_vendored: bool) -> Result<Self, EngineError> {
        let engines_dir = data_root.join("engines");
        if let Some(pinned) = Self::pinned_version(data_root) {
            let dir = engines_dir.join(&pinned);
            if find_hollow_marker_path(&dir).is_none() {
                if let Ok(engine) = Self::vendored(data_root, &pinned) {
                    if engine.kind != EngineKind::Hollow {
                        return Ok(engine);
                    }
                }
            }
        }
        if let Ok(read_dir) = std::fs::read_dir(&engines_dir) {
            let mut versions: Vec<String> = read_dir
                .flatten()
                .filter(|e| e.path().is_dir())
                .filter_map(|e| e.file_name().into_string().ok())
                .collect();
            versions.sort_by(|a, b| b.cmp(a));
            for version in versions {
                let dir = engines_dir.join(&version);
                if find_hollow_marker_path(&dir).is_none() {
                    if let Ok(engine) = Self::vendored(data_root, &version) {
                        if engine.kind != EngineKind::Hollow {
                            return Ok(engine);
                        }
                    }
                }
            }
        }
        if require_vendored {
            return Err(EngineError::NotFound {
                searched: vec![engines_dir],
            });
        }
        Self::discover_system()
    }

    /// Discovers the best available engine when no explicit engine choice is
    /// specified: pinned Hollow -> Vendored -> System.
    pub fn discover(data_root: &Path) -> Result<Self, EngineError> {
        if let Some(pinned) = Self::pinned_version(data_root) {
            return Self::vendored(data_root, &pinned);
        }
        match Self::discover_hollow(data_root) {
            Ok(engine) => Ok(engine),
            Err(EngineError::NoHollowEngine { .. }) => Self::discover_system(),
            Err(e) => Err(e),
        }
    }

    /// Builds the command line for a profile.
    ///
    /// The flags that matter for isolation:
    /// - `--user-data-dir` gives each profile its own cookie jar, cache, and
    ///   local storage. This is the single most important flag: without it
    ///   profiles share state and the whole model collapses.
    /// - `--remote-debugging-port` exposes CDP, which the automation layer needs.
    /// - `--no-first-run` and `--no-default-browser-check` suppress prompts
    ///   that would otherwise block in a headless context.
    /// - `--proxy-server` and `--host-resolver-rules` are added only when
    ///   [`LaunchOptions::proxy_server`] is set; see [`LaunchOptions`] for why
    ///   the resolver rule matters as much as the proxy flag.
    /// - A proxied launch also disables non-proxied UDP (WebRTC ICE) and QUIC.
    ///   Both are the browser's own UDP sockets, which no SOCKS5 CONNECT can
    ///   carry, and WebRTC in particular hands the host's real address to the
    ///   page - a leak that looks correct from the outside because the HTTP
    ///   traffic really is proxied.
    pub fn launch_args(&self, opts: &LaunchOptions<'_>) -> Vec<String> {
        let mut args = vec![
            format!("--user-data-dir={}", opts.user_data_dir.display()),
            format!("--remote-debugging-port={}", opts.debug_port),
            "--remote-debugging-address=127.0.0.1".into(),
            "--no-first-run".into(),
            "--no-default-browser-check".into(),
            // Suppress the infobar that would otherwise reveal automation.
            "--disable-infobars".into(),
            // Prevent macOS Keychain ("Chrome Safe Storage" / "Google Chrome
            // for Testing Safe Storage") modal prompts and OSCrypt stalls that
            // block NetworkService initialization across isolated profiles.
            "--use-mock-keychain".into(),
            "--password-store=basic".into(),
            // Chrome for Testing 157 enables JXLImageFormat by default, which
            // injects `image/jxl` into the HTTP Accept header and drops
            // AmIUnique Accept similarity to 0.39%. Disabling it restores
            // standard stable Chrome Accept headers.
            "--disable-features=JXLImageFormat".into(),
        ];
        if let Some(proxy) = opts.proxy_server {
            args.push(format!("--proxy-server={proxy}"));
            // Delegating resolution to the proxy. Without this, Chrome can
            // resolve a hostname itself and the query goes to the host's
            // resolver - which means the real network learns the name being
            // visited even though the traffic itself is proxied. That is a DNS
            // leak, and it defeats most of what the proxy is for. Loopback is
            // excluded so CDP and local dev servers still work.
            args.push(format!("--host-resolver-rules={HOST_RESOLVER_RULES}"));
            // The two paths where Chrome opens its own UDP socket, and the one
            // hole the flags above cannot close: a resolver rule governs names,
            // and a proxy setting governs TCP.
            //
            // WebRTC ICE gathers host candidates over UDP from the host's own
            // address and hands them to the page, so a proxied profile can
            // still reveal the real IP through a STUN request. QUIC is UDP too,
            // and whether Chrome uses it behind a SOCKS5 proxy depends on
            // browser internals - our endpoint answers CONNECT and nothing
            // else, so it can carry no UDP regardless. Disabling both makes the
            // guarantee a property of the command line rather than of Chrome's
            // version.
            //
            // Both are ordinary arguments, not reserved ones: a user who wants
            // WebRTC can put the same flag in `extra_args`, which is applied
            // after these and wins, because Chrome reads the last occurrence.
            args.push("--force-webrtc-ip-handling-policy=disable_non_proxied_udp".into());
            args.push("--disable-quic".into());
        }
        if let Some((w, h)) = opts.window {
            args.push(format!("--window-size={w},{h}"));
        }

        // User-configurable settings, applied after the isolation flags so a
        // person can change them without touching anything above. `validate`
        // has already refused the reserved ones, and they are filtered again
        // here rather than trusted - this is the last point before a command
        // line, so it is the right place for the last check.
        // `None` means the shipped defaults — same as passing
        // `BrowserSettings::default()` (see omitting_settings test).
        let default_settings = hollow_core::BrowserSettings::default();
        args.extend(self.settings_args(opts.settings.unwrap_or(&default_settings)));

        // Comma-separated, not repeated: Chrome reads the last `--load-extension`
        // it sees and ignores earlier ones, so repeating the flag would silently
        // drop every extension but the last.
        if !opts.extensions.is_empty() {
            let joined = opts
                .extensions
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(",");
            args.push(format!("--load-extension={joined}"));
        }

        // Native fingerprint contract: passed ONLY to `EngineKind::Hollow`, as
        // a file path (never a raw User-Agent or identity string on the command
        // line, preserving the process-table visibility invariant).
        if self.kind == EngineKind::Hollow {
            if let Some(spec_path) = opts.fingerprint_spec {
                args.push(format!("--hollow-fingerprint={}", spec_path.display()));
            }
        }

        if let Some(url) = opts.initial_url {
            args.push(url.to_string());
        }
        args
    }

    /// The command-line flags implied by a profile's settings.
    ///
    /// Only settings that are genuinely launch-time appear here. A user agent,
    /// an accept-language, a timezone and the notification permission are
    /// applied over CDP after attach, via
    /// [`hollow_core::BrowserSettings::post_launch_overrides`], and are
    /// deliberately not turned into flags:
    ///
    /// - A user agent on the command line is readable by every other process
    ///   on the machine through the process table.
    /// - `--lang` does not do the job. It was tried and measured: on Chrome 153
    ///   it left the `Accept-Language` header exactly as the host had it. A flag
    ///   that silently does nothing is worse than no flag, because the setting
    ///   looks like it is working.
    fn settings_args(&self, settings: &hollow_core::BrowserSettings) -> Vec<String> {
        let mut out = Vec::new();

        if settings.headless {
            out.push("--headless=new".into());
        }
        if settings.hide_automation {
            out.push("--disable-blink-features=AutomationControlled".into());
        }
        if let Some(url) = &settings.homepage {
            out.push(format!("--homepage={url}"));
        }

        for arg in &settings.extra_args {
            if hollow_core::browser::is_reserved_arg(arg) {
                tracing::debug!(arg, "dropped a reserved extra argument at launch");
                continue;
            }
            out.push(arg.clone());
        }

        out
    }
}

/// Resolver rules that forbid Chrome from resolving anything itself.
///
/// `MAP * ~NOTFOUND` makes every lookup fail locally, so a name is instead
/// carried in the SOCKS5 CONNECT and resolved by the proxy.
///
/// The `EXCLUDE` entries are not optional. Chrome resolves the *proxy server's*
/// own address through this same resolver, so a rule set that excludes only the
/// name `localhost` also blocks the literal `127.0.0.1` our local endpoint is
/// bound to. The result is `net::ERR_PROXY_CONNECTION_FAILED` on every request:
/// the proxy is up, but the browser cannot reach the thing that proxies for it.
/// Both spellings of loopback have to be excluded.
pub const HOST_RESOLVER_RULES: &str =
    "MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE 127.0.0.1, EXCLUDE ::1";

/// What a launch needs to know.
///
/// A struct rather than a positional list: this already had five parameters
/// before the proxy flag was added, and a sixth would make every call site a
/// row of `None`s with no way to tell which `None` was which.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchOptions<'a> {
    /// The profile's `--user-data-dir`. Each profile must get its own.
    pub user_data_dir: &'a Path,
    /// Port for CDP.
    pub debug_port: u16,
    pub initial_url: Option<&'a str>,
    /// `(width, height)`, when the caller wants a specific window size.
    pub window: Option<(u32, u32)>,
    /// A local SOCKS5 endpoint, e.g. `socks5://127.0.0.1:41234`.
    ///
    /// This is always a loopback endpoint owned by `hollow-proxy`, never a
    /// remote upstream. Chrome cannot attach credentials, and putting them in
    /// a URL here would put them in the process command line where anything able
    /// to read the process table can see them. The proxy crate holds the real
    /// upstream and its credentials instead.
    pub proxy_server: Option<&'a str>,
    /// Per-profile browser settings. Omitted means the shipped defaults.
    pub settings: Option<&'a hollow_core::BrowserSettings>,
    /// Unpacked extensions to load, as absolute directory paths.
    ///
    /// Separate from `settings` because these are Hollow's own, and because
    /// putting a path in a user-settable list would let a profile point
    /// `--load-extension` at an arbitrary directory, which is a code-execution
    /// primitive: Chrome executes whatever `manifest.json` it finds there.
    pub extensions: &'a [PathBuf],
    /// Path to the profile's `fingerprint.json` contract.
    ///
    /// Emitted as `--hollow-fingerprint=<path>` only when `Engine::kind` is
    /// [`EngineKind::Hollow`]; stock `System`/`Vendored` engines ignore it.
    pub fingerprint_spec: Option<&'a Path>,
}

impl<'a> LaunchOptions<'a> {
    /// The minimum: an isolated data dir and a CDP port.
    pub fn new(user_data_dir: &'a Path, debug_port: u16) -> Self {
        Self {
            user_data_dir,
            debug_port,
            initial_url: None,
            window: None,
            proxy_server: None,
            settings: None,
            extensions: &[],
            fingerprint_spec: None,
        }
    }

    pub fn initial_url(mut self, url: &'a str) -> Self {
        self.initial_url = Some(url);
        self
    }

    pub fn window(mut self, width: u32, height: u32) -> Self {
        self.window = Some((width, height));
        self
    }

    pub fn proxy_server(mut self, proxy: &'a str) -> Self {
        self.proxy_server = Some(proxy);
        self
    }

    /// Applies a profile's browser settings.
    pub fn settings(mut self, settings: &'a hollow_core::BrowserSettings) -> Self {
        self.settings = Some(settings);
        self
    }

    /// Loads the given unpacked extension directories.
    pub fn extensions(mut self, extensions: &'a [PathBuf]) -> Self {
        self.extensions = extensions;
        self
    }

    /// Supplies the path to the profile's launch-time `fingerprint.json`.
    pub fn fingerprint_spec(mut self, path: &'a Path) -> Self {
        self.fingerprint_spec = Some(path);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Engine {
    pub kind: EngineKind,
    pub name: String,
    pub binary: PathBuf,
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(windows)]
fn is_executable(p: &Path) -> bool {
    p.is_file()
        && p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
            e.eq_ignore_ascii_case("exe")
                || e.eq_ignore_ascii_case("bat")
                || e.eq_ignore_ascii_case("cmd")
        })
}

/// The browser binary inside one entry of a vendored engine directory, if that
/// entry is one.
///
/// Recognises bare executables, Windows `chrome.exe` inside a top-level folder
/// (e.g. `chrome-win64/chrome.exe`), and macOS `.app` bundles. An unrestricted
/// recursive search would pick helper executables inside Chrome bundles.
fn vendored_binary(entry: &Path) -> Option<PathBuf> {
    // A bare executable, the layout a single-file Chromium build uses.
    if entry.is_file() && is_executable(entry) {
        return Some(entry.to_path_buf());
    }

    // A Windows Chrome-for-Testing folder: `chrome-win64/chrome.exe` or `<dir>/chrome.exe`.
    if entry.is_dir() {
        for exe in ["chrome.exe", "msedge.exe", "brave.exe"] {
            let candidate = entry.join(exe);
            if candidate.is_file() && is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }

    // A macOS bundle: Foo.app/Contents/MacOS/Foo, where the inner name is the
    // outer name without the extension. Checked by exact name rather than by
    // taking whatever is in MacOS/, because a bundle can carry more than one
    // and only the matching one is the browser.
    let name = entry.file_name()?.to_str()?;
    let stem = name.strip_suffix(".app")?;
    let inner = entry.join("Contents").join("MacOS").join(stem);
    (inner.is_file() && is_executable(&inner)).then_some(inner)
}

/// Locates [`HOLLOW_ENGINE_MARKER`] directly under `dir`, or one directory
/// level down (for archives unpacked inside a platform subdirectory).
fn find_hollow_marker_path(dir: &Path) -> Option<PathBuf> {
    let direct = dir.join(HOLLOW_ENGINE_MARKER);
    if direct.is_file() {
        return Some(direct);
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            let nested = p.join(HOLLOW_ENGINE_MARKER);
            if nested.is_file() {
                return Some(nested);
            }
        }
    }
    None
}

/// Reads and validates [`HOLLOW_ENGINE_MARKER`] when present in `dir` or one
/// level down inside `entries`.
///
/// Refuses a fork whose `spec_schema` differs from
/// [`hollow_core::FINGERPRINT_SPEC_VERSION`] so a stale fork can never
/// half-apply a fingerprint contract.
fn read_hollow_marker(
    dir: &Path,
    entries: &[PathBuf],
) -> Result<Option<HollowEngineManifest>, EngineError> {
    let direct = dir.join(HOLLOW_ENGINE_MARKER);
    let marker_path = if direct.is_file() {
        Some(direct)
    } else {
        entries
            .iter()
            .filter(|p| p.is_dir())
            .map(|d| d.join(HOLLOW_ENGINE_MARKER))
            .find(|p| p.is_file())
    };
    let Some(path) = marker_path else {
        return Ok(None);
    };
    let raw = std::fs::read_to_string(&path).map_err(|source| EngineError::Io {
        path: path.clone(),
        source,
    })?;
    let manifest: HollowEngineManifest =
        serde_json::from_str(&raw).map_err(|e| EngineError::InvalidHollowMarker {
            path: path.clone(),
            reason: e.to_string(),
        })?;
    if manifest.fork.trim().is_empty() {
        return Err(EngineError::InvalidHollowMarker {
            path,
            reason: "`fork` must not be empty".into(),
        });
    }
    if manifest.chromium.trim().is_empty() {
        return Err(EngineError::InvalidHollowMarker {
            path,
            reason: "`chromium` must not be empty".into(),
        });
    }
    if manifest.spec_schema != hollow_core::FINGERPRINT_SPEC_VERSION {
        return Err(EngineError::UnsupportedSpecSchema {
            path,
            found: manifest.spec_schema,
            expected: hollow_core::FINGERPRINT_SPEC_VERSION,
        });
    }
    Ok(Some(manifest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> Engine {
        Engine {
            kind: EngineKind::System,
            name: "test".into(),
            binary: PathBuf::from("/bin/true"),
        }
    }

    fn flag<'a>(args: &'a [String], prefix: &str) -> Option<&'a str> {
        args.iter()
            .find(|a| a.starts_with(prefix))
            .map(|s| s.trim_start_matches(prefix))
    }

    #[test]
    fn launch_args_isolate_user_data_dir() {
        let args = engine().launch_args(&LaunchOptions::new(Path::new("/tmp/p1"), 9222));
        let udd = args
            .iter()
            .find(|a| a.starts_with("--user-data-dir"))
            .unwrap();
        assert_eq!(udd, "--user-data-dir=/tmp/p1");
    }

    #[test]
    fn distinct_profiles_get_distinct_data_dirs() {
        let a = engine().launch_args(&LaunchOptions::new(Path::new("/tmp/a"), 9222));
        let b = engine().launch_args(&LaunchOptions::new(Path::new("/tmp/b"), 9223));
        assert_ne!(a[0], b[0]);
        assert_ne!(a[1], b[1]);
    }

    #[test]
    fn debug_port_is_passed_through() {
        let args = engine().launch_args(&LaunchOptions::new(Path::new("/tmp/p"), 34567));
        assert!(args.contains(&"--remote-debugging-port=34567".to_string()));
    }

    #[test]
    fn launch_args_suppress_keychain_prompts() {
        let args = engine().launch_args(&LaunchOptions::new(Path::new("/tmp/p"), 9222));
        assert!(args.contains(&"--use-mock-keychain".to_string()));
        assert!(args.contains(&"--password-store=basic".to_string()));
    }

    #[test]
    fn no_extensions_means_no_flag() {
        let args = engine().launch_args(&LaunchOptions::new(Path::new("/tmp/p"), 9222));
        assert!(
            !args.iter().any(|a| a.starts_with("--load-extension")),
            "an empty extension list must not emit the flag"
        );
    }

    #[test]
    fn extensions_are_passed_as_one_comma_separated_flag() {
        let dirs = vec![PathBuf::from("/tmp/theme"), PathBuf::from("/tmp/other")];
        let args =
            engine().launch_args(&LaunchOptions::new(Path::new("/tmp/p"), 9222).extensions(&dirs));
        let flags: Vec<_> = args
            .iter()
            .filter(|a| a.starts_with("--load-extension"))
            .collect();
        assert_eq!(flags.len(), 1, "Chrome honours only the last flag");
        assert_eq!(flags[0], "--load-extension=/tmp/theme,/tmp/other");
    }

    #[test]
    fn url_is_last_arg_so_it_is_not_parsed_as_a_flag() {
        let opts = LaunchOptions::new(Path::new("/tmp/p"), 9222).initial_url("https://example.com");
        let args = engine().launch_args(&opts);
        assert_eq!(args.last().unwrap(), "https://example.com");
    }

    #[test]
    fn window_size_is_optional() {
        let with = LaunchOptions::new(Path::new("/tmp/p"), 9222).window(1200, 800);
        assert!(engine()
            .launch_args(&with)
            .contains(&"--window-size=1200,800".to_string()));
        let without = LaunchOptions::new(Path::new("/tmp/p"), 9222);
        let args = engine().launch_args(&without);
        assert!(!args.iter().any(|a| a.starts_with("--window-size")));
    }

    /// No proxy configured means no proxy flag. Critically, no resolver rule
    /// either: the rule only makes sense alongside a proxy to delegate to, and
    /// applying it alone would break all name resolution.
    #[test]
    fn no_proxy_flag_is_emitted_without_a_proxy() {
        let args = engine().launch_args(&LaunchOptions::new(Path::new("/tmp/p"), 9222));
        assert_eq!(flag(&args, "--proxy-server="), None);
        assert_eq!(flag(&args, "--host-resolver-rules="), None);
    }

    #[test]
    fn proxy_server_is_passed_through() {
        let opts =
            LaunchOptions::new(Path::new("/tmp/p"), 9222).proxy_server("socks5://127.0.0.1:45001");
        let args = engine().launch_args(&opts);
        assert_eq!(
            flag(&args, "--proxy-server="),
            Some("socks5://127.0.0.1:45001")
        );
    }

    /// A proxied profile must not let Chrome resolve names itself. If it did,
    /// the host's resolver would see every hostname being visited - a DNS leak
    /// that hands the browsing history to the local network even though the
    /// traffic is proxied.
    #[test]
    fn a_proxied_launch_forbids_local_dns() {
        let opts =
            LaunchOptions::new(Path::new("/tmp/p"), 9222).proxy_server("socks5://127.0.0.1:45001");
        let args = engine().launch_args(&opts);
        let rules = flag(&args, "--host-resolver-rules=")
            .expect("a proxied launch must set resolver rules");
        assert!(
            rules.contains("~NOTFOUND"),
            "Chrome must be forbidden from resolving: {rules}"
        );
    }

    /// The rules must exempt loopback, and they must exempt the *IP literal* as
    /// well as the name. Chrome resolves its own proxy server's address through
    /// this resolver, so excluding only `localhost` makes the browser unable to
    /// reach the proxy that is bound to `127.0.0.1` - every request fails with
    /// `ERR_PROXY_CONNECTION_FAILED`. Found by the proxy e2e test, not by
    /// inspection.
    #[test]
    fn the_resolver_rules_exempt_both_spellings_of_loopback() {
        for spelling in ["localhost", "127.0.0.1", "::1"] {
            assert!(
                HOST_RESOLVER_RULES.contains(&format!("EXCLUDE {spelling}")),
                "{spelling} must be exempt, or Chrome cannot reach its own proxy: {HOST_RESOLVER_RULES}"
            );
        }
    }

    /// The flags must be order-independent for a test to be meaningful: the
    /// proxy flag appearing before the URL proves neither is mistaken for the
    /// other.
    #[test]
    fn the_url_is_still_last_with_a_proxy_configured() {
        let opts = LaunchOptions::new(Path::new("/tmp/p"), 9222)
            .initial_url("https://example.com")
            .proxy_server("socks5://127.0.0.1:45001");
        let args = engine().launch_args(&opts);
        assert_eq!(args.last().unwrap(), "https://example.com");
    }

    /// A SOCKS5 proxy carries TCP and nothing else - our endpoint answers
    /// CONNECT and has no UDP ASSOCIATE - so both of Chrome's own UDP paths
    /// leave from the host's address. WebRTC is the visible one: ICE gathers
    /// host candidates over UDP and hands them to the page, so a proxied
    /// profile can reveal the real IP through STUN while every HTTP request
    /// looks correctly proxied.
    #[test]
    fn a_proxied_launch_disables_non_proxied_udp() {
        let opts =
            LaunchOptions::new(Path::new("/tmp/p"), 9222).proxy_server("socks5://127.0.0.1:45001");
        let args = engine().launch_args(&opts);
        assert_eq!(
            flag(&args, "--force-webrtc-ip-handling-policy="),
            Some("disable_non_proxied_udp"),
            "ICE would otherwise gather host candidates over UDP and hand the \
             real address to the page"
        );
        assert!(
            args.iter().any(|a| a == "--disable-quic"),
            "QUIC is UDP as well, and a CONNECT-only endpoint cannot carry it: {args:?}"
        );
    }

    /// Only a proxied launch pays for this. A profile with no proxy is on the
    /// host's own network by design, so there is nothing to leak and no reason
    /// to degrade its WebRTC.
    #[test]
    fn an_unproxied_launch_keeps_its_udp_transports() {
        let args = engine().launch_args(&LaunchOptions::new(Path::new("/tmp/p"), 9222));
        assert_eq!(flag(&args, "--force-webrtc-ip-handling-policy="), None);
        assert!(!args.iter().any(|a| a == "--disable-quic"));
    }

    /// The flags are ordinary arguments, so a user who wants WebRTC can take
    /// the restriction back through `extra_args`. That only works because the
    /// user's arguments are appended *after* these and Chrome reads the last
    /// occurrence - a test, because it silently stops being true if the order
    /// ever changes.
    #[test]
    fn a_user_can_take_the_webrtc_restriction_back() {
        let settings = hollow_core::BrowserSettings {
            extra_args: vec!["--force-webrtc-ip-handling-policy=default".into()],
            ..Default::default()
        };
        let opts = LaunchOptions::new(Path::new("/tmp/p"), 9222)
            .proxy_server("socks5://127.0.0.1:45001")
            .settings(&settings);
        let args = engine().launch_args(&opts);

        let policies: Vec<&str> = args
            .iter()
            .filter_map(|a| a.strip_prefix("--force-webrtc-ip-handling-policy="))
            .collect();
        assert_eq!(
            policies,
            ["disable_non_proxied_udp", "default"],
            "the user's value must come last, or Chrome ignores it: {args:?}"
        );
    }

    #[test]
    fn missing_vendored_dir_reports_io_error() {
        let dir = std::env::temp_dir().join(format!("hollow-none-{}", uuid::Uuid::new_v4()));
        assert!(matches!(
            Engine::vendored(&dir, "1.2.3"),
            Err(EngineError::Io { .. })
        ));
    }

    #[test]
    fn empty_vendored_dir_is_distinct_from_missing() {
        let dir = std::env::temp_dir().join(format!("hollow-empty-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("engines/1.2.3")).unwrap();
        assert!(matches!(
            Engine::vendored(&dir, "1.2.3"),
            Err(EngineError::EmptyVendoredDir(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn settings_args(settings: &hollow_core::BrowserSettings) -> Vec<String> {
        engine().settings_args(settings)
    }

    #[test]
    fn default_settings_change_nothing_about_the_launch() {
        let settings = hollow_core::BrowserSettings::default();
        assert_eq!(settings_args(&settings), vec!["--homepage=about:blank"]);
    }

    #[test]
    fn headless_is_requested_from_the_settings() {
        let settings = hollow_core::BrowserSettings {
            headless: true,
            ..Default::default()
        };
        assert_eq!(
            settings_args(&settings),
            vec!["--headless=new", "--homepage=about:blank"]
        );
    }

    /// `=new` rather than the old bare `--headless`, which is a different and
    /// less capable mode. Asserted so the choice is visible.
    #[test]
    fn headless_uses_the_new_mode() {
        let settings = hollow_core::BrowserSettings {
            headless: true,
            ..Default::default()
        };
        assert!(!settings_args(&settings).contains(&"--headless".to_string()));
    }

    #[test]
    fn hiding_automation_takes_its_own_flag() {
        let settings = hollow_core::BrowserSettings {
            hide_automation: true,
            ..Default::default()
        };
        assert!(settings_args(&settings)
            .contains(&"--disable-blink-features=AutomationControlled".to_string()));
    }

    /// A user agent must never reach the command line: it is visible in the
    /// process table to every other process on the machine, and the gateway
    /// can set it over CDP instead.
    #[test]
    fn a_user_agent_is_not_exposed_on_the_command_line() {
        let settings = hollow_core::BrowserSettings {
            user_agent: Some("Secret/1.0 (private build)".into()),
            ..Default::default()
        };
        let args = settings_args(&settings);
        assert!(!args.iter().any(|a| a.contains("Secret/1.0")));
    }

    /// Same reasoning for a timezone, and the accept-language header beyond
    /// the single tag Chrome accepts.
    #[test]
    fn neither_user_agent_nor_timezone_reaches_the_command_line() {
        let settings = hollow_core::BrowserSettings {
            timezone: Some("Europe/London".into()),
            ..Default::default()
        };
        let args = settings_args(&settings);
        assert!(!args.iter().any(|a| a.contains("Europe/London")));
    }

    /// `--lang` was measured and does nothing to `Accept-Language` on Chrome
    /// 153, so languages must not become a flag. They travel in the
    /// post-launch overrides instead.
    #[test]
    fn languages_do_not_become_a_launch_flag() {
        let settings = hollow_core::BrowserSettings {
            accept_languages: Some("de-DE,de;q=0.9,en;q=0.8".into()),
            ..Default::default()
        };
        assert_eq!(settings_args(&settings), vec!["--homepage=about:blank"]);
        assert_eq!(
            settings.post_launch_overrides().accept_languages.as_deref(),
            Some("de-DE,de;q=0.9,en;q=0.8"),
            "the header must survive intact for the CDP override"
        );
    }

    /// The permission is a CDP override too, so it must not become a flag
    /// A timezone is observable from the page, so it is a CDP override for the
    /// same reason the language is.
    #[test]
    fn a_timezone_travels_in_the_overrides() {
        let settings = hollow_core::BrowserSettings {
            timezone: Some("Europe/London".into()),
            ..Default::default()
        };
        assert_eq!(settings_args(&settings), vec!["--homepage=about:blank"]);
        assert_eq!(
            settings.post_launch_overrides().timezone.as_deref(),
            Some("Europe/London")
        );
    }

    /// Defaults must produce no overrides either, so a default profile is left
    /// exactly as a plain launch would leave it.
    #[test]
    fn the_defaults_ask_for_no_overrides() {
        let overrides = hollow_core::BrowserSettings::default().post_launch_overrides();
        assert_eq!(overrides, hollow_core::PostLaunchOverrides::default());
    }

    #[test]
    fn an_ordinary_extra_argument_is_passed_through() {
        let settings = hollow_core::BrowserSettings {
            extra_args: vec!["--mute-audio".into()],
            ..Default::default()
        };
        assert_eq!(
            settings_args(&settings),
            vec!["--homepage=about:blank", "--mute-audio"]
        );
    }

    /// `validate` refuses these, so this test is about what happens if a
    /// settings blob is ever constructed without it - the last line before a
    /// command line should still not hand out the data dir.
    #[test]
    fn a_reserved_argument_is_dropped_even_if_validation_was_skipped() {
        let settings = hollow_core::BrowserSettings {
            extra_args: vec![
                "--user-data-dir=/tmp/shared".into(),
                "--remote-debugging-port 1".into(),
                "--proxy-server=socks5://evil:1080".into(),
                "--mute-audio".into(),
            ],
            ..Default::default()
        };
        let args = settings_args(&settings);
        assert_eq!(
            args,
            vec!["--homepage=about:blank", "--mute-audio"],
            "a reserved flag got through"
        );
    }

    #[test]
    fn a_prefix_of_a_reserved_flag_is_still_ordinary() {
        let settings = hollow_core::BrowserSettings {
            extra_args: vec!["--user-data-directory-cache".into()],
            ..Default::default()
        };
        assert_eq!(
            settings_args(&settings),
            vec!["--homepage=about:blank", "--user-data-directory-cache"]
        );
    }

    #[test]
    fn homepage_becomes_a_homepage_flag() {
        let settings = hollow_core::BrowserSettings {
            homepage: Some("https://example.com/home".into()),
            ..Default::default()
        };
        assert_eq!(
            settings_args(&settings),
            vec!["--homepage=https://example.com/home"]
        );
    }

    /// The isolation flags come first and the extras last, so a person can
    /// still tell at a glance which part of a command line is theirs.
    #[test]
    fn the_initial_url_stays_last_with_settings_applied() {
        let settings = hollow_core::BrowserSettings {
            headless: true,
            ..Default::default()
        };
        let opts = LaunchOptions::new(Path::new("/tmp/p"), 9222)
            .initial_url("https://example.com")
            .settings(&settings);
        let args = engine().launch_args(&opts);
        assert_eq!(args.last().unwrap(), "https://example.com");
        assert!(args.contains(&"--headless=new".to_string()));
    }

    /// An unset `settings` must behave exactly like the defaults rather than
    /// panicking, so every existing caller keeps working unchanged.
    #[test]
    fn omitting_settings_is_the_same_as_the_defaults() {
        let settings = hollow_core::BrowserSettings::default();
        let with = engine()
            .launch_args(&LaunchOptions::new(Path::new("/tmp/p"), 9222).settings(&settings));
        let without = engine().launch_args(&LaunchOptions::new(Path::new("/tmp/p"), 9222));
        assert_eq!(
            with, without,
            "an omitted settings reference uses the profile defaults"
        );
    }
}

#[cfg(test)]
mod vendored_tests {
    use super::*;

    fn touch_exec(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"#!/bin/sh\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn root(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "hollow-vendored-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_bare_executable_is_found() {
        let r = root("bare");
        let dir = r.join("engines").join("1.0.0");
        touch_exec(&dir.join("chrome"));
        let e = Engine::vendored(&r, "1.0.0").unwrap();
        assert_eq!(e.binary, dir.join("chrome"));
        assert_eq!(e.kind, EngineKind::Vendored);
    }

    /// The macOS layout, which is the one that actually ships. Without this the
    /// engine directory reads as empty on every Mac.
    #[test]
    fn a_macos_bundle_is_found() {
        let r = root("bundle");
        let dir = r.join("engines").join("154.0.8037.57");
        touch_exec(
            &dir.join("Google Chrome for Testing.app")
                .join("Contents")
                .join("MacOS")
                .join("Google Chrome for Testing"),
        );
        let e = Engine::vendored(&r, "154.0.8037.57").unwrap();
        assert!(e
            .binary
            .ends_with("Contents/MacOS/Google Chrome for Testing"));
    }

    /// The shape a Chrome-for-Testing archive actually has when extracted in
    /// place: a platform directory containing the bundle. Without this the
    /// engine reads as empty, which is the default result of unzipping.
    #[test]
    fn a_bundle_inside_a_platform_directory_is_found() {
        let r = root("platform-dir");
        let dir = r.join("engines").join("154.0.8037.57");
        touch_exec(
            &dir.join("chrome-mac-arm64")
                .join("Google Chrome for Testing.app")
                .join("Contents")
                .join("MacOS")
                .join("Google Chrome for Testing"),
        );
        let e = Engine::vendored(&r, "154.0.8037.57").unwrap();
        assert!(e
            .binary
            .ends_with("chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing"));
    }

    /// A helper binary deeper in the bundle must not be mistaken for the
    /// browser: launching one would exit immediately and look like a broken
    /// theme rather than a broken engine.
    #[test]
    fn a_helper_is_not_mistaken_for_the_browser() {
        let r = root("helper");
        let dir = r.join("engines").join("1.0.0");
        touch_exec(
            &dir.join("Some.app")
                .join("Contents")
                .join("Frameworks")
                .join("X.framework")
                .join("Versions")
                .join("1")
                .join("helper"),
        );
        assert!(Engine::vendored(&r, "1.0.0").is_err());
    }

    /// A bundle whose inner name does not match the outer one is not a browser
    /// we can launch, and guessing would be worse than reporting nothing.
    #[test]
    fn a_mismatched_bundle_is_refused() {
        let r = root("mismatch");
        let dir = r.join("engines").join("1.0.0");
        touch_exec(
            &dir.join("Wrong.app")
                .join("Contents")
                .join("MacOS")
                .join("Other"),
        );
        assert!(Engine::vendored(&r, "1.0.0").is_err());
    }

    #[test]
    fn a_non_executable_file_is_not_an_engine() {
        let r = root("noexec");
        let dir = r.join("engines").join("1.0.0");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("README.md"), b"hi").unwrap();
        assert!(matches!(
            Engine::vendored(&r, "1.0.0"),
            Err(EngineError::EmptyVendoredDir(_))
        ));
    }

    #[test]
    fn a_missing_version_reports_io() {
        let r = root("missing");
        assert!(matches!(
            Engine::vendored(&r, "9.9.9"),
            Err(EngineError::Io { .. })
        ));
    }

    /// The real extracted archive must resolve, or the whole feature is dead on
    /// arrival. Skipped when the archive is not present, so the suite does not
    /// require a 190MB download to pass.
    #[test]
    fn a_real_extracted_archive_resolves() {
        let Ok(extracted) = std::env::var("HOLLOW_TEST_ENGINE_DIR") else {
            eprintln!("skipping: set HOLLOW_TEST_ENGINE_DIR to a real extracted engine");
            return;
        };
        let r = root("real");
        let version = "test";
        // Recreate the expected data-root layout around the real extraction.
        let staged = r.join("engines").join(version);
        std::fs::create_dir_all(staged.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&extracted, &staged).unwrap();
        let e = Engine::vendored(&r, version).unwrap();
        assert!(
            is_executable(&e.binary),
            "{} is not executable",
            e.binary.display()
        );
    }

    #[test]
    fn hollow_marker_detects_hollow_engine_kind() {
        let r = root("hollow-kind");
        let dir = r.join("engines").join("146.0.7680.31-hollow.1");
        touch_exec(&dir.join("chrome"));
        std::fs::write(
            dir.join(HOLLOW_ENGINE_MARKER),
            r#"{"fork":"hollow.1","spec_schema":1,"chromium":"146.0.7680.31"}"#,
        )
        .unwrap();

        let e = Engine::vendored(&r, "146.0.7680.31-hollow.1").unwrap();
        assert_eq!(e.kind, EngineKind::Hollow);
        assert_eq!(e.binary, dir.join("chrome"));
        assert!(e.name.contains("hollow.1"));
    }

    #[test]
    fn hollow_marker_nested_in_platform_dir_is_detected() {
        let r = root("hollow-nested");
        let dir = r.join("engines").join("146.0.7680.31-hollow.1");
        let sub = dir.join("chrome-mac-arm64");
        touch_exec(
            &sub.join("Hollow Chromium.app")
                .join("Contents")
                .join("MacOS")
                .join("Hollow Chromium"),
        );
        std::fs::write(
            sub.join(HOLLOW_ENGINE_MARKER),
            r#"{"fork":"hollow.1","spec_schema":1,"chromium":"146.0.7680.31"}"#,
        )
        .unwrap();

        let e = Engine::vendored(&r, "146.0.7680.31-hollow.1").unwrap();
        assert_eq!(e.kind, EngineKind::Hollow);
    }

    #[test]
    fn hollow_marker_schema_mismatch_is_refused() {
        let r = root("hollow-schema-mismatch");
        let dir = r.join("engines").join("146.0.7680.31-hollow.9");
        touch_exec(&dir.join("chrome"));
        std::fs::write(
            dir.join(HOLLOW_ENGINE_MARKER),
            r#"{"fork":"hollow.9","spec_schema":99,"chromium":"146.0.7680.31"}"#,
        )
        .unwrap();

        let err = Engine::vendored(&r, "146.0.7680.31-hollow.9").unwrap_err();
        assert!(
            matches!(
                err,
                EngineError::UnsupportedSpecSchema {
                    found: 99,
                    expected: 1,
                    ..
                }
            ),
            "expected UnsupportedSpecSchema, got {err:?}"
        );
    }

    #[test]
    fn hollow_marker_invalid_json_is_refused() {
        let r = root("hollow-bad-marker");
        let dir = r.join("engines").join("146.0.7680.31-hollow.bad");
        touch_exec(&dir.join("chrome"));
        std::fs::write(dir.join(HOLLOW_ENGINE_MARKER), "not json").unwrap();

        let err = Engine::vendored(&r, "146.0.7680.31-hollow.bad").unwrap_err();
        assert!(
            matches!(err, EngineError::InvalidHollowMarker { .. }),
            "expected InvalidHollowMarker, got {err:?}"
        );
    }

    #[test]
    fn launch_args_pass_hollow_fingerprint_only_for_hollow_kind() {
        let spec_path = Path::new("/tmp/hollow/profiles/p1/fingerprint.json");
        let opts = LaunchOptions::new(Path::new("/tmp/p1"), 9222)
            .fingerprint_spec(spec_path)
            .initial_url("https://example.com");

        for kind in [EngineKind::System, EngineKind::Vendored] {
            let e = Engine {
                kind,
                name: "stock".into(),
                binary: PathBuf::from("/bin/true"),
            };
            let args = e.launch_args(&opts);
            assert!(
                !args.iter().any(|a| a.starts_with("--hollow-fingerprint")),
                "{kind:?} must never receive --hollow-fingerprint: {args:?}"
            );
            assert_eq!(args.last().unwrap(), "https://example.com");
        }

        let hollow = Engine {
            kind: EngineKind::Hollow,
            name: "hollow-engine 146.0.7680.31-hollow.1".into(),
            binary: PathBuf::from("/bin/true"),
        };
        let args = hollow.launch_args(&opts);
        assert!(
            args.contains(&format!("--hollow-fingerprint={}", spec_path.display())),
            "Hollow kind must receive --hollow-fingerprint=<path>: {args:?}"
        );
        // Never leak a user-agent string on the command line, and keep initial_url last.
        assert!(!args.iter().any(|a| a.starts_with("--user-agent")));
        assert_eq!(args.last().unwrap(), "https://example.com");
    }

    #[test]
    fn discover_prefers_pinned_hollow_over_vendored_and_system() {
        let r = root("discover-pref");
        let stock_dir = r.join("engines").join("146.0.7680.31");
        touch_exec(&stock_dir.join("chrome"));
        let hollow_dir = r.join("engines").join("146.0.7680.31-hollow.1");
        touch_exec(&hollow_dir.join("chrome"));
        std::fs::write(
            hollow_dir.join(HOLLOW_ENGINE_MARKER),
            r#"{"fork":"hollow.1","spec_schema":1,"chromium":"146.0.7680.31"}"#,
        )
        .unwrap();

        // Pinned to Hollow -> resolves Hollow.
        std::fs::write(
            r.join("engines").join("current"),
            "146.0.7680.31-hollow.1\n",
        )
        .unwrap();
        let e = Engine::discover(&r).unwrap();
        assert_eq!(e.kind, EngineKind::Hollow);

        // Pinned to Vendored -> respects explicit pin.
        std::fs::write(r.join("engines").join("current"), "146.0.7680.31\n").unwrap();
        let e = Engine::discover(&r).unwrap();
        assert_eq!(e.kind, EngineKind::Vendored);

        // Unpinned with Hollow installed -> finds Hollow.
        std::fs::remove_file(r.join("engines").join("current")).unwrap();
        let e = Engine::discover(&r).unwrap();
        assert_eq!(e.kind, EngineKind::Hollow);
    }

    #[test]
    fn discover_hollow_refuses_cleanly_when_no_fork_is_installed() {
        let r = root("discover-no-hollow");
        let stock_dir = r.join("engines").join("146.0.7680.31");
        touch_exec(&stock_dir.join("chrome"));
        std::fs::write(r.join("engines").join("current"), "146.0.7680.31\n").unwrap();

        let err = Engine::discover_hollow(&r).unwrap_err();
        assert!(
            matches!(err, EngineError::NoHollowEngine { .. }),
            "expected NoHollowEngine, got {err:?}"
        );
    }

    #[test]
    fn discover_stock_skips_pinned_hollow_and_finds_vendored_stock() {
        let r = root("discover-stock");
        let stock_dir = r.join("engines").join("154.0.8037.57");
        touch_exec(&stock_dir.join("chrome"));
        let hollow_dir = r.join("engines").join("146.0.7680.31-hollow.1");
        touch_exec(&hollow_dir.join("chrome"));
        std::fs::write(
            hollow_dir.join(HOLLOW_ENGINE_MARKER),
            r#"{"fork":"hollow.1","spec_schema":1,"chromium":"146.0.7680.31"}"#,
        )
        .unwrap();
        std::fs::write(
            r.join("engines").join("current"),
            "146.0.7680.31-hollow.1\n",
        )
        .unwrap();

        let inspected = Engine::inspect_installed_hollow(&r).unwrap().unwrap();
        assert_eq!(inspected.0, "146.0.7680.31-hollow.1");
        assert_eq!(inspected.1.fork, "hollow.1");

        let stock = Engine::discover_stock(&r, true).unwrap();
        assert_eq!(stock.kind, EngineKind::Vendored);
        assert_eq!(stock.binary, stock_dir.join("chrome"));
    }
}
