//! Per-profile browser settings: the knobs a person actually turns.
//!
//! # Why this is a domain type and not a bag of launch flags
//!
//! The browser is launched by [`crate::profile::Profile`], and the obvious way
//! to let someone configure it is "here is a list of extra Chrome arguments".
//! That is refused. Chrome flags are not a settings surface, they are a
//! privilege surface: `--user-data-dir` pointed somewhere else shares cookies
//! with another profile, `--remote-debugging-port` hands the whole browser to
//! whoever can reach the port, `--disable-web-security` removes the same-origin
//! boundary the rest of this crate exists to keep, and `--load-extension`
//! executes code the user cannot see. A settings field that silently accepts
//! those turns a typo in a GUI into a cross-profile data leak.
//!
//! So the configurable surface is a closed set of typed fields, and
//! [`BrowserSettings::extra_args`] is an escape hatch with a deny list rather
//! than an open door. Isolation-critical flags cannot be set at all, and saying
//! so out loud is better than a validation error discovered at launch time.
//!
//! # Defaults are the shipped behaviour
//!
//! Every field defaults to what the browser already did before this type
//! existed, so adding it to a profile cannot change how an existing profile
//! launches. That matters for profiles that are already running sessions: a
//! schema addition should be invisible until someone edits a value.

use serde::{Deserialize, Serialize};

use crate::DomainError;

/// Launch arguments that Hollow always sets itself and refuses to let a caller
/// override.
///
/// Each one carries a correctness or isolation guarantee. Allowing an override
/// would mean a stored profile could launch into a state the rest of the
/// system does not account for - a shared cookie jar, an unreachable debug
/// port, no proxy enforcement - and that state would be persisted silently and
/// reused every time afterwards.
pub const RESERVED_ARGS: &[&str] = &[
    "--user-data-dir",
    "--remote-debugging-port",
    "--remote-debugging-address",
    "--proxy-server",
    "--no-proxy-server",
    "--proxy-bypass-list",
    "--proxy-auto-detect",
    "--proxy-pac-url",
    "--remote-debugging-pipe",
    "--remote-allow-origins",
    "--host-resolver-rules",
    "--no-first-run",
    "--no-default-browser-check",
    // Managed through `BrowserSettings::extensions`. Chrome uses only the last
    // `--load-extension` it sees, so one in `extra_args` would silently drop
    // the theme extension and every custom extension, or vice versa.
    "--load-extension",
    "--disable-extensions-except",
    // Would silently undo every extension, including the theme.
    "--disable-extensions",
    // Managed through `BrowserSettings::homepage`. A free-form override would
    // disagree with Preferences / startup URLs Hollow writes at launch.
    "--homepage",
    // Managed by Hollow for `EngineKind::Hollow` launches so a profile cannot
    // point the fork at an arbitrary spec file on disk.
    "--hollow-fingerprint",
];

/// Returns `true` when `arg` names an entry in [`RESERVED_ARGS`], matching
/// both `--flag` and single-dash `-flag` Chromium switch aliases, with or
/// without an `=` value or whitespace-separated argument, case-insensitively.
pub fn is_reserved_arg(arg: &str) -> bool {
    let token = arg
        .trim_start()
        .split_once('=')
        .map(|(n, _)| n)
        .unwrap_or(arg.trim_start())
        .split_whitespace()
        .next()
        .unwrap_or_default();
    let bare = token.trim_start_matches('-');
    if bare.is_empty() || !token.starts_with('-') {
        return false;
    }
    let normalized = format!("--{bare}");
    RESERVED_ARGS
        .iter()
        .any(|r| r.eq_ignore_ascii_case(&normalized))
}

/// Maximum number of extra arguments, as a denial-of-service guard on the
/// command line itself.
pub const MAX_EXTRA_ARGS: usize = 32;

/// Maximum length of a single extra argument, in bytes.
pub const MAX_EXTRA_ARG_BYTES: usize = 512;

/// Maximum length of a user-agent override, in bytes.
///
/// A real user-agent string is a few hundred bytes. Anything near this limit is
/// a mistake, not a user agent.
pub const MAX_USER_AGENT_BYTES: usize = 1024;

/// Maximum number of custom extension directories a profile may load.
///
/// Each extension is a Chrome process resource and an unpacked directory the
/// browser treats as code, so this cap is both a DoS guard and a complexity
/// bound. The theme extension is not counted here — it is Hollow's own.
pub const MAX_EXTENSIONS: usize = 16;

/// Maximum length of a single extension path, in bytes.
pub const MAX_EXTENSION_PATH_BYTES: usize = 4096;

/// Maximum length of a homepage URL, in bytes.
///
/// Real homepage URLs are short. A multi-kilobyte value is a mistake or an
/// attempt to stuff Preferences / the command line, not a URL.
pub const MAX_HOMEPAGE_BYTES: usize = 2048;

/// Maximum length of a WebGL vendor override, in bytes.
pub const MAX_WEBGL_VENDOR_BYTES: usize = 256;

/// Maximum length of a WebGL renderer override, in bytes.
pub const MAX_WEBGL_RENDERER_BYTES: usize = 512;

/// Maximum logical CPU core count accepted by `hardware_concurrency`.
pub const MAX_HARDWARE_CONCURRENCY: u32 = 128;

/// Maximum device memory (in GB) accepted by `device_memory`.
pub const MAX_DEVICE_MEMORY_GB: u32 = 128;

/// Minimum screen dimension accepted by `screen_width` / `screen_height`.
pub const MIN_SCREEN_DIMENSION: u32 = 200;

/// Maximum screen dimension accepted by `screen_width` / `screen_height`.
pub const MAX_SCREEN_DIMENSION: u32 = 16384;

/// 3-stop browser Co-Pilot presence dial controlling viewport pixel budget,
/// ambient sentinels, field affordances, and Side Panel deduplication.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum AgentPresenceMode {
    /// `0 px` at rest; selection pill + `⌃Space` in inputs; explicit user watches only.
    #[default]
    Whisper,
    /// Focused-input `"✦ fill"` glyph, active workspace ribbon, and calm form/error chips.
    CoPilot,
    /// Full Side Panel (`⌘⇧A`) inspector, scratchpads, and step debugger; evicts duplicate in-page capsule.
    Cockpit,
}

impl AgentPresenceMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Whisper => "whisper",
            Self::CoPilot => "co_pilot",
            Self::Cockpit => "cockpit",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "co_pilot" | "copilot" => Self::CoPilot,
            "cockpit" => Self::Cockpit,
            _ => Self::Whisper,
        }
    }
}

/// The per-profile browser configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct BrowserSettings {
    /// Run without a visible window.
    ///
    /// Off by default, and not merely because a GUI would look odd: a headful
    /// browser is what the shipped isolation relies on, and headless changes
    /// enough about rendering and hardware that "same behaviour, no window" is
    /// a claim this crate does not otherwise make.
    pub headless: bool,

    /// Override the user-agent string.
    ///
    /// `None` means "send whatever Chrome sends", which is the honest default:
    /// an override that disagrees with the rest of the profile's identity is
    /// worse than none.
    pub user_agent: Option<String>,

    /// `Accept-Language`, as a header value.
    pub accept_languages: Option<String>,

    /// IANA timezone for `Emulation.setTimezoneOverride`.
    pub timezone: Option<String>,

    /// Custom default homepage for this profile.
    ///
    /// `None` leaves Chrome's own default (typically the new-tab page). When
    /// set, launch passes `--homepage=`, writes `session.startup_urls` into the
    /// profile Preferences (so the home button and restore-on-startup agree),
    /// and opens the URL as the first window via the positional launch URL —
    /// the same three surfaces Chrome itself uses for a homepage.
    ///
    /// Only `http:`, `https:`, `about:`, and `chrome:` URLs are accepted.
    ///
    /// Field-level `serde(default)` yields `None` when an older settings blob
    /// omits the key (so upgrades do not redirect existing profiles). New
    /// profiles still get [`DEFAULT_HOMEPAGE`] via [`Default`].
    #[serde(default)]
    pub homepage: Option<String>,

    /// When true, fill timezone and Accept-Language from the attached proxy's
    /// `expected_country` at save and at launch (see [`crate::geo_locale`]).
    ///
    /// Off by default so existing profiles keep their free-form values.
    /// An attached [`crate::GeoIdentity`] still wins over these defaults at
    /// launch. When the proxy has no country, or the country is not in the
    /// lookup table, free-form settings are left alone — Hollow does not invent
    /// a locale from an unknown geo.
    #[serde(default)]
    pub auto_adjust_from_proxy_geo: bool,

    /// Suppress `--disable-blink-features=AutomationControlled`.
    ///
    /// Named as the negative because the *safe* state is the default: leaving
    /// it absent means the browser's honest automation signal is visible to the
    /// page. Turning it on is a deliberate choice to reduce that signal, and
    /// Hollow records it as such rather than burying it in a flag list.
    pub hide_automation: bool,

    /// Override `navigator.hardwareConcurrency` (logical CPU cores, 1..=128).
    #[serde(default)]
    pub hardware_concurrency: Option<u32>,

    /// Override `navigator.deviceMemory` in gigabytes (1..=128).
    #[serde(default)]
    pub device_memory: Option<u32>,

    /// Override WebGL `UNMASKED_VENDOR_WEBGL` (`0x9245`).
    #[serde(default)]
    pub webgl_vendor: Option<String>,

    /// Override WebGL `UNMASKED_RENDERER_WEBGL` (`0x9246`).
    #[serde(default)]
    pub webgl_renderer: Option<String>,

    /// Apply deterministic per-profile noise to 2D Canvas readbacks (`toDataURL`, `getImageData`).
    #[serde(default)]
    pub canvas_noise: bool,

    /// Apply deterministic per-profile noise to `AudioBuffer.prototype.getChannelData`.
    #[serde(default)]
    pub audio_noise: bool,

    /// Apply deterministic sub-pixel noise to `DOMRect` (`getBoundingClientRect`, `getClientRects`).
    #[serde(default)]
    pub client_rects_noise: bool,

    /// Spoof `navigator.mediaDevices.enumerateDevices()` with deterministic per-profile device IDs.
    #[serde(default)]
    pub media_devices_spoof: bool,

    /// Optional deterministic seed for Canvas, AudioContext, ClientRects, and MediaDevices noise.
    #[serde(default)]
    pub noise_seed: Option<u64>,

    /// Override `screen.width` and `screen.availWidth` in CSS pixels (200..=16384).
    #[serde(default)]
    pub screen_width: Option<u32>,

    /// Override `screen.height` and `screen.availHeight` in CSS pixels (200..=16384).
    #[serde(default)]
    pub screen_height: Option<u32>,

    /// When true, automatically purge stale WAF clearance cookies (`cf_clearance`,
    /// `_abck`, `datadome`, `_px3`, etc.) on launch whenever the verified proxy
    /// egress IP changed since the profile's previous launch, while preserving
    /// site login cookies.
    #[serde(default)]
    pub auto_purge_waf_on_egress_change: bool,

    /// When true, sessions and profile agent tasks default to profile-seeded
    /// human-cadence pointer paths, keystroke timings, and inertia scroll bursts
    /// (`InputRealism::NaturalSeeded`) instead of zero-latency synthetic input.
    #[serde(default)]
    pub humanize_input: bool,

    /// 3-stop Co-Pilot presence mode (`whisper` default, `co_pilot`, `cockpit`).
    #[serde(default)]
    pub agent_presence: AgentPresenceMode,

    /// Per-profile automation harness policy (`vendored` default, `grok_strict`,
    /// `external_acp`, `minimal_builtin`).
    #[serde(default)]
    pub harness: crate::profile::ProfileHarness,

    /// Fail-closed pre-launch coherence gate: when `true`, launch is refused
    /// unless the profile's Coherence Audit scores in the `ready` band (`>= 75.0`).
    #[serde(default)]
    pub require_coherence_ready: bool,

    /// When `true`, launch proceeds even if the exit country disagrees with
    /// the profile timezone or language. Off by default: a US proxy with a
    /// Berlin timezone is refused until the operator aligns it or opts in.
    #[serde(default)]
    pub allow_geo_mismatch: bool,

    /// Optional per-browser default step limit (`1..=200`) for autonomous agent tasks
    /// when a caller does not specify an explicit per-run `max_steps`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_max_steps: Option<u32>,

    /// Extra Chrome arguments, subject to [`RESERVED_ARGS`].
    pub extra_args: Vec<String>,

    /// Unpacked extension directories to load alongside the profile.
    ///
    /// Each entry is an absolute path to a directory containing a Chrome
    /// extension `manifest.json`. At launch these are merged with Hollow's own
    /// extensions (the theme, if themed) into a single `--load-extension` flag.
    ///
    /// This is a typed field rather than a path in `extra_args` for the same
    /// reason `--load-extension` is reserved: Chrome reads only the *last*
    /// `--load-extension` on the command line, so an entry in `extra_args`
    /// would silently override Hollow's own extensions, or be silently
    /// overridden by them. A typed list lets the launcher merge safely.
    ///
    /// **Security note:** each path is loaded by Chrome as code. Hollow
    /// validates that paths are syntactically reasonable (non-empty, bounded
    /// length, no control characters), but it does *not* verify what lives at
    /// the path. The caller is responsible for pointing these at directories
    /// they trust, exactly as they would be if they installed an extension by
    /// hand.
    pub extensions: Vec<String>,
}

/// The default homepage for newly created profiles.
///
/// `about:blank` on purpose: a new profile must not contact any third-party
/// site (from the user's real IP, before a proxy is chosen) just by launching.
/// Users who want a fingerprint check can set a homepage or open one by hand.
pub const DEFAULT_HOMEPAGE: &str = "about:blank";

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            headless: false,
            user_agent: None,
            accept_languages: None,
            timezone: None,
            homepage: Some(DEFAULT_HOMEPAGE.to_string()),
            auto_adjust_from_proxy_geo: false,
            hide_automation: false,
            hardware_concurrency: None,
            device_memory: None,
            webgl_vendor: None,
            webgl_renderer: None,
            canvas_noise: false,
            audio_noise: false,
            client_rects_noise: false,
            media_devices_spoof: false,
            noise_seed: None,
            screen_width: None,
            screen_height: None,
            auto_purge_waf_on_egress_change: false,
            humanize_input: false,
            agent_presence: AgentPresenceMode::Whisper,
            harness: crate::profile::ProfileHarness::Vendored,
            require_coherence_ready: false,
            allow_geo_mismatch: false,
            default_max_steps: None,
            extra_args: Vec::new(),
            extensions: Vec::new(),
        }
    }
}

/// The settings that cannot be expressed as a command-line flag, and so have to
/// be applied over CDP once the browser is attached.
///
/// A separate type rather than a flag on `BrowserSettings` because the two
/// groups have genuinely different lifecycles: launch flags are fixed the
/// instant the process starts, while an override can be re-applied to a page,
/// inspected, or changed without restarting the browser. Keeping them apart
/// also makes the set that is *not* launch-time explicit, so nobody reaches
/// for a flag that does not work.
///
/// This exists now, and is applied by the gateway once that is built. Until
/// then these settings are stored and validated but have no effect, which is
/// why [`BrowserSettings::headless`] and the rest of the flag group is the part
/// worth testing end to end.
/// Coordinates for `Emulation.setGeolocationOverride`.
///
/// Separate from the string fields so a free-form `BrowserSettings` row does
/// not grow lat/lon columns that only a [`crate::GeoIdentity`] owns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeolocationOverride {
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy_metres: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PostLaunchOverrides {
    pub user_agent: Option<String>,
    pub accept_languages: Option<String>,
    pub timezone: Option<String>,
    pub geolocation: Option<GeolocationOverride>,
    pub hardware_concurrency: Option<u32>,
    pub device_memory: Option<u32>,
    pub webgl_vendor: Option<String>,
    pub webgl_renderer: Option<String>,
    pub canvas_noise: bool,
    pub audio_noise: bool,
    pub client_rects_noise: bool,
    pub media_devices_spoof: bool,
    pub noise_seed: Option<u64>,
    pub screen_width: Option<u32>,
    pub screen_height: Option<u32>,
    /// Optional proxy probe RTT in milliseconds used to align `navigator.connection.rtt`.
    pub connection_rtt_ms: Option<u32>,
}

/// Reports which layer applied a live session's fingerprint overrides.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum FingerprintAppliedBy {
    /// Applied natively inside the Hollow Chromium fork from `fingerprint.json`.
    Engine,
    /// Applied post-launch over CDP and document-start script injection.
    Cdp,
    /// No fingerprint overrides were configured for this session.
    #[default]
    None,
}

impl FingerprintAppliedBy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Engine => "engine",
            Self::Cdp => "cdp",
            Self::None => "none",
        }
    }
}

/// The schema version of [`FingerprintSpec`] that this build writes and reads.
///
/// Bumped only on a breaking change to the wire contract. Additive fields do
/// not need a bump, because a reader tolerates fields it does not know.
fn is_false(b: &bool) -> bool {
    !*b
}

pub const FINGERPRINT_SPEC_VERSION: u32 = 1;

/// The complete fingerprint contract between Hollow and a fingerprinting engine.
///
/// This is the on-disk freeze of [`PostLaunchOverrides`]: the same values the
/// gateway applies over CDP today, written as JSON beside the profile's
/// manifest for a Hollow engine fork to read at startup via
/// `--hollow-fingerprint=<path>` and apply natively in the renderer, before
/// any page script runs.
///
/// One derivation site ([`Self::from_overrides`]) keeps the two application
/// paths from drifting: whether a profile's fingerprint is applied by
/// injection or by the engine, the observable page must be the same.
///
/// Invariants that hold for as long as this type exists:
///
/// - **Hash stability.** A given `noise_seed` must produce identical Canvas
///   2D, Web Audio, and ClientRects hashes whether the noise is applied by
///   the injected script or by the engine. Agent memories, playbooks, and
///   validator baselines all key on those hashes.
/// - **Version refusal.** A spec whose `v` this build does not know is an
///   error, never a best-effort parse. A fingerprint half-applied is worse
///   than one not applied, because it is exactly the cross-signal
///   contradiction the validator exists to catch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FingerprintSpec {
    /// The schema version. Required, not defaulted: a file without one comes
    /// from a future or a past this build cannot reason about, and guessing is
    /// how a profile silently launches with the host's identity.
    pub v: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accept_languages: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geolocation: Option<GeolocationOverride>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware_concurrency: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_memory: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webgl_vendor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webgl_renderer: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub canvas_noise: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub audio_noise: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub client_rects_noise: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub media_devices_spoof: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise_seed: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_rtt_ms: Option<u32>,
}

impl FingerprintSpec {
    /// Derives the spec from the overrides the gateway would apply.
    ///
    /// The single derivation site, so an injected and an engine-applied
    /// fingerprint cannot disagree field by field.
    pub fn from_overrides(overrides: &PostLaunchOverrides) -> Self {
        Self {
            v: FINGERPRINT_SPEC_VERSION,
            user_agent: overrides.user_agent.clone(),
            accept_languages: overrides.accept_languages.clone(),
            timezone: overrides.timezone.clone(),
            geolocation: overrides.geolocation.clone(),
            hardware_concurrency: overrides.hardware_concurrency,
            device_memory: overrides.device_memory,
            webgl_vendor: overrides.webgl_vendor.clone(),
            webgl_renderer: overrides.webgl_renderer.clone(),
            canvas_noise: overrides.canvas_noise,
            audio_noise: overrides.audio_noise,
            client_rects_noise: overrides.client_rects_noise,
            media_devices_spoof: overrides.media_devices_spoof,
            noise_seed: overrides.noise_seed,
            screen_width: overrides.screen_width,
            screen_height: overrides.screen_height,
            connection_rtt_ms: overrides.connection_rtt_ms,
        }
    }

    /// Parses a spec from JSON, refusing a schema version this build does not
    /// know rather than parsing best-effort.
    pub fn from_json(raw: &str) -> Result<Self, DomainError> {
        let probe: serde_json::Value =
            serde_json::from_str(raw).map_err(|e| DomainError::FingerprintSpecUnreadable {
                reason: e.to_string(),
            })?;
        let found = probe.get("v").and_then(|v| v.as_u64()).ok_or_else(|| {
            DomainError::FingerprintSpecUnreadable {
                reason: "no `v` field".into(),
            }
        })?;
        if found != u64::from(FINGERPRINT_SPEC_VERSION) {
            return Err(DomainError::FingerprintSpecVersion {
                found: u32::try_from(found).unwrap_or(u32::MAX),
                expected: FINGERPRINT_SPEC_VERSION,
            });
        }
        serde_json::from_str(raw).map_err(|e| DomainError::FingerprintSpecUnreadable {
            reason: e.to_string(),
        })
    }
}

impl BrowserSettings {
    /// The part of these settings that a launch flag cannot express.
    pub fn post_launch_overrides(&self) -> PostLaunchOverrides {
        PostLaunchOverrides {
            user_agent: self.user_agent.clone(),
            accept_languages: self.accept_languages.clone(),
            timezone: self.timezone.clone(),
            geolocation: None,
            hardware_concurrency: self.hardware_concurrency,
            device_memory: self.device_memory,
            webgl_vendor: self.webgl_vendor.clone(),
            webgl_renderer: self.webgl_renderer.clone(),
            canvas_noise: self.canvas_noise,
            audio_noise: self.audio_noise,
            client_rects_noise: self.client_rects_noise,
            media_devices_spoof: self.media_devices_spoof,
            noise_seed: self.noise_seed,
            screen_width: self.screen_width,
            screen_height: self.screen_height,
            connection_rtt_ms: None,
        }
    }

    /// Validates the settings, returning the first problem found.
    ///
    /// Called on every write rather than only at launch, so a bad value is
    /// rejected while the person who typed it is still looking at the form.
    pub fn validate(&self) -> Result<(), DomainError> {
        if let Some(ua) = &self.user_agent {
            if ua.len() > MAX_USER_AGENT_BYTES {
                return Err(DomainError::UserAgentTooLong {
                    max: MAX_USER_AGENT_BYTES,
                    got: ua.len(),
                });
            }
            // A user agent containing a newline can inject a second header. The
            // engine takes this string as a header value, so a CRLF here is a
            // header-splitting bug, not a cosmetic one.
            if ua.contains(['\r', '\n']) {
                return Err(DomainError::InvalidUserAgent);
            }
        }

        if let Some(langs) = &self.accept_languages {
            if langs.contains(['\r', '\n']) {
                return Err(DomainError::InvalidAcceptLanguages);
            }
        }

        if let Some(tz) = &self.timezone {
            let is_utc_or_gmt = tz.eq_ignore_ascii_case("UTC") || tz.eq_ignore_ascii_case("GMT");
            let has_valid_slash = tz.contains('/') && tz.split('/').all(|seg| !seg.is_empty());
            if tz.is_empty()
                || tz.len() > 128
                || tz.contains(|c: char| c.is_whitespace() || c.is_control())
                || (!is_utc_or_gmt && !has_valid_slash)
            {
                return Err(DomainError::InvalidTimezone(truncate_for_error(tz)));
            }
        }

        if let Some(home) = &self.homepage {
            validate_homepage(home)?;
        }

        if let Some(steps) = self.default_max_steps {
            if steps == 0 || steps > 200 {
                return Err(DomainError::InvalidDefaultMaxSteps {
                    max: 200,
                    got: steps,
                });
            }
        }

        if let Some(cores) = self.hardware_concurrency {
            if cores == 0 || cores > MAX_HARDWARE_CONCURRENCY {
                return Err(DomainError::InvalidHardwareConcurrency {
                    max: MAX_HARDWARE_CONCURRENCY,
                    got: cores,
                });
            }
        }

        if let Some(mem) = self.device_memory {
            if mem == 0 || mem > MAX_DEVICE_MEMORY_GB {
                return Err(DomainError::InvalidDeviceMemory {
                    max: MAX_DEVICE_MEMORY_GB,
                    got: mem,
                });
            }
        }

        if let Some(vendor) = &self.webgl_vendor {
            if vendor.trim().is_empty() {
                return Err(DomainError::InvalidWebglVendor {
                    reason: "it must not be empty",
                });
            }
            if vendor.len() > MAX_WEBGL_VENDOR_BYTES {
                return Err(DomainError::InvalidWebglVendor {
                    reason: "it exceeds the maximum length (256 bytes)",
                });
            }
            if vendor.contains(|c: char| c.is_control()) {
                return Err(DomainError::InvalidWebglVendor {
                    reason: "it contains a control character",
                });
            }
        }

        if let Some(renderer) = &self.webgl_renderer {
            if renderer.trim().is_empty() {
                return Err(DomainError::InvalidWebglRenderer {
                    reason: "it must not be empty",
                });
            }
            if renderer.len() > MAX_WEBGL_RENDERER_BYTES {
                return Err(DomainError::InvalidWebglRenderer {
                    reason: "it exceeds the maximum length (512 bytes)",
                });
            }
            if renderer.contains(|c: char| c.is_control()) {
                return Err(DomainError::InvalidWebglRenderer {
                    reason: "it contains a control character",
                });
            }
        }

        for dim in [self.screen_width, self.screen_height]
            .into_iter()
            .flatten()
        {
            if !(MIN_SCREEN_DIMENSION..=MAX_SCREEN_DIMENSION).contains(&dim) {
                return Err(DomainError::InvalidScreenDimension {
                    min: MIN_SCREEN_DIMENSION,
                    max: MAX_SCREEN_DIMENSION,
                    got: dim,
                });
            }
        }

        if self.extra_args.len() > MAX_EXTRA_ARGS {
            return Err(DomainError::TooManyExtraArgs {
                max: MAX_EXTRA_ARGS,
                got: self.extra_args.len(),
            });
        }

        for arg in &self.extra_args {
            if arg.len() > MAX_EXTRA_ARG_BYTES {
                return Err(DomainError::ExtraArgTooLong {
                    max: MAX_EXTRA_ARG_BYTES,
                    got: arg.len(),
                });
            }
            if arg.contains(['\r', '\n', '\0']) {
                return Err(DomainError::InvalidExtraArg {
                    arg: truncate_for_error(arg),
                    reason: "it contains a line break or a null byte",
                });
            }
            if is_reserved_arg(arg) {
                return Err(DomainError::ReservedArg {
                    arg: truncate_for_error(arg),
                });
            }
        }

        if self.extensions.len() > MAX_EXTENSIONS {
            return Err(DomainError::TooManyExtensions {
                max: MAX_EXTENSIONS,
                got: self.extensions.len(),
            });
        }

        for ext in &self.extensions {
            if ext.trim().is_empty() {
                return Err(DomainError::EmptyExtensionPath);
            }
            if ext.len() > MAX_EXTENSION_PATH_BYTES {
                return Err(DomainError::ExtensionPathTooLong {
                    max: MAX_EXTENSION_PATH_BYTES,
                    got: ext.len(),
                });
            }
            // Control characters in a path are either a mistake or an attempt to
            // confuse something that logs or displays the value. Null bytes would
            // truncate the path at the OS level.
            if ext.contains(|c: char| c.is_control()) {
                return Err(DomainError::InvalidExtensionPath {
                    path: truncate_for_error(ext),
                    reason: "it contains a control character",
                });
            }
            if ext.contains(',') {
                return Err(DomainError::InvalidExtensionPath {
                    path: truncate_for_error(ext),
                    reason: "it contains a comma, which splits --load-extension paths",
                });
            }
        }

        Ok(())
    }

    /// The extra arguments as name/value pairs, for the engine to render.
    pub fn extra_arg_names(&self) -> Vec<&str> {
        self.extra_args
            .iter()
            .map(|a| a.split_once('=').map(|(n, _)| n).unwrap_or(a.as_str()))
            .collect()
    }
}

/// Resolves the complete [`PostLaunchOverrides`] for a profile launch.
///
/// Precedence:
/// 1. When `settings.auto_adjust_from_proxy_geo` is on and `proxy_country` maps
///    via [`crate::locale_for_country`], those defaults fill timezone and
///    `Accept-Language` first.
/// 2. When `identity` is `Some`, its timezone, `Accept-Language`, and
///    geolocation win over step 1 and over free-form settings. Additionally, if
///    `identity.claimed_os` differs from the host OS, any unset (`None`)
///    hardware footprint fields (`user_agent`, `webgl_vendor`, `webgl_renderer`,
///    `hardware_concurrency`, `device_memory`, `screen_width`, `screen_height`)
///    are populated from `identity.claimed_os` defaults so the profile does not
///    contradict its attached identity.
/// 3. Finally, if `overrides.user_agent` names a non-host OS (e.g. Windows,
///    Linux, or Android on a macOS host) and `webgl_renderer` is still `None`,
///    a coherent WebGL vendor/renderer is synthesized for that OS so
///    `WEBGL_debug_renderer_info` never leaks the host GPU under a foreign UA.
pub fn resolve_post_launch_overrides(
    settings: &BrowserSettings,
    identity: Option<&crate::GeoIdentity>,
    proxy_country: Option<&str>,
) -> PostLaunchOverrides {
    resolve_post_launch_overrides_with_geo(
        settings,
        identity,
        crate::ProxyGeoHint {
            country: proxy_country,
            timezone: None,
            region: None,
            city: None,
        },
    )
}

/// Resolves complete [`PostLaunchOverrides`] using a city-aware [`crate::ProxyGeoHint`]
/// (preferring exact probed IANA `timezone`, e.g. `Australia/Perth`, over country-level
/// defaults when `auto_adjust_from_proxy_geo` is enabled).
pub fn resolve_post_launch_overrides_with_geo(
    settings: &BrowserSettings,
    identity: Option<&crate::GeoIdentity>,
    proxy_geo: crate::ProxyGeoHint<'_>,
) -> PostLaunchOverrides {
    let mut effective = settings.clone();
    let _ = crate::apply_proxy_geo_hint_to_settings(&mut effective, proxy_geo);
    let mut overrides = effective.post_launch_overrides();

    if let Some(identity) = identity {
        overrides.timezone = Some(identity.timezone.clone());
        overrides.accept_languages = Some(if identity.languages.is_empty() {
            identity.language.clone()
        } else {
            identity.languages.join(",")
        });
        overrides.geolocation = Some(GeolocationOverride {
            latitude: identity.latitude,
            longitude: identity.longitude,
            accuracy_metres: identity.accuracy_metres as f64,
        });

        let ua_is_mobile = overrides.user_agent.as_deref().is_some_and(|u| {
            let l = u.to_ascii_lowercase();
            l.contains("android")
                || l.contains("iphone")
                || l.contains("ipad")
                || l.contains("ipod")
        });
        let os = identity.claimed_os;
        if os.as_str() != std::env::consts::OS && !ua_is_mobile {
            if overrides.user_agent.is_none() {
                overrides.user_agent = Some(os.default_user_agent().to_string());
            }
            if overrides.webgl_vendor.is_none() {
                overrides.webgl_vendor = Some(os.default_webgl_vendor().to_string());
            }
            if overrides.webgl_renderer.is_none() {
                overrides.webgl_renderer = Some(os.default_webgl_renderer().to_string());
            }
            if overrides.hardware_concurrency.is_none() {
                overrides.hardware_concurrency = Some(os.default_hardware_concurrency());
            }
            if overrides.device_memory.is_none() {
                overrides.device_memory = Some(os.default_device_memory());
            }
            if overrides.screen_width.is_none() && overrides.screen_height.is_none() {
                let (w, h) = os.default_screen_size();
                overrides.screen_width = Some(w);
                overrides.screen_height = Some(h);
            }
        }
    }

    // Coherent hardware/GPU/screen fallback when a custom User-Agent claims a
    // non-host or mobile OS without explicit hardware footprint overrides.
    if let Some(ua) = overrides.user_agent.as_deref() {
        let lower = ua.to_ascii_lowercase();
        if lower.contains("iphone") || lower.contains("ipad") || lower.contains("ipod") {
            let is_ipad = lower.contains("ipad");
            if overrides.webgl_vendor.is_none() {
                overrides.webgl_vendor = Some("Apple Inc.".to_string());
            }
            if overrides.webgl_renderer.is_none() {
                overrides.webgl_renderer = Some("Apple GPU".to_string());
            }
            if overrides.hardware_concurrency.is_none() {
                overrides.hardware_concurrency = Some(6);
            }
            if overrides.screen_width.is_none() && overrides.screen_height.is_none() {
                let (w, h) = if is_ipad { (820, 1180) } else { (390, 844) };
                overrides.screen_width = Some(w);
                overrides.screen_height = Some(h);
            }
        } else if lower.contains("android") {
            if overrides.webgl_vendor.is_none() {
                overrides.webgl_vendor = Some("Google Inc. (ARM)".to_string());
            }
            if overrides.webgl_renderer.is_none() {
                overrides.webgl_renderer =
                    Some("ANGLE (ARM, Mali-G715-Immortalis MC7, OpenGL ES 3.2)".to_string());
            }
            if overrides.hardware_concurrency.is_none() {
                overrides.hardware_concurrency = Some(8);
            }
            if overrides.device_memory.is_none() {
                overrides.device_memory = Some(8);
            }
            if overrides.screen_width.is_none() && overrides.screen_height.is_none() {
                overrides.screen_width = Some(412);
                overrides.screen_height = Some(915);
            }
        } else {
            let ua_os = if lower.contains("windows") {
                Some(crate::ClaimedOs::Windows)
            } else if lower.contains("x11") || lower.contains("linux") {
                Some(crate::ClaimedOs::Linux)
            } else if lower.contains("macintosh") || lower.contains("mac os x") {
                Some(crate::ClaimedOs::Macos)
            } else {
                None
            };
            if let Some(os) = ua_os {
                if os.as_str() != std::env::consts::OS {
                    if overrides.webgl_vendor.is_none() {
                        overrides.webgl_vendor = Some(os.default_webgl_vendor().to_string());
                    }
                    if overrides.webgl_renderer.is_none() {
                        overrides.webgl_renderer = Some(os.default_webgl_renderer().to_string());
                    }
                    if overrides.hardware_concurrency.is_none() {
                        overrides.hardware_concurrency = Some(os.default_hardware_concurrency());
                    }
                    if overrides.device_memory.is_none() {
                        overrides.device_memory = Some(os.default_device_memory());
                    }
                    if overrides.screen_width.is_none() && overrides.screen_height.is_none() {
                        let (w, h) = os.default_screen_size();
                        overrides.screen_width = Some(w);
                        overrides.screen_height = Some(h);
                    }
                }
            }
        }
    }

    overrides
}

/// Validates a homepage URL stored on [`BrowserSettings`].
fn validate_homepage(home: &str) -> Result<(), DomainError> {
    let trimmed = home.trim();
    if trimmed.is_empty() {
        return Err(DomainError::InvalidHomepage {
            reason: "it must not be empty",
        });
    }
    if home.len() > MAX_HOMEPAGE_BYTES {
        return Err(DomainError::HomepageTooLong {
            max: MAX_HOMEPAGE_BYTES,
            got: home.len(),
        });
    }
    if home.contains(['\r', '\n', '\0']) {
        return Err(DomainError::InvalidHomepage {
            reason: "it contains a line break or a null byte",
        });
    }
    // Schemes Chrome treats as a navigable homepage. Reject everything else
    // (javascript:, data:, file:, …) so a stored value cannot become a script
    // URL or a local-file pivot via Preferences / the home button.
    let lower = trimmed.to_ascii_lowercase();
    let ok = lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("about:")
        || lower.starts_with("chrome://");
    if !ok {
        return Err(DomainError::InvalidHomepage {
            reason: "it must be an http(s), about:, or chrome: URL",
        });
    }
    Ok(())
}

/// Keeps an error message bounded.
///
/// The offending argument is echoed back so the person can see which one was
/// wrong, but a caller who pasted an entire file into the field should not get
/// it all reflected back into an error toast.
fn truncate_for_error(arg: &str) -> String {
    const MAX: usize = 64;
    if arg.chars().count() <= MAX {
        return arg.to_string();
    }
    let head: String = arg.chars().take(MAX).collect();
    format!("{head}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_what_the_browser_already_did() {
        let s = BrowserSettings::default();
        assert!(!s.headless, "headful is the shipped behaviour");
        assert!(s.user_agent.is_none(), "no user agent override by default");
        assert!(
            !s.auto_adjust_from_proxy_geo,
            "proxy geo auto-adjust is opt-in"
        );
        assert_eq!(s.homepage.as_deref(), Some(DEFAULT_HOMEPAGE));
        assert!(!s.hide_automation);
        assert!(s.extra_args.is_empty());
        assert_eq!(s, BrowserSettings::default());
    }

    /// A profile that gains this field must launch exactly as it did before.
    #[test]
    fn defaults_validate() {
        assert!(BrowserSettings::default().validate().is_ok());
    }

    #[test]
    fn deserialising_a_partial_object_fills_in_the_defaults() {
        // A stored settings blob written by an older version will be missing
        // fields added later. Missing must mean "default", never "error", or
        // every profile breaks on upgrade.
        let s: BrowserSettings = serde_json::from_str(r#"{"headless":true}"#).unwrap();
        assert!(s.headless);
        assert!(!s.hide_automation, "an absent field takes the default");
        assert!(s.user_agent.is_none());
        assert!(
            !s.auto_adjust_from_proxy_geo,
            "absent auto_adjust_from_proxy_geo must default off"
        );
    }

    #[test]
    fn the_empty_object_fills_field_defaults_not_new_profile_defaults() {
        // Container `serde(default)` fills most fields from `Default`, but
        // `homepage` has a field-level default of `None` so an older stored
        // blob that omits the key is not redirected to a homepage on upgrade.
        // New profiles still get `DEFAULT_HOMEPAGE` via `BrowserSettings::default()`.
        let s: BrowserSettings = serde_json::from_str("{}").unwrap();
        assert!(!s.headless);
        assert!(s.homepage.is_none());
        assert_eq!(
            BrowserSettings::default().homepage.as_deref(),
            Some(DEFAULT_HOMEPAGE)
        );
    }

    /// The whole point of the deny list. Each of these, if settable, breaks an
    /// isolation guarantee rather than a preference.
    #[test]
    fn isolation_critical_flags_cannot_be_overridden() {
        for flag in [
            "--user-data-dir=/tmp/shared",
            "--user-data-dir /tmp/shared",
            "-proxy-server=socks5://elsewhere:1080",
            "--no-proxy-server",
            "--remote-debugging-port=9222",
            "--remote-debugging-pipe",
            "--proxy-server=socks5://elsewhere:1080",
            "--host-resolver-rules=MAP * 127.0.0.1:1",
            "--no-first-run",
        ] {
            let s = BrowserSettings {
                extra_args: vec![flag.to_string()],
                ..Default::default()
            };
            assert!(
                matches!(s.validate(), Err(DomainError::ReservedArg { .. })),
                "{flag} should be refused"
            );
        }
    }

    /// A deny list that only matched one spelling would be bypassed by using
    /// the other, so the match is on the name alone and case-insensitively.
    #[test]
    fn the_deny_list_is_not_case_sensitive() {
        let s = BrowserSettings {
            extra_args: vec!["--USER-DATA-DIR=/tmp/shared".into()],
            ..Default::default()
        };
        assert!(matches!(s.validate(), Err(DomainError::ReservedArg { .. })));
    }

    #[test]
    fn a_prefix_of_a_reserved_flag_is_not_reserved() {
        // `--user-data-dir-extra` is a different flag. Refusing it would be the
        // deny list being wrong in the other direction.
        let s = BrowserSettings {
            extra_args: vec!["--user-data-dir-extra=1".into()],
            ..Default::default()
        };
        assert!(s.validate().is_ok());
    }

    #[test]
    fn ordinary_flags_are_allowed() {
        let s = BrowserSettings {
            extra_args: vec![
                "--disable-gpu".into(),
                "--window-size=800,600".into(),
                "--lang=en-GB".into(),
            ],
            ..Default::default()
        };
        assert!(s.validate().is_ok());
    }

    /// The user agent goes into a header, so a CRLF in it is a header split.
    #[test]
    fn a_user_agent_cannot_inject_a_header() {
        let s = BrowserSettings {
            user_agent: Some("Mozilla/5.0\r\nX-Injected: 1".into()),
            ..Default::default()
        };
        assert!(matches!(s.validate(), Err(DomainError::InvalidUserAgent)));
    }

    #[test]
    fn an_overlong_user_agent_is_rejected() {
        let s = BrowserSettings {
            user_agent: Some("x".repeat(MAX_USER_AGENT_BYTES + 1)),
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::UserAgentTooLong { .. })
        ));
    }

    #[test]
    fn accept_languages_cannot_inject_a_header() {
        let s = BrowserSettings {
            accept_languages: Some("en\nX: 1".into()),
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::InvalidAcceptLanguages)
        ));
    }

    #[test]
    fn an_extra_arg_cannot_carry_a_null_byte() {
        let s = BrowserSettings {
            extra_args: vec!["--flag=a\0b".into()],
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::InvalidExtraArg { .. })
        ));
    }

    #[test]
    fn too_many_extra_args_is_a_dos_guard() {
        let s = BrowserSettings {
            extra_args: (0..=MAX_EXTRA_ARGS).map(|i| format!("--f{i}")).collect(),
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::TooManyExtraArgs { .. })
        ));
    }

    #[test]
    fn an_error_does_not_echo_an_entire_pasted_file() {
        let long = format!("--flag={}", "a".repeat(4096));
        let s = BrowserSettings {
            extra_args: vec![long],
            ..Default::default()
        };
        let msg = s.validate().unwrap_err().to_string();
        assert!(msg.len() < 200, "error message was {} bytes", msg.len());
    }

    #[test]
    fn arg_names_are_extracted_without_their_values() {
        let s = BrowserSettings {
            extra_args: vec!["--lang=en-GB".into(), "--mute-audio".into()],
            ..Default::default()
        };
        assert_eq!(s.extra_arg_names(), vec!["--lang", "--mute-audio"]);
    }

    #[test]
    fn a_settings_blob_round_trips() {
        let s = BrowserSettings {
            headless: true,
            user_agent: Some("Test/1.0".into()),
            accept_languages: Some("en-GB".into()),
            timezone: Some("Europe/London".into()),
            homepage: Some("https://example.com/".into()),
            auto_adjust_from_proxy_geo: true,
            hide_automation: true,
            auto_purge_waf_on_egress_change: true,
            humanize_input: true,
            agent_presence: AgentPresenceMode::CoPilot,
            harness: crate::profile::ProfileHarness::GrokStrict,
            require_coherence_ready: true,
            allow_geo_mismatch: true,
            default_max_steps: Some(40),
            hardware_concurrency: Some(8),
            device_memory: Some(16),
            webgl_vendor: Some("Google Inc. (NVIDIA)".into()),
            webgl_renderer: Some(
                "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)".into(),
            ),
            canvas_noise: true,
            audio_noise: true,
            client_rects_noise: true,
            media_devices_spoof: true,
            noise_seed: Some(0x9E37_79B9),
            screen_width: Some(1920),
            screen_height: Some(1080),
            extra_args: vec!["--mute-audio".into()],
            extensions: vec!["/opt/extensions/ublock".into()],
        };
        let j = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<BrowserSettings>(&j).unwrap(), s);
    }

    #[test]
    fn non_host_claimed_os_identity_populates_coherent_hardware_footprint() {
        let mut id = crate::GeoIdentity::new("Europe/Berlin", "de-DE", 52.52, 13.405);
        id.claimed_os = crate::ClaimedOs::Windows;
        let o = resolve_post_launch_overrides(&BrowserSettings::default(), Some(&id), None);
        assert!(o.user_agent.as_deref().unwrap().contains("Windows NT 10.0"));
        assert_eq!(o.webgl_vendor.as_deref(), Some("Google Inc. (Intel)"));
        assert!(o
            .webgl_renderer
            .as_deref()
            .unwrap()
            .contains("Intel(R) UHD Graphics"));
        assert_eq!(o.hardware_concurrency, Some(8));
        assert_eq!(o.device_memory, Some(8));
        assert_eq!(o.screen_width, Some(1920));
        assert_eq!(o.screen_height, Some(1080));
    }

    #[test]
    fn hardware_footprint_fields_validate_bounds() {
        let bad_cores = BrowserSettings {
            hardware_concurrency: Some(0),
            ..Default::default()
        };
        assert!(matches!(
            bad_cores.validate(),
            Err(DomainError::InvalidHardwareConcurrency { .. })
        ));

        let bad_mem = BrowserSettings {
            device_memory: Some(256),
            ..Default::default()
        };
        assert!(matches!(
            bad_mem.validate(),
            Err(DomainError::InvalidDeviceMemory { .. })
        ));

        let bad_vendor = BrowserSettings {
            webgl_vendor: Some("Google\nInc".into()),
            ..Default::default()
        };
        assert!(matches!(
            bad_vendor.validate(),
            Err(DomainError::InvalidWebglVendor { .. })
        ));

        let bad_renderer = BrowserSettings {
            webgl_renderer: Some("   ".into()),
            ..Default::default()
        };
        assert!(matches!(
            bad_renderer.validate(),
            Err(DomainError::InvalidWebglRenderer { .. })
        ));
    }

    // ---- homepage validation ----

    #[test]
    fn a_https_homepage_is_accepted() {
        let s = BrowserSettings {
            homepage: Some("https://example.com/home".into()),
            ..Default::default()
        };
        assert!(s.validate().is_ok());
    }

    #[test]
    fn about_blank_is_an_allowed_homepage() {
        let s = BrowserSettings {
            homepage: Some("about:blank".into()),
            ..Default::default()
        };
        assert!(s.validate().is_ok());
    }

    #[test]
    fn a_javascript_homepage_is_rejected() {
        let s = BrowserSettings {
            homepage: Some("javascript:alert(1)".into()),
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::InvalidHomepage { .. })
        ));
    }

    #[test]
    fn a_homepage_cannot_carry_a_line_break() {
        let s = BrowserSettings {
            homepage: Some("https://example.com/\r\nX".into()),
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::InvalidHomepage { .. })
        ));
    }

    #[test]
    fn an_overlong_homepage_is_rejected() {
        let s = BrowserSettings {
            homepage: Some(format!(
                "https://example.com/{}",
                "x".repeat(MAX_HOMEPAGE_BYTES)
            )),
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::HomepageTooLong { .. })
        ));
    }

    #[test]
    fn homepage_in_extra_args_is_refused() {
        let s = BrowserSettings {
            extra_args: vec!["--homepage=https://evil.example/".into()],
            ..Default::default()
        };
        assert!(matches!(s.validate(), Err(DomainError::ReservedArg { .. })));
    }

    #[test]
    fn deserialising_without_homepage_gives_none() {
        let s: BrowserSettings = serde_json::from_str(r#"{"headless":true}"#).unwrap();
        assert!(
            s.homepage.is_none(),
            "absent homepage must not invent a URL on upgrade"
        );
    }

    // ---- extension validation ----

    #[test]
    fn a_valid_extension_path_is_accepted() {
        let s = BrowserSettings {
            extensions: vec!["/opt/extensions/ublock".into()],
            ..Default::default()
        };
        assert!(s.validate().is_ok());
    }

    #[test]
    fn multiple_valid_extension_paths_are_accepted() {
        let s = BrowserSettings {
            extensions: vec![
                "/opt/extensions/ublock".into(),
                "/home/user/.config/hollow/my-ext".into(),
            ],
            ..Default::default()
        };
        assert!(s.validate().is_ok());
    }

    #[test]
    fn an_empty_extension_path_is_rejected() {
        let s = BrowserSettings {
            extensions: vec!["".into()],
            ..Default::default()
        };
        assert!(matches!(s.validate(), Err(DomainError::EmptyExtensionPath)));
    }

    #[test]
    fn a_whitespace_only_extension_path_is_rejected() {
        let s = BrowserSettings {
            extensions: vec!["   ".into()],
            ..Default::default()
        };
        assert!(matches!(s.validate(), Err(DomainError::EmptyExtensionPath)));
    }

    #[test]
    fn an_overlong_extension_path_is_rejected() {
        let s = BrowserSettings {
            extensions: vec!["x".repeat(MAX_EXTENSION_PATH_BYTES + 1)],
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::ExtensionPathTooLong { .. })
        ));
    }

    #[test]
    fn too_many_extensions_is_rejected() {
        let s = BrowserSettings {
            extensions: (0..=MAX_EXTENSIONS).map(|i| format!("/ext/{i}")).collect(),
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::TooManyExtensions { .. })
        ));
    }

    #[test]
    fn a_control_character_in_an_extension_path_is_rejected() {
        let s = BrowserSettings {
            extensions: vec!["/opt/ext/bad\0dir".into()],
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::InvalidExtensionPath { .. })
        ));
    }

    #[test]
    fn a_comma_in_an_extension_path_is_rejected() {
        let s = BrowserSettings {
            extensions: vec!["/opt/ext/a,/opt/ext/b".into()],
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::InvalidExtensionPath { .. })
        ));
    }

    /// `--load-extension` is now managed through the `extensions` field,
    /// so it must be refused in `extra_args`.
    #[test]
    fn load_extension_in_extra_args_is_refused() {
        let s = BrowserSettings {
            extra_args: vec!["--load-extension=/tmp/evil".into()],
            ..Default::default()
        };
        assert!(matches!(s.validate(), Err(DomainError::ReservedArg { .. })));
    }

    #[test]
    fn disable_extensions_in_extra_args_is_refused() {
        let s = BrowserSettings {
            extra_args: vec!["--disable-extensions".into()],
            ..Default::default()
        };
        assert!(matches!(s.validate(), Err(DomainError::ReservedArg { .. })));
    }

    #[test]
    fn the_defaults_have_no_extensions() {
        assert!(BrowserSettings::default().extensions.is_empty());
    }

    #[test]
    fn deserialising_without_extensions_gives_an_empty_list() {
        let s: BrowserSettings = serde_json::from_str(r#"{"headless":true}"#).unwrap();
        assert!(s.extensions.is_empty());
    }

    #[test]
    fn timezone_validation_accepts_iana_and_utc_and_rejects_malformed_ids() {
        for valid in [
            "UTC",
            "GMT",
            "Australia/Sydney",
            "America/New_York",
            "America/Argentina/Buenos_Aires",
            "Etc/UTC",
            "Etc/GMT+5",
        ] {
            let s = BrowserSettings {
                timezone: Some(valid.into()),
                ..Default::default()
            };
            assert!(s.validate().is_ok(), "{valid} should be accepted");
        }

        for invalid in [
            "",
            "   ",
            "Mars",
            "EST",
            "/",
            "Australia/",
            "/Sydney",
            "Europe/ Berlin",
            "Europe/Berlin\n",
            "Europe/Berlin\0",
        ] {
            let s = BrowserSettings {
                timezone: Some(invalid.into()),
                ..Default::default()
            };
            assert!(
                matches!(s.validate(), Err(DomainError::InvalidTimezone(_))),
                "{invalid:?} should be rejected"
            );
        }
    }

    #[test]
    fn ios_and_android_user_agents_populate_mobile_gpu_and_screen_overrides() {
        let iphone = BrowserSettings {
            user_agent: Some(
                "Mozilla/5.0 (iPhone; CPU iPhone OS 18_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Mobile/15E148 Safari/604.1"
                    .into(),
            ),
            ..Default::default()
        };
        let o_iphone = resolve_post_launch_overrides(&iphone, None, None);
        assert_eq!(o_iphone.webgl_vendor.as_deref(), Some("Apple Inc."));
        assert_eq!(o_iphone.webgl_renderer.as_deref(), Some("Apple GPU"));
        assert_eq!(o_iphone.screen_width, Some(390));
        assert_eq!(o_iphone.screen_height, Some(844));

        let ipad = BrowserSettings {
            user_agent: Some(
                "Mozilla/5.0 (iPad; CPU OS 18_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Mobile/15E148 Safari/604.1"
                    .into(),
            ),
            ..Default::default()
        };
        let o_ipad = resolve_post_launch_overrides(&ipad, None, None);
        assert_eq!(o_ipad.webgl_vendor.as_deref(), Some("Apple Inc."));
        assert_eq!(o_ipad.webgl_renderer.as_deref(), Some("Apple GPU"));
        assert_eq!(o_ipad.screen_width, Some(820));
        assert_eq!(o_ipad.screen_height, Some(1180));

        let android = BrowserSettings {
            user_agent: Some(
                "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36"
                    .into(),
            ),
            ..Default::default()
        };
        let o_android = resolve_post_launch_overrides(&android, None, None);
        assert_eq!(o_android.screen_width, Some(412));
        assert_eq!(o_android.screen_height, Some(915));
    }

    mod fingerprint_spec {
        use super::*;

        fn full_overrides() -> PostLaunchOverrides {
            PostLaunchOverrides {
                user_agent: Some(
                    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36"
                        .into(),
                ),
                accept_languages: Some("de-DE,de;q=0.9,en;q=0.8".into()),
                timezone: Some("Europe/Berlin".into()),
                geolocation: Some(GeolocationOverride {
                    latitude: 52.52,
                    longitude: 13.405,
                    accuracy_metres: 100.0,
                }),
                hardware_concurrency: Some(8),
                device_memory: Some(16),
                webgl_vendor: Some("Apple Inc.".into()),
                webgl_renderer: Some("Apple GPU".into()),
                canvas_noise: true,
                audio_noise: true,
                client_rects_noise: true,
                media_devices_spoof: true,
                noise_seed: Some(0x0123_4567_89ab_cdef),
                screen_width: Some(1512),
                screen_height: Some(982),
                connection_rtt_ms: Some(42),
            }
        }

        #[test]
        fn from_overrides_carries_every_field() {
            let spec = FingerprintSpec::from_overrides(&full_overrides());
            assert_eq!(spec.v, FINGERPRINT_SPEC_VERSION);
            assert_eq!(
                spec.user_agent
                    .as_deref()
                    .map(|ua| ua.contains("Macintosh")),
                Some(true)
            );
            assert_eq!(
                spec.accept_languages.as_deref(),
                Some("de-DE,de;q=0.9,en;q=0.8")
            );
            assert_eq!(spec.timezone.as_deref(), Some("Europe/Berlin"));
            assert_eq!(spec.geolocation.as_ref().map(|g| g.latitude), Some(52.52));
            assert_eq!(spec.hardware_concurrency, Some(8));
            assert_eq!(spec.device_memory, Some(16));
            assert_eq!(spec.webgl_vendor.as_deref(), Some("Apple Inc."));
            assert_eq!(spec.webgl_renderer.as_deref(), Some("Apple GPU"));
            assert!(spec.canvas_noise && spec.audio_noise && spec.client_rects_noise);
            assert!(spec.media_devices_spoof);
            assert_eq!(spec.noise_seed, Some(0x0123_4567_89ab_cdef));
            assert_eq!(spec.screen_width, Some(1512));
            assert_eq!(spec.screen_height, Some(982));
            assert_eq!(spec.connection_rtt_ms, Some(42));
        }

        #[test]
        fn json_round_trip_is_lossless() {
            let spec = FingerprintSpec::from_overrides(&full_overrides());
            let raw = serde_json::to_string_pretty(&spec).unwrap();
            assert_eq!(FingerprintSpec::from_json(&raw).unwrap(), spec);
        }

        #[test]
        fn empty_overrides_serialize_to_the_minimal_contract() {
            let spec = FingerprintSpec::from_overrides(&PostLaunchOverrides::default());
            let raw = serde_json::to_string(&spec).unwrap();
            // Only the version survives: an unconfigured profile must not carry
            // host identity into a spec file by accident of the format.
            assert_eq!(raw, "{\"v\":1}");
        }

        #[test]
        fn future_version_is_refused_not_guessed() {
            let spec = FingerprintSpec::from_overrides(&full_overrides());
            let mut value = serde_json::to_value(&spec).unwrap();
            value["v"] = serde_json::json!(FINGERPRINT_SPEC_VERSION + 1);
            let raw = serde_json::to_string(&value).unwrap();
            assert!(matches!(
                FingerprintSpec::from_json(&raw).unwrap_err(),
                DomainError::FingerprintSpecVersion { .. }
            ));
        }

        #[test]
        fn missing_version_is_refused() {
            let spec = FingerprintSpec::from_overrides(&full_overrides());
            let mut value = serde_json::to_value(&spec).unwrap();
            value.as_object_mut().unwrap().remove("v");
            let raw = serde_json::to_string(&value).unwrap();
            assert!(matches!(
                FingerprintSpec::from_json(&raw).unwrap_err(),
                DomainError::FingerprintSpecUnreadable { .. }
            ));
        }

        #[test]
        fn corrupt_json_is_refused() {
            assert!(matches!(
                FingerprintSpec::from_json("{ not json").unwrap_err(),
                DomainError::FingerprintSpecUnreadable { .. }
            ));
        }
    }
}
