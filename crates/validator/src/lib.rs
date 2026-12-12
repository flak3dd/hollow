//! Environment consistency checks for a running profile.
//!
//! # What this is for
//!
//! Hollow launches a real Chrome and drives it over CDP. That browser reports a
//! great deal about itself to any page that asks, and several of those reports
//! are *inconsistent with a browser a person is using*. A site that cross-checks
//! them - `navigator.webdriver` next to the WebGL renderer next to the plugin
//! list - learns far more from the disagreement than from any single value.
//!
//! This crate answers one question: **what does this browser give away?**
//!
//! # What this is not for
//!
//! It does not make a browser harder to detect. It reports; it does not patch.
//! Closing a finding means changing how the engine is launched or which flags it
//! carries, and that decision belongs to whoever owns the profile, not to a
//! library that quietly rewrites a launch command. A report that also silently
//! fixed half of what it found would be impossible to trust.
//!
//! Fingerprint *spoofing* - making the browser lie convincingly enough to
//! defeat detection - is a different project with a different threat model, and
//! this one does not attempt it.
//!
//! # Shape
//!
//! [`check`] is pure: a [`Snapshot`] in, a [`Report`] out, no I/O. That split is
//! deliberate. Every check is a comparison of an observed value against an
//! expected one, so all of them are testable by constructing a snapshot by hand,
//! including the cases that are awkward to provoke from a real browser.
//!
//! Only [`collect`] touches a browser.

pub mod cleanip;
pub mod coherence;
pub mod collect;
pub mod probe;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How much a finding matters.
///
/// Ordered by consequence, not by ease of fixing. A `Fatal` is something that
/// identifies the browser as automated on its own; a `Warning` is a signal that
/// only means something in combination with others.
/// Declaration order is the `Ord`, deliberately: the variants run from least to
/// most serious so that the derived ordering matches the reading order and
/// [`Severity::max`] is a plain `max`. Writing `Fatal` first would have made it
/// the *smallest* value, which is exactly the sort of inversion that turns a
/// severity ranking into its opposite without any test noticing.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// An oddity worth recording, not a detection signal.
    Info,
    /// Inconclusive alone, meaningful alongside others.
    Warning,
    /// A single value that identifies this as automated.
    Fatal,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Fatal => "fatal",
            Severity::Warning => "warning",
            Severity::Info => "info",
        }
    }
}

/// One problem, with enough context to act on it.
///
/// `check` is a stable identifier rather than a message so a caller can track a
/// finding across runs without parsing prose, and so a check can be renamed in a
/// message without breaking anyone's saved results.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Finding {
    pub check: String,
    pub severity: Severity,
    /// One line, no jargon.
    pub summary: String,
    /// What the browser actually said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observed: Option<String>,
    /// What it should have said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<String>,
    /// What to change, when the fix is not obvious from the summary.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remedy: Option<String>,
}

impl Finding {
    fn new(check: &str, severity: Severity, summary: impl Into<String>) -> Self {
        Self {
            check: check.to_string(),
            severity,
            summary: summary.into(),
            observed: None,
            expected: None,
            remedy: None,
        }
    }

    fn observed(mut self, v: impl Into<String>) -> Self {
        self.observed = Some(v.into());
        self
    }

    fn expected(mut self, v: impl Into<String>) -> Self {
        self.expected = Some(v.into());
        self
    }

    fn remedy(mut self, v: impl Into<String>) -> Self {
        self.remedy = Some(v.into());
        self
    }
}

/// What the browser told us, verbatim.
///
/// Every field is optional because a *missing* property is itself a finding: a
/// snapshot that deserialised `navigator.plugins` as "empty" would report
/// "no plugins" when the truth is "the property is gone", and those are
/// different problems with different fixes.
///
/// `default` on the container is load-bearing rather than convenient. A report
/// is written once and read back later, possibly by a newer build that has
/// added fields; without it, one absent key would fail the whole decode and
/// turn a stored report into a total loss instead of a partial one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Snapshot {
    pub user_agent: Option<String>,
    pub app_version: Option<String>,
    pub platform: Option<String>,
    pub vendor: Option<String>,
    /// `navigator.webdriver`.
    pub webdriver: Option<bool>,
    /// `navigator.languages`.
    pub languages: Option<Vec<String>>,
    pub hardware_concurrency: Option<u32>,
    pub device_memory: Option<f64>,
    pub max_touch_points: Option<u32>,
    /// `navigator.plugins`, by name.
    pub plugins: Option<Vec<String>>,
    /// `Notification.permission`.
    pub notification_permission: Option<String>,
    /// `navigator.permissions.query({name:'notifications'})`, when it answered.
    pub permissions_notifications: Option<String>,
    pub webgl_vendor: Option<String>,
    pub webgl_renderer: Option<String>,
    /// Whether `WEBGL_debug_renderer_info` was obtainable at all.
    pub webgl_debug_renderer_info: Option<bool>,
    pub screen_width: Option<u32>,
    pub screen_height: Option<u32>,
    pub screen_avail_width: Option<u32>,
    pub screen_color_depth: Option<u32>,
    pub timezone: Option<String>,
    /// Automation-injected globals found on `window`, by name.
    pub automation_globals: Vec<String>,
    /// Whether `document.documentElement` carries a `webdriver` attribute.
    pub webdriver_attribute: bool,
    /// Whether `window.chrome` exists.
    pub chrome_object: bool,
    /// `navigator.userAgentData.brands`, when the API exists.
    pub ua_brands: Option<Vec<String>>,
    /// `navigator.userAgentData.platform`, when the API exists.
    pub ua_platform: Option<String>,
    /// `navigator.userAgentData.mobile`, when the API exists.
    pub ua_mobile: Option<bool>,
    /// Whether a fresh same-origin iframe had `cdc_`-prefixed properties.
    pub iframe_cdc_properties: Vec<String>,
    /// Own symbols discovered on `Function.prototype.toString` (empty on native V8).
    #[serde(default)]
    pub function_tostring_symbols: Vec<String>,
    /// True when a fresh same-origin iframe's `Function.prototype.toString` exposed non-native getter source.
    #[serde(default)]
    pub iframe_tostring_leak: bool,
    /// Detected OS-sentinel font names from `document.fonts.check`.
    #[serde(default)]
    pub detected_os_fonts: Option<Vec<String>>,
    /// `navigator.gpu` adapter vendor (`apple`, `nvidia`, `intel`, `amd`, ...).
    #[serde(default)]
    pub webgpu_vendor: Option<String>,
    /// `navigator.gpu` adapter architecture (`metal-3`, `ampere`, `gen-12lp`, ...).
    #[serde(default)]
    pub webgpu_architecture: Option<String>,
    /// WebGL `MAX_TEXTURE_SIZE`.
    #[serde(default)]
    pub webgl_max_texture_size: Option<u32>,
    /// WebGL `SHADING_LANGUAGE_VERSION`.
    #[serde(default)]
    pub webgl_shading_language_version: Option<String>,
    /// `navigator.connection.effectiveType`.
    #[serde(default)]
    pub connection_effective_type: Option<String>,
    /// `navigator.connection.rtt` in milliseconds.
    #[serde(default)]
    pub connection_rtt: Option<u32>,
    /// Whether `navigator.getBattery` is exposed.
    #[serde(default)]
    pub battery_present: Option<bool>,
    /// Count of `speechSynthesis.getVoices()`.
    #[serde(default)]
    pub speech_voices_count: Option<u32>,
    /// `window.devicePixelRatio`.
    #[serde(default)]
    pub device_pixel_ratio: Option<f64>,
    /// `window.visualViewport.width`.
    #[serde(default)]
    pub visual_viewport_width: Option<u32>,
    /// Whether `matchMedia('(device-width: <screen.width>px)')` matched Blink's C++ layout engine.
    #[serde(default)]
    pub css_device_width_matches_screen: Option<bool>,
    /// `screen.isExtended`.
    #[serde(default)]
    pub screen_is_extended: Option<bool>,
    /// `navigator.pdfViewerEnabled`.
    #[serde(default)]
    pub pdf_viewer_enabled: Option<bool>,
    /// Whether `<video>.canPlayType('video/mp4; codecs="avc1.42E01E"')` succeeded.
    #[serde(default)]
    pub h264_supported: Option<bool>,
    /// True when an unproxied raw host IP candidate was gathered via WebRTC ICE.
    #[serde(default)]
    pub webrtc_host_ip_leak: bool,
    /// `navigator.platform` read from a fresh same-origin iframe (cross-realm parity).
    #[serde(default)]
    pub iframe_platform: Option<String>,
    /// `navigator.hardwareConcurrency` read from a fresh same-origin iframe.
    #[serde(default)]
    pub iframe_hardware_concurrency: Option<u32>,
    /// Whether `window.matchMedia('(device-width: ...)')` agrees with `screen.width`.
    #[serde(default)]
    pub css_device_width_matches: Option<bool>,
    /// Whether a solid-fill Canvas 2D readback remained bit-exact (no tamper noise on solid fills).
    #[serde(default)]
    pub canvas_solid_invariant: Option<bool>,
    /// Major Chromium version reported in `navigator.userAgentData.brands`.
    #[serde(default)]
    pub ua_brand_chrome_major: Option<u32>,
    /// `Intl.DateTimeFormat().resolvedOptions().locale`.
    #[serde(default)]
    pub intl_locale: Option<String>,
    /// Whether `window.isSecureContext` was true when the snapshot ran.
    #[serde(default)]
    pub is_secure_context: Option<bool>,
    /// Whether `window.matchMedia('(pointer: coarse)').matches` was true.
    #[serde(default)]
    pub pointer_coarse: Option<bool>,
    /// Whether `window.matchMedia('(hover: none)').matches` was true.
    #[serde(default)]
    pub hover_none: Option<bool>,
    /// Whether `Date.prototype.getTimezoneOffset()` agrees with `Intl.DateTimeFormat().resolvedOptions().timeZone`.
    #[serde(default)]
    pub tz_offset_matches_intl: Option<bool>,
}

/// What the browser ought to look like, for this host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Expectation {
    /// The host OS, e.g. `macos`. Used to check that platform and user agent
    /// agree, which is the one OS check possible without a reference browser.
    pub host_os: String,
    /// Hollow launches a real window, so a headless marker is always wrong.
    pub headless_expected: bool,
    /// Whether a software renderer is acceptable. False on any host with a GPU,
    /// because a software renderer is one of the strongest single tells there
    /// is - and it is inconsistent with a real user machine.
    pub software_gpu_expected: bool,
    /// Installed Chromium engine major version (e.g. `146`), when known, to catch
    /// User-Agent overrides claiming a milestone far ahead of or behind the binary.
    #[serde(default)]
    pub engine_major: Option<u32>,
    /// Whether this profile routes through a proxy (making any raw host WebRTC ICE IP fatal).
    #[serde(default)]
    pub proxied: bool,
}

impl Default for Expectation {
    fn default() -> Self {
        Self {
            host_os: std::env::consts::OS.to_string(),
            headless_expected: false,
            software_gpu_expected: false,
            engine_major: None,
            proxied: false,
        }
    }
}

/// The result of checking.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Report {
    pub findings: Vec<Finding>,
    /// The snapshot the findings came from, so a report is self-contained and a
    /// caller can see the evidence rather than only the conclusion.
    pub snapshot: Snapshot,
}

impl Report {
    /// No findings at all.
    pub fn is_clean(&self) -> bool {
        self.findings.is_empty()
    }

    /// The worst severity present, or `None` when clean. Ordering comes from
    /// `Severity`'s `Ord`, so this is `max` rather than a hand-rolled rule.
    pub fn worst(&self) -> Option<Severity> {
        self.findings.iter().map(|f| f.severity).max()
    }

    pub fn count_at(&self, severity: Severity) -> usize {
        self.findings
            .iter()
            .filter(|f| f.severity == severity)
            .count()
    }
}

/// Substrings that identify a software renderer.
///
/// These are the strings a virtualised or GPU-less machine produces. They are
/// also what a detection script looks for, so a browser emitting one is
/// self-identifying regardless of what everything else reports.
const SOFTWARE_RENDERERS: &[&str] = &[
    "swiftshader",
    "llvmpipe",
    "softwarerasterizer",
    "software rasterizer",
    "microsoft basic render",
    "mesa offscreen",
];

/// Globals that automation frameworks leave behind on `window`.
///
/// Each has been the give-away of a specific tool: `$cdc_` from ChromeDriver's
/// own instrumentation, `__playwright` and `__pw_` from Playwright,
/// `domAutomation` and `domAutomationController` from Selenium, `$chrome_asyncScriptInfo`
/// from very old headless Chrome.
///
/// `webdriver` is deliberately absent. It is a property of `Navigator`, not a
/// global on `window`, and it has its own check. Listing it here did double
/// duty: it matched nothing real, and because the match is a prefix test it
/// also flagged unrelated globals that merely start with the same letters.
const AUTOMATION_GLOBALS: &[&str] = &[
    "cdc_",
    "domautomation",
    "domautomationcontroller",
    "__playwright",
    "__pw_manual",
    "__nightmare",
    "callphantom",
    "_phantom",
    "$chrome_asyncscriptinfo",
    "$cdc_asdjflasutopfhvcuzmcj_",
];

/// Evaluates every check against a snapshot.
///
/// Pure and total: it always returns a report, and never panics on a partial
/// snapshot. An empty snapshot produces findings rather than an error, because a
/// probe that returned nothing is itself worth reporting and an exception thrown
/// at the call site would lose the reason.
pub fn check(snapshot: &Snapshot, expect: &Expectation) -> Report {
    let mut f = Vec::new();

    automation_globals(snapshot, &mut f);
    webdriver(snapshot, &mut f);
    headless(snapshot, expect, &mut f);
    platform_agreement(snapshot, expect, &mut f);
    client_hints_platform(snapshot, &mut f);
    gpu(snapshot, expect, &mut f);
    plugins(snapshot, &mut f);
    chrome_object(snapshot, &mut f);
    webdriver_attribute(snapshot, &mut f);
    iframe_instrumentation(snapshot, &mut f);
    ua_brands(snapshot, &mut f);
    permissions(snapshot, &mut f);
    sane_numbers(snapshot, &mut f);
    screen(snapshot, &mut f);
    languages(snapshot, &mut f);
    app_version(snapshot, &mut f);
    tostring_tamper(snapshot, &mut f);
    kernel_lag(snapshot, expect, &mut f);
    google_chrome_brand(snapshot, &mut f);
    font_os_coherence(snapshot, &mut f);
    webgpu_coherence(snapshot, &mut f);
    webgl_param_plausibility(snapshot, &mut f);
    connection_coherence(snapshot, &mut f);
    dpr_and_media_coherence(snapshot, &mut f);
    media_and_pdf_surface(snapshot, &mut f);
    webrtc_leak(snapshot, expect, &mut f);
    cross_realm_parity(snapshot, &mut f);
    canvas_solid_invariance(snapshot, &mut f);
    ua_brand_version_parity(snapshot, &mut f);

    f.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then_with(|| a.check.cmp(&b.check))
    });
    Report {
        findings: f,
        snapshot: snapshot.clone(),
    }
}

fn automation_globals(s: &Snapshot, out: &mut Vec<Finding>) {
    if s.automation_globals.is_empty() {
        return;
    }
    out.push(
        Finding::new(
            "automation.globals",
            Severity::Fatal,
            "the page can see globals that automation frameworks leave behind",
        )
        .observed(s.automation_globals.join(", "))
        .expected("none present")
        .remedy(
            "these are injected by the automation driver, not by a launch flag; \
             they cannot be removed from the outside once present",
        ),
    );
}

fn webdriver(s: &Snapshot, out: &mut Vec<Finding>) {
    match s.webdriver {
        Some(true) => out.push(
            Finding::new(
                "automation.webdriver",
                Severity::Fatal,
                "navigator.webdriver is true, which states outright that the browser is automated",
            )
            .observed("true")
            .expected("false")
            .remedy("launch with --disable-blink-features=AutomationControlled"),
        ),
        Some(false) => {}
        None => out.push(
            Finding::new(
                "automation.webdriver",
                Severity::Warning,
                "navigator.webdriver is undefined rather than false",
            )
            .observed("undefined")
            .expected("false")
            .remedy(
                "a real Chrome defines this; its absence usually means the property \
                 was deleted, which is more suspicious than leaving it alone",
            ),
        ),
    }
}

fn headless(s: &Snapshot, expect: &Expectation, out: &mut Vec<Finding>) {
    let Some(ua) = &s.user_agent else {
        return;
    };
    if ua.to_ascii_lowercase().contains("headless") {
        let severity = if expect.headless_expected {
            Severity::Info
        } else {
            Severity::Fatal
        };
        out.push(
            Finding::new(
                "os.headless_user_agent",
                severity,
                "the user agent contains \"Headless\"",
            )
            .observed(ua.clone())
            .expected("a user agent with no Headless token")
            .remedy(if expect.headless_expected {
                "expected: this profile is configured to run headless"
            } else {
                "Hollow launches a real window, so this marker should not appear"
            }),
        );
    }
}

/// The one OS check available without a reference browser: the platform and the
/// user agent are produced by different code paths, and a launch flag that
/// overrides one but not the other leaves them disagreeing.
fn platform_agreement(s: &Snapshot, expect: &Expectation, out: &mut Vec<Finding>) {
    let (Some(platform), Some(ua)) = (&s.platform, &s.user_agent) else {
        return;
    };

    let platform_says = os_token(platform);
    let ua_says = ua_os_token(ua);
    let (Some(p), Some(u)) = (platform_says, ua_says) else {
        return;
    };

    if p != u {
        out.push(
            Finding::new(
                "os.platform_ua_mismatch",
                Severity::Fatal,
                "navigator.platform and the user agent name different operating systems",
            )
            .observed(format!("platform says {p}, user agent says {u}"))
            .expected("the same operating system in both")
            .remedy(
                "these come from separate code paths, so overriding one without the \
                 other is the usual cause",
            ),
        );
        return;
    }

    if let Some(expected) = expected_os_token(expect) {
        if expected != p {
            out.push(
                Finding::new(
                    "os.unexpected_platform",
                    Severity::Warning,
                    "the browser reports an operating system this host does not run",
                )
                .observed(p)
                .expected(expected)
                .remedy("a mismatched OS is consistent with a leaked or reused profile"),
            );
        }
    }
}

fn gpu(s: &Snapshot, expect: &Expectation, out: &mut Vec<Finding>) {
    if s.webgl_debug_renderer_info == Some(false) {
        out.push(
            Finding::new(
                "gpu.no_debug_renderer_info",
                Severity::Warning,
                "WEBGL_debug_renderer_info is unavailable, so the renderer cannot be identified",
            )
            .expected("the extension present")
            .remedy(
                "blocking this extension is a common hardening step, but it also removes \
                 the one value a page would otherwise have to check",
            ),
        );
    }

    let renderer = match &s.webgl_renderer {
        Some(r) if !r.is_empty() => r.to_ascii_lowercase(),
        _ => {
            out.push(
                Finding::new(
                    "gpu.no_renderer",
                    Severity::Warning,
                    "no WebGL renderer string was obtainable",
                )
                .expected("a renderer string")
                .remedy(
                    "headless Chrome commonly reports nothing here; a real GPU almost \
                     always reports something",
                ),
            );
            return;
        }
    };

    let software = SOFTWARE_RENDERERS
        .iter()
        .find(|needle| renderer.contains(*needle))
        .copied();

    if software.is_some() {
        let severity = if expect.software_gpu_expected {
            Severity::Info
        } else {
            Severity::Fatal
        };
        out.push(
            Finding::new(
                "gpu.software_renderer",
                severity,
                "WebGL reports a software renderer, which most real machines do not have",
            )
            .observed(s.webgl_renderer.clone().unwrap_or_default())
            .expected("a hardware renderer")
            .remedy(if expect.software_gpu_expected {
                "expected: this host is configured for software rendering"
            } else {
                "software rendering usually means --disable-gpu, a virtualised host, or \
                 a headless launch"
            }),
        );
    }

    if let Some(ua) = &s.user_agent {
        if let Some(ua_os) = ua_os_token(ua) {
            let renderer_looks_apple = renderer.contains("apple") || renderer.contains("metal");
            let renderer_looks_d3d = renderer.contains("direct3d") || renderer.contains("d3d11");
            if (ua_os == "windows" || ua_os == "linux" || ua_os == "android")
                && renderer_looks_apple
            {
                out.push(
                    Finding::new(
                        "gpu.os_renderer_mismatch",
                        Severity::Fatal,
                        "WebGL renderer names an Apple GPU while the user agent claims a non-Apple OS",
                    )
                    .observed(format!(
                        "user agent says {ua_os}, WebGL renderer is {}",
                        s.webgl_renderer.as_deref().unwrap_or_default()
                    ))
                    .expected("a WebGL renderer consistent with the claimed operating system")
                    .remedy(
                        "select a matching Hardware & WebGL Blueprint on the profile's Browser tab so the unmasked renderer agrees with the User-Agent OS",
                    ),
                );
            } else if (ua_os == "macos" || ua_os == "ios" || ua_os == "linux" || ua_os == "android")
                && renderer_looks_d3d
            {
                out.push(
                    Finding::new(
                        "gpu.os_renderer_mismatch",
                        Severity::Fatal,
                        "WebGL renderer names Direct3D while the user agent claims a non-Windows OS",
                    )
                    .observed(format!(
                        "user agent says {ua_os}, WebGL renderer is {}",
                        s.webgl_renderer.as_deref().unwrap_or_default()
                    ))
                    .expected("a WebGL renderer consistent with the claimed OS (no Direct3D on macOS/iOS/Linux/Android)")
                    .remedy(
                        "select a matching Hardware & WebGL Blueprint on the profile's Browser tab so the unmasked renderer agrees with the User-Agent OS",
                    ),
                );
            }
        }
    }
}

fn is_mobile_snapshot(s: &Snapshot) -> bool {
    s.ua_mobile == Some(true)
        || s.user_agent
            .as_deref()
            .and_then(ua_os_token)
            .is_some_and(|os| matches!(os, "android" | "ios"))
}

fn is_ios_webkit_safari_ua(ua: &str) -> bool {
    ua_os_token(ua) == Some("ios") && !ua.contains("CriOS") && !ua.contains("Chrome/")
}

fn plugins(s: &Snapshot, out: &mut Vec<Finding>) {
    let names = match &s.plugins {
        Some(n) => n,
        None => {
            out.push(
                Finding::new(
                    "os.no_plugins",
                    Severity::Warning,
                    "navigator.plugins is undefined",
                )
                .expected("a defined PluginArray instance")
                .remedy("real browsers always define navigator.plugins (5 PDF entries on desktop Chrome, 0 entries on mobile)"),
            );
            return;
        }
    };

    if is_mobile_snapshot(s) {
        if !names.is_empty() {
            out.push(
                Finding::new(
                    "os.mobile_pdf_plugins_leak",
                    Severity::Warning,
                    "navigator.plugins exposes desktop PDF viewer entries under a mobile User-Agent",
                )
                .observed(format!("{} plugins ({})", names.len(), names.join(", ")))
                .expected("0 plugins on Android and iOS browsers")
                .remedy("disable desktop PDF viewer plugins on mobile blueprints (plugins.always_open_pdf_externally=true)"),
            );
        }
        return;
    }

    // A plugin list of exactly zero on desktop is a well-known headless tell; the
    // modern desktop PDF list has 5 entries.
    if names.is_empty() {
        out.push(
            Finding::new(
                "os.empty_plugins",
                Severity::Warning,
                "navigator.plugins is empty",
            )
            .observed("0 plugins")
            .expected("at least one entry")
            .remedy("an empty plugin list is a standard headless signal"),
        );
    }
}

fn chrome_object(s: &Snapshot, out: &mut Vec<Finding>) {
    if let Some(ua) = s.user_agent.as_deref() {
        if is_ios_webkit_safari_ua(ua) {
            if s.chrome_object {
                out.push(
                    Finding::new(
                        "os.ios_safari_chrome_object",
                        Severity::Warning,
                        "window.chrome is present under an iOS Mobile Safari User-Agent",
                    )
                    .observed("window.chrome present")
                    .expected("window.chrome undefined on Mobile Safari")
                    .remedy("remove window.chrome when emulating non-CriOS Mobile Safari on iOS"),
                );
            }
            if s.vendor.as_deref() == Some("Google Inc.") {
                out.push(
                    Finding::new(
                        "os.ios_vendor_mismatch",
                        Severity::Warning,
                        "navigator.vendor reports 'Google Inc.' under an iOS User-Agent",
                    )
                    .observed("Google Inc.")
                    .expected("Apple Computer, Inc.")
                    .remedy("align navigator.vendor to 'Apple Computer, Inc.' for iOS WebKit blueprints"),
                );
            }
            return;
        }
    }
    if !s.chrome_object {
        out.push(
            Finding::new(
                "os.no_chrome_object",
                Severity::Warning,
                "window.chrome is missing",
            )
            .observed("absent")
            .expected("present")
            .remedy("real Chrome defines it; its absence is a long-known automation tell"),
        );
    }
}

fn webdriver_attribute(s: &Snapshot, out: &mut Vec<Finding>) {
    if s.webdriver_attribute {
        out.push(
            Finding::new(
                "automation.webdriver_attribute",
                Severity::Fatal,
                "the document element carries a webdriver attribute",
            )
            .observed("present")
            .expected("absent")
            .remedy(
                "this attribute is set by Chrome itself when automation is enabled, \
                 independently of the navigator property",
            ),
        );
    }
}

fn iframe_instrumentation(s: &Snapshot, out: &mut Vec<Finding>) {
    if s.iframe_cdc_properties.is_empty() {
        return;
    }
    out.push(
        Finding::new(
            "automation.iframe_cdc",
            Severity::Fatal,
            "a fresh same-origin iframe carries properties that only instrumentation adds",
        )
        .observed(s.iframe_cdc_properties.join(", "))
        .expected("a plain empty iframe contentWindow")
        .remedy(
            "these appear on iframe content windows and are reachable even when the \
             top-level window looks clean",
        ),
    );
}

fn ua_brands(s: &Snapshot, out: &mut Vec<Finding>) {
    let Some(brands) = &s.ua_brands else { return };
    if brands
        .iter()
        .any(|b| b.to_ascii_lowercase().contains("headless"))
    {
        out.push(
            Finding::new(
                "os.headless_ua_brands",
                Severity::Fatal,
                "userAgentData brands include Headless",
            )
            .observed(brands.join(", "))
            .expected("no Headless brand")
            .remedy("the brand list is separate from the user agent string and must match it"),
        );
    }
}

fn cross_realm_parity(s: &Snapshot, out: &mut Vec<Finding>) {
    if let (Some(main_p), Some(iframe_p)) = (&s.platform, &s.iframe_platform) {
        if main_p != iframe_p {
            out.push(
                Finding::new(
                    "realm.iframe_platform_mismatch",
                    Severity::Fatal,
                    "a fresh same-origin iframe reports a different navigator.platform than the top window",
                )
                .observed(format!("top={main_p}, iframe={iframe_p}"))
                .expected("identical platform across main window and same-origin iframes")
                .remedy("ensure footprint overrides propagate synchronously to newly created iframes"),
            );
        }
    }
    if let (Some(main_c), Some(iframe_c)) = (s.hardware_concurrency, s.iframe_hardware_concurrency)
    {
        if main_c != iframe_c {
            out.push(
                Finding::new(
                    "realm.iframe_hardware_mismatch",
                    Severity::Warning,
                    "a fresh same-origin iframe reports a different hardwareConcurrency than the top window",
                )
                .observed(format!("top={main_c}, iframe={iframe_c}"))
                .expected("identical hardwareConcurrency across realms")
                .remedy("ensure hardware overrides propagate synchronously to same-origin iframes"),
            );
        }
    }
    if s.css_device_width_matches == Some(false) {
        out.push(
            Finding::new(
                "realm.css_screen_mismatch",
                Severity::Warning,
                "CSS @media (device-width) disagrees with window.screen.width",
            )
            .observed(format!(
                "screen.width={:?}, matchMedia=false",
                s.screen_width
            ))
            .expected("matchMedia('(device-width: ...)') to match screen.width")
            .remedy(
                "apply Emulation.setDeviceMetricsOverride alongside Screen prototype overrides",
            ),
        );
    }
}

fn canvas_solid_invariance(s: &Snapshot, out: &mut Vec<Finding>) {
    if s.canvas_solid_invariant == Some(false) {
        out.push(
            Finding::new(
                "entropy.canvas_solid_tamper",
                Severity::Fatal,
                "a solid-color Canvas 2D readback had modified pixels, revealing unconditional noise injection",
            )
            .observed("solid fill altered")
            .expected("bit-exact solid fill pixels")
            .remedy("restrict canvas noise to anti-aliased and edge-transition pixels"),
        );
    }
}

fn ua_brand_version_parity(s: &Snapshot, out: &mut Vec<Finding>) {
    let (Some(ua), Some(brand_major)) = (&s.user_agent, s.ua_brand_chrome_major) else {
        return;
    };
    let Some(pos) = ua.find("Chrome/") else {
        return;
    };
    let rest = &ua[pos + 7..];
    let Some(ua_major) = rest
        .split(['.', ' ', ';', ')'])
        .next()
        .and_then(|v| v.parse::<u32>().ok())
    else {
        return;
    };
    if ua_major != brand_major {
        out.push(
            Finding::new(
                "os.ua_brand_version_mismatch",
                Severity::Fatal,
                "Chrome major version in User-Agent disagrees with navigator.userAgentData.brands",
            )
            .observed(format!("UA Chrome/{ua_major}, brand version {brand_major}"))
            .expected("matching Chrome major versions across UA and Client Hints")
            .remedy("keep User-Agent and userAgentMetadata brand versions synchronized"),
        );
    }
}

/// Checks that `navigator.userAgentData.platform` (Client Hints) agrees with the user agent.
///
/// Fingerprinting sites such as AmIUnique cross-check `Sec-CH-UA-Platform` and
/// `navigator.userAgentData.platform` against `navigator.userAgent`. An override that changes
/// the user agent string without providing matching client hints causes an immediate mismatch.
fn client_hints_platform(s: &Snapshot, out: &mut Vec<Finding>) {
    if let Some(ua) = s.user_agent.as_deref() {
        if ua_os_token(ua) == Some("ios")
            && (s.ua_platform.is_some() || s.ua_brands.is_some() || s.ua_mobile.is_some())
        {
            out.push(
                Finding::new(
                    "os.ios_client_hints_leak",
                    Severity::Fatal,
                    "navigator.userAgentData is exposed under an iOS User-Agent (WebKit never exposes UA-CH)",
                )
                .observed(format!(
                    "ua_platform={:?}, ua_mobile={:?}",
                    s.ua_platform, s.ua_mobile
                ))
                .expected("navigator.userAgentData undefined on iOS")
                .remedy("omit userAgentMetadata and remove Navigator.prototype.userAgentData on iOS blueprints"),
            );
            return;
        }
    }
    let (Some(ua_plat), Some(ua)) = (&s.ua_platform, &s.user_agent) else {
        return;
    };
    let hint_says = os_token(ua_plat);
    let ua_says = ua_os_token(ua);
    let (Some(h), Some(u)) = (hint_says, ua_says) else {
        return;
    };

    if h != u {
        out.push(
            Finding::new(
                "os.client_hints_ua_mismatch",
                Severity::Fatal,
                "navigator.userAgentData.platform and the user agent name different operating systems",
            )
            .observed(format!("client hints say {h}, user agent says {u}"))
            .expected("the same operating system in both")
            .remedy(
                "overriding the user agent without overriding client hints (userAgentMetadata) leaves them disagreeing",
            ),
        );
    }
}

/// The notification-permission pair is a classic headless tell, and it is a
/// *consistency* check: a real browser reports the same answer through two
/// unrelated APIs.
fn permissions(s: &Snapshot, out: &mut Vec<Finding>) {
    let (Some(perm), Some(query)) = (&s.notification_permission, &s.permissions_notifications)
    else {
        return;
    };
    if perm == "default" && query == "denied" {
        out.push(
            Finding::new(
                "os.permission_inconsistency",
                Severity::Warning,
                "Notification.permission and permissions.query disagree",
            )
            .observed(format!(
                "Notification.permission={perm}, permissions.query={query}"
            ))
            .expected("both to report the same state")
            .remedy(
                "these are answered by different code paths; headless Chrome has \
                 historically got them out of step",
            ),
        );
    }
}

/// Values that are absent, zero, or absurd. Each is a small signal, and together
/// they add up.
fn sane_numbers(s: &Snapshot, out: &mut Vec<Finding>) {
    if s.hardware_concurrency == Some(0) {
        out.push(
            Finding::new(
                "os.hardware_concurrency_zero",
                Severity::Warning,
                "navigator.hardwareConcurrency is 0",
            )
            .observed("0")
            .expected("a positive core count"),
        );
    }
    if let Some(cores) = s.hardware_concurrency {
        if cores > 128 {
            out.push(
                Finding::new(
                    "os.hardware_concurrency_absurd",
                    Severity::Info,
                    "navigator.hardwareConcurrency is implausibly high",
                )
                .observed(cores.to_string())
                .expected("at most a few dozen"),
            );
        }
    }
    if let Some(mem) = s.device_memory {
        if mem <= 0.0 {
            out.push(
                Finding::new(
                    "os.device_memory",
                    Severity::Warning,
                    "navigator.deviceMemory is not positive",
                )
                .observed(mem.to_string())
                .expected("a value like 8"),
            );
        }
    }
    if let (Some(ua), Some(0)) = (&s.user_agent, s.max_touch_points) {
        if matches!(ua_os_token(ua), Some("android" | "ios")) {
            out.push(
                Finding::new(
                    "os.touch_points_mismatch",
                    Severity::Warning,
                    "navigator.maxTouchPoints is 0 while the user agent claims a mobile device",
                )
                .observed("0 touch points")
                .expected("at least 5 touch points for a mobile device")
                .remedy("enable touch emulation for mobile User-Agent profiles"),
            );
        }
    }
}

fn screen(s: &Snapshot, out: &mut Vec<Finding>) {
    let (Some(w), Some(h)) = (s.screen_width, s.screen_height) else {
        out.push(
            Finding::new(
                "os.no_screen",
                Severity::Warning,
                "no screen dimensions were readable",
            )
            .expected("a non-zero screen size")
            .remedy("headless Chrome commonly reports 0x0 when no window is mapped"),
        );
        return;
    };
    if w == 0 || h == 0 {
        out.push(
            Finding::new(
                "os.zero_screen",
                Severity::Warning,
                "the reported screen size is zero in at least one dimension",
            )
            .observed(format!("{w}x{h}"))
            .expected("a non-zero screen size")
            .remedy("a zero screen usually means no window has been mapped yet"),
        );
    }
    if let Some(aw) = s.screen_avail_width {
        if let Some(w) = s.screen_width {
            if aw > w {
                out.push(
                    Finding::new(
                        "os.avail_wider_than_screen",
                        Severity::Info,
                        "screen.availWidth exceeds screen.width",
                    )
                    .observed(format!("availWidth={aw} > width={w}"))
                    .expected("availWidth no larger than width"),
                );
            }
        }
    }
}

fn languages(s: &Snapshot, out: &mut Vec<Finding>) {
    match &s.languages {
        None => out.push(
            Finding::new(
                "os.no_languages",
                Severity::Warning,
                "navigator.languages is undefined",
            )
            .expected("a non-empty list beginning with the UI language"),
        ),
        Some(v) if v.is_empty() => out.push(
            Finding::new(
                "os.empty_languages",
                Severity::Warning,
                "navigator.languages is empty",
            )
            .observed("[]")
            .expected("at least one language tag"),
        ),
        Some(v) => {
            if let (Some(primary_nav), Some(intl_loc)) = (v.first(), s.intl_locale.as_deref()) {
                let nav_base = primary_nav
                    .split(['-', '_'])
                    .next()
                    .unwrap_or_default()
                    .trim();
                let intl_base = intl_loc.split(['-', '_']).next().unwrap_or_default().trim();
                if !nav_base.is_empty()
                    && !intl_base.is_empty()
                    && !nav_base.eq_ignore_ascii_case(intl_base)
                {
                    out.push(
                        Finding::new(
                            "locale.intl_navigator_mismatch",
                            Severity::Warning,
                            "Intl.DateTimeFormat().resolvedOptions().locale disagrees with navigator.languages",
                        )
                        .observed(format!("Intl locale={intl_loc}, navigator.languages[0]={primary_nav}"))
                        .expected("matching primary BCP-47 language subtags across Intl and navigator.languages")
                        .remedy("apply Emulation.setLocaleOverride alongside Accept-Language / navigator.languages"),
                    );
                }
            }
        }
    }
}

fn app_version(s: &Snapshot, out: &mut Vec<Finding>) {
    let (Some(av), Some(ua)) = (&s.app_version, &s.user_agent) else {
        return;
    };
    // `appVersion` is specified as the user agent with the leading "Mozilla/"
    // stripped, so the only correct comparison is against that reconstruction.
    // A substring test the other way round fires on a perfectly honest browser,
    // because every real appVersion is by definition absent from nothing and
    // contained in the user agent.
    let Some(reconstructed) = ua.strip_prefix("Mozilla/") else {
        // A user agent with no Mozilla/ prefix is itself the anomaly; reporting
        // the mismatch says the same thing with a clearer observation.
        out.push(
            Finding::new(
                "os.app_version_mismatch",
                Severity::Warning,
                "the user agent has no leading Mozilla/ for appVersion to be derived from",
            )
            .observed(ua.clone())
            .expected("a user agent beginning Mozilla/")
            .remedy("appVersion is defined as the user agent minus its leading Mozilla/"),
        );
        return;
    };
    if av != reconstructed {
        out.push(
            Finding::new(
                "os.app_version_mismatch",
                Severity::Warning,
                "navigator.appVersion is not the user agent minus its leading Mozilla/",
            )
            .observed(av.clone())
            .expected(reconstructed.to_string())
            .remedy("a mismatched pair is a sign one was overridden and the other was not"),
        );
    }
}

fn tostring_tamper(s: &Snapshot, out: &mut Vec<Finding>) {
    if !s.function_tostring_symbols.is_empty() || s.iframe_tostring_leak {
        let obs = if !s.function_tostring_symbols.is_empty() {
            format!("symbols={}", s.function_tostring_symbols.join(", "))
        } else {
            "cross-realm iframe Function.prototype.toString leaked non-native wrapper source".into()
        };
        out.push(
            Finding::new(
                "automation.tostring_tamper",
                Severity::Fatal,
                "Function.prototype.toString exposes tamper symbols or fails cross-realm native checks",
            )
            .observed(obs)
            .expected("zero own symbols and [native code] across same-origin iframes")
            .remedy(
                "avoid attaching symbols to Function.prototype.toString and rely on native C++ CDP overrides or cross-realm-safe wrappers",
            ),
        );
    }
}

fn kernel_lag(s: &Snapshot, expect: &Expectation, out: &mut Vec<Finding>) {
    let (Some(actual_major), Some(ua)) = (expect.engine_major, s.user_agent.as_deref()) else {
        return;
    };
    let Some(claimed_major) = parse_ua_chrome_major(ua) else {
        return;
    };
    let delta = claimed_major.abs_diff(actual_major);
    if delta > 8 {
        out.push(
            Finding::new(
                "browser.kernel_lag",
                Severity::Fatal,
                "claimed Chrome version in User-Agent diverges by >8 milestones from the actual engine binary",
            )
            .observed(format!("UA claims Chrome/{claimed_major}, binary is Chrome/{actual_major}"))
            .expected(format!("Chrome/{actual_major} (±4 milestones)"))
            .remedy("align User-Agent version with the installed engine binary or update the vendored engine"),
        );
    } else if delta > 4 {
        out.push(
            Finding::new(
                "browser.kernel_lag",
                Severity::Warning,
                "claimed Chrome version in User-Agent drifts >4 milestones from the installed engine binary",
            )
            .observed(format!("UA claims Chrome/{claimed_major}, binary is Chrome/{actual_major}"))
            .expected(format!("Chrome/{actual_major} (±4 milestones)"))
            .remedy("run Coherence Autofix to pin the User-Agent to the installed engine version"),
        );
    }
}

fn google_chrome_brand(s: &Snapshot, out: &mut Vec<Finding>) {
    let (Some(brands), Some(ua)) = (&s.ua_brands, s.user_agent.as_deref()) else {
        return;
    };
    if !ua.contains("Chrome/") || ua.contains("Edg/") {
        return;
    }
    let has_chrome_brand = brands
        .iter()
        .any(|b| b.eq_ignore_ascii_case("Google Chrome"));
    if !has_chrome_brand && !brands.is_empty() {
        out.push(
            Finding::new(
                "browser.missing_google_chrome_brand",
                Severity::Warning,
                "navigator.userAgentData.brands omits 'Google Chrome' (characteristic of unpatched Chrome for Testing)",
            )
            .observed(brands.join(", "))
            .expected("brands list including 'Google Chrome' and 'Chromium'")
            .remedy("apply matching userAgentMetadata Client Hints for consumer Google Chrome"),
        );
    }
}

fn font_os_coherence(s: &Snapshot, out: &mut Vec<Finding>) {
    let (Some(fonts), Some(ua)) = (&s.detected_os_fonts, s.user_agent.as_deref()) else {
        return;
    };
    let Some(claimed_os) = ua_os_token(ua) else {
        return;
    };
    let has = |needle: &str| fonts.iter().any(|f| f.eq_ignore_ascii_case(needle));
    let mac_leak = has("Lucida Grande");
    let win_leak = has("Segoe UI") || has("Calibri");
    let linux_leak = has("DejaVu Sans") || has("Ubuntu");

    let contradicted = match claimed_os {
        "windows" => mac_leak || linux_leak,
        "macos" | "ios" => win_leak || linux_leak,
        "linux" => mac_leak || win_leak,
        "android" => mac_leak || win_leak || linux_leak,
        _ => false,
    };
    if contradicted {
        out.push(
            Finding::new(
                "entropy.font_os_mismatch",
                Severity::Fatal,
                "detected system fonts contradict the operating system claimed by the User-Agent",
            )
            .observed(format!("claimed {claimed_os}, detected fonts: {}", fonts.join(", ")))
            .expected(format!("only stock {claimed_os} fonts"))
            .remedy("enable OS font normalization for all five target OS families (windows, macos, linux, android, ios)"),
        );
    }
}

fn webgpu_coherence(s: &Snapshot, out: &mut Vec<Finding>) {
    let Some(wgpu_vendor) = s.webgpu_vendor.as_deref().filter(|v| !v.is_empty()) else {
        return;
    };
    let wv = wgpu_vendor.to_ascii_lowercase();
    let wa = s
        .webgpu_architecture
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();

    if let Some(ua) = s.user_agent.as_deref() {
        if let Some(claimed_os) = ua_os_token(ua) {
            let looks_apple = wv.contains("apple") || wa.contains("metal");
            if matches!(claimed_os, "windows" | "linux" | "android") && looks_apple {
                out.push(
                    Finding::new(
                        "entropy.webgpu_leak",
                        Severity::Fatal,
                        "navigator.gpu WebGPU adapter exposes Apple/Metal hardware under a non-Apple OS",
                    )
                    .observed(format!("WebGPU vendor={wgpu_vendor}, architecture={wa}, UA OS={claimed_os}"))
                    .expected(format!("a WebGPU adapter vendor matching {claimed_os} and WebGL"))
                    .remedy("normalize GPUAdapterInfo to match the profile's WebGL vendor/renderer blueprint"),
                );
                return;
            }
        }
    }
    if let Some(gl_vendor) = s.webgl_vendor.as_deref() {
        let glv = gl_vendor.to_ascii_lowercase();
        let vendor_conflict = (glv.contains("nvidia") && !wv.contains("nvidia"))
            || (glv.contains("amd") && !wv.contains("amd"))
            || (glv.contains("intel") && wv.contains("apple"))
            || (glv.contains("apple") && !wv.contains("apple"));
        if vendor_conflict {
            out.push(
                Finding::new(
                    "entropy.webgpu_leak",
                    Severity::Fatal,
                    "navigator.gpu WebGPU vendor contradicts WebGL UNMASKED_VENDOR_WEBGL",
                )
                .observed(format!("WebGPU={wgpu_vendor}, WebGL={gl_vendor}"))
                .expected("matching GPU vendor across WebGL and WebGPU")
                .remedy("align WebGPU adapter info with the configured WebGL GPU blueprint"),
            );
        }
    }
}

fn webgl_param_plausibility(s: &Snapshot, out: &mut Vec<Finding>) {
    let (Some(max_tex), Some(renderer)) = (s.webgl_max_texture_size, s.webgl_renderer.as_deref())
    else {
        return;
    };
    let rl = renderer.to_ascii_lowercase();
    let claims_modern_desktop_gpu =
        rl.contains("rtx ") || rl.contains("apple m") || rl.contains("radeon rx");
    if claims_modern_desktop_gpu && max_tex < 8192 {
        out.push(
            Finding::new(
                "gpu.param_model_mismatch",
                Severity::Warning,
                "WebGL MAX_TEXTURE_SIZE is implausibly small for the claimed discrete/Apple Silicon GPU",
            )
            .observed(format!("MAX_TEXTURE_SIZE={max_tex} on {renderer}"))
            .expected("at least 16384 (or >= 8192) on modern desktop hardware")
            .remedy("ensure WebGL parameter limits match the claimed GPU model"),
        );
    }
}

fn connection_coherence(s: &Snapshot, out: &mut Vec<Finding>) {
    if let Some(rtt) = s.connection_rtt {
        if rtt > 3000 {
            out.push(
                Finding::new(
                    "entropy.connection_contradiction",
                    Severity::Warning,
                    "navigator.connection.rtt is implausibly high (>3000 ms)",
                )
                .observed(format!("{rtt} ms"))
                .expected("realistic network RTT (20..=600 ms)"),
            );
        }
    }
}

fn dpr_and_media_coherence(s: &Snapshot, out: &mut Vec<Finding>) {
    if let Some(dpr) = s.device_pixel_ratio {
        if dpr <= 0.0 || dpr > 8.0 {
            out.push(
                Finding::new(
                    "os.dpr_mismatch",
                    Severity::Warning,
                    "window.devicePixelRatio is outside realistic display bounds",
                )
                .observed(format!("{dpr}"))
                .expected("a positive scale factor such as 1, 1.25, 1.5, 2, or 3"),
            );
            return;
        }
    }
    if let (Some(vw), Some(sw)) = (s.visual_viewport_width, s.screen_width) {
        if sw > 0 && vw > sw {
            out.push(
                Finding::new(
                    "os.viewport_exceeds_screen",
                    Severity::Fatal,
                    "visualViewport.width exceeds screen.width (impossible on un-zoomed hardware)",
                )
                .observed(format!("visualViewport.width={vw} > screen.width={sw}"))
                .expected(format!("visualViewport.width <= {sw}"))
                .remedy("apply Emulation.setDeviceMetricsOverride or resize the browser window inside screen.width"),
            );
        }
    }
    if is_mobile_snapshot(s) && (s.pointer_coarse == Some(false) || s.hover_none == Some(false)) {
        out.push(
            Finding::new(
                "os.mobile_pointer_mismatch",
                Severity::Warning,
                "CSS pointer/hover media queries report a fine desktop mouse under a mobile User-Agent",
            )
            .observed(format!(
                "pointer_coarse={:?}, hover_none={:?}",
                s.pointer_coarse, s.hover_none
            ))
            .expected("(pointer: coarse)=true and (hover: none)=true on mobile devices")
            .remedy("enable Emulation.setTouchEmulationEnabled and mobile Emulation.setDeviceMetricsOverride"),
        );
    }
    if s.css_device_width_matches_screen == Some(false) {
        out.push(
            Finding::new(
                "os.dpr_mismatch",
                Severity::Warning,
                "CSS matchMedia('(device-width)') disagrees with JS screen.width",
            )
            .observed(format!("screen.width={:?}, matchMedia=false", s.screen_width))
            .expected("CSS device-width media query matching screen.width")
            .remedy("use host-native screen dimensions or synchronize CSS media queries / Emulation device metrics"),
        );
    }
}

fn media_and_pdf_surface(s: &Snapshot, out: &mut Vec<Finding>) {
    if is_mobile_snapshot(s) {
        if s.pdf_viewer_enabled == Some(true) {
            out.push(
                Finding::new(
                    "os.mobile_pdf_viewer_enabled",
                    Severity::Warning,
                    "navigator.pdfViewerEnabled is true under a mobile User-Agent",
                )
                .observed("pdfViewerEnabled=true")
                .expected("pdfViewerEnabled=false on Android and iOS browsers")
                .remedy("set plugins.always_open_pdf_externally=true on mobile blueprints"),
            );
        }
    } else if s.pdf_viewer_enabled == Some(false)
        && s.plugins.as_ref().is_some_and(|p| !p.is_empty())
    {
        out.push(
            Finding::new(
                "os.pdf_viewer_disabled",
                Severity::Warning,
                "navigator.pdfViewerEnabled is false despite non-empty desktop PDF plugins",
            )
            .observed("pdfViewerEnabled=false")
            .expected("pdfViewerEnabled=true on desktop Chrome"),
        );
    }
    if s.h264_supported == Some(false) {
        out.push(
            Finding::new(
                "media.h264_missing",
                Severity::Warning,
                "proprietary H.264 video codec is unsupported (characteristic of unbranded Chromium)",
            )
            .observed("canPlayType(avc1.42E01E) == ''")
            .expected("H.264 playback supported"),
        );
    }
    if let Some(langs) = &s.languages {
        if langs.iter().any(|l| l.contains(";q=")) {
            out.push(
                Finding::new(
                    "locale.quality_weight_leak",
                    Severity::Fatal,
                    "navigator.languages exposes raw HTTP ';q=' quality weights",
                )
                .observed(langs.join(", "))
                .expected("clean BCP-47 tags such as ['en-US', 'en']")
                .remedy("strip ';q=' weights before passing acceptLanguage to CDP"),
            );
        }
    }
    if s.tz_offset_matches_intl == Some(false) {
        out.push(
            Finding::new(
                "tz.offset_intl_mismatch",
                Severity::Fatal,
                "Date.prototype.getTimezoneOffset() contradicts Intl.DateTimeFormat().resolvedOptions().timeZone",
            )
            .observed(format!("timezone={:?}, getTimezoneOffset mismatch", s.timezone))
            .expected("matching UTC offset between Date and Intl.DateTimeFormat")
            .remedy("synchronize Date.prototype and Intl.DateTimeFormat or apply Emulation.setTimezoneOverride"),
        );
    }
}

fn webrtc_leak(s: &Snapshot, expect: &Expectation, out: &mut Vec<Finding>) {
    if expect.proxied && s.webrtc_host_ip_leak {
        out.push(
            Finding::new(
                "network.webrtc_host_leak",
                Severity::Fatal,
                "WebRTC ICE candidate gathering exposed a raw non-mDNS host IP on a proxied profile",
            )
            .observed("raw host IP candidate present")
            .expected("no unproxied host UDP candidates (disable_non_proxied_udp)")
            .remedy("launch with --force-webrtc-ip-handling-policy=disable_non_proxied_udp"),
        );
    }
}

fn parse_ua_chrome_major(ua: &str) -> Option<u32> {
    let pos = ua.find("Chrome/")?;
    let rest = &ua[pos + 7..];
    rest.split(['.', ' ', ';', ')']).next()?.parse::<u32>().ok()
}

/// Maps `navigator.platform` to a comparable OS token.
fn os_token(platform: &str) -> Option<&'static str> {
    let p = platform.to_ascii_lowercase();
    // Android first: Chrome reports its platform as "Linux armv8l" or
    // "Linux aarch64", so a generic Linux test placed above this one would
    // swallow every Android device and silently classify it as desktop Linux.
    if p.contains("android") || p.contains("armv8l") || p.contains("aarch64") {
        Some("android")
    } else if p.contains("iphone") || p.contains("ipad") || p.contains("ipod") {
        Some("ios")
    } else if p.contains("mac") {
        Some("macos")
    } else if p.contains("win") {
        Some("windows")
    } else if p.contains("linux") || p.contains("x11") {
        Some("linux")
    } else {
        None
    }
}

/// Maps a user agent to the same tokens, so the two can be compared.
fn ua_os_token(ua: &str) -> Option<&'static str> {
    let u = ua.to_ascii_lowercase();
    if u.contains("android") {
        Some("android")
    } else if u.contains("iphone") || u.contains("ipad") || u.contains("ipod") {
        Some("ios")
    } else if u.contains("cros") {
        Some("linux")
    } else if u.contains("mac os x") || u.contains("macintosh") {
        Some("macos")
    } else if u.contains("windows") {
        Some("windows")
    } else if u.contains("linux") || u.contains("x11") {
        Some("linux")
    } else {
        None
    }
}

/// The OS this host should be presenting, when it is knowable.
fn expected_os_token(expect: &Expectation) -> Option<&'static str> {
    match expect.host_os.as_str() {
        "macos" => Some("macos"),
        "linux" => Some("linux"),
        "windows" => Some("windows"),
        "android" => Some("android"),
        "ios" => Some("ios"),
        _ => None,
    }
}

/// True when `name` looks like an automation-injected global.
///
/// Exposed for the probe's benefit and for tests; the check itself uses the
/// snapshot's pre-filtered list so the matching rules live in one place.
pub fn is_automation_global(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    AUTOMATION_GLOBALS
        .iter()
        .any(|needle| lower.starts_with(needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A snapshot with nothing wrong, for tests to break one field at a time.
    fn clean() -> Snapshot {
        Snapshot {
            user_agent: Some(
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
                 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36"
                    .into(),
            ),
            app_version: Some(
                "5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
                 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36"
                    .into(),
            ),
            platform: Some("MacIntel".into()),
            vendor: Some("Google Inc.".into()),
            webdriver: Some(false),
            languages: Some(vec!["en-GB".into(), "en".into()]),
            hardware_concurrency: Some(10),
            device_memory: Some(8.0),
            max_touch_points: Some(0),
            plugins: Some(vec!["PDF Viewer".into(), "Chrome PDF Viewer".into()]),
            notification_permission: Some("default".into()),
            permissions_notifications: Some("prompt".into()),
            webgl_vendor: Some("Google Inc. (Apple)".into()),
            webgl_renderer: Some("ANGLE (Apple, Apple M2 Pro, OpenGL 4.1)".into()),
            webgl_debug_renderer_info: Some(true),
            screen_width: Some(1512),
            screen_height: Some(982),
            screen_avail_width: Some(1512),
            screen_color_depth: Some(30),
            timezone: Some("Europe/Lisbon".into()),
            automation_globals: vec![],
            webdriver_attribute: false,
            chrome_object: true,
            ua_brands: Some(vec![
                "Google Chrome".into(),
                "Chromium".into(),
                "Not_A Brand".into(),
            ]),
            ua_platform: Some("macOS".into()),
            ua_mobile: Some(false),
            iframe_cdc_properties: vec![],
            iframe_platform: Some("MacIntel".into()),
            iframe_hardware_concurrency: Some(10),
            css_device_width_matches: Some(true),
            canvas_solid_invariant: Some(true),
            ua_brand_chrome_major: Some(120),
            ..Default::default()
        }
    }

    fn report(s: &Snapshot) -> Report {
        check(s, &Expectation::default())
    }

    fn has(r: &Report, check: &str) -> bool {
        r.findings.iter().any(|f| f.check == check)
    }

    fn severity_of(r: &Report, check: &str) -> Option<Severity> {
        r.findings
            .iter()
            .find(|f| f.check == check)
            .map(|f| f.severity)
    }

    #[test]
    fn client_hints_and_user_agent_must_agree() {
        let mut s = clean();
        s.ua_platform = Some("Windows".into());
        let r = report(&s);
        assert!(
            has(&r, "os.client_hints_ua_mismatch"),
            "a Windows client hint under a macOS user agent was not caught"
        );
    }

    #[test]
    fn a_consistent_browser_reports_nothing() {
        let r = report(&clean());
        assert!(
            r.is_clean(),
            "unexpected findings: {:#?}",
            r.findings.iter().map(|f| &f.summary).collect::<Vec<_>>()
        );
        assert_eq!(r.worst(), None);
    }

    /// The flagship check: the one flag that states it outright.
    #[test]
    fn webdriver_true_is_fatal() {
        let mut s = clean();
        s.webdriver = Some(true);
        let r = report(&s);
        assert_eq!(r.worst(), Some(Severity::Fatal));
        assert!(has(&r, "automation.webdriver"));
        let f = r
            .findings
            .iter()
            .find(|f| f.check == "automation.webdriver")
            .unwrap();
        assert_eq!(f.observed.as_deref(), Some("true"));
        assert!(
            f.remedy
                .as_deref()
                .unwrap()
                .contains("AutomationControlled"),
            "the remedy should name the flag that fixes it: {:?}",
            f.remedy
        );
    }

    /// Absent is worse than absent-looking: a deleted property is more suspicious
    /// than an honest false, because real Chrome always defines it.
    #[test]
    fn an_undefined_webdriver_is_still_reported() {
        let mut s = clean();
        s.webdriver = None;
        assert!(has(&report(&s), "automation.webdriver"));
    }

    #[test]
    fn a_headless_user_agent_is_fatal_unless_headless_is_expected() {
        let mut s = clean();
        // Both halves have to move together: appVersion is checked against the
        // user agent, so changing one alone would trip a different finding and
        // the assertion would be measuring the wrong thing.
        s.user_agent =
            Some("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) HeadlessChrome/120.0.0.0".into());
        s.app_version =
            Some("5.0 (Macintosh; Intel Mac OS X 10_15_7) HeadlessChrome/120.0.0.0".into());
        let strict = report(&s);
        assert_eq!(strict.worst(), Some(Severity::Fatal));
        assert!(has(&strict, "os.headless_user_agent"));

        // If the profile is *supposed* to be headless, the same value is fine.
        // A check that cannot be told the configuration is a check that produces
        // false alarms.
        // Still reported, but as information rather than as a defect. A check
        // that went silent on a configured value would leave an operator unable
        // to confirm the configuration took effect; the severity carries the
        // difference instead.
        let relaxed = check(
            &s,
            &Expectation {
                headless_expected: true,
                ..Default::default()
            },
        );
        assert_eq!(
            severity_of(&relaxed, "os.headless_user_agent"),
            Some(Severity::Info)
        );
        assert_eq!(relaxed.worst(), Some(Severity::Info));
    }

    #[test]
    fn platform_and_user_agent_must_agree() {
        let mut s = clean();
        s.platform = Some("Win32".into());
        let r = report(&s);
        assert!(
            has(&r, "os.platform_ua_mismatch"),
            "a Windows platform under a macOS user agent was not caught"
        );
    }

    /// The OS token mapping is the part most likely to be subtly wrong, so it
    /// gets its own table rather than being trusted through a single case.
    #[test]
    fn os_tokens_are_mapped_consistently() {
        for (platform, ua, want) in [
            ("MacIntel", "Macintosh; Intel Mac OS X 10_15_7", "macos"),
            ("Win32", "Windows NT 10.0; Win64; x64", "windows"),
            ("Linux x86_64", "X11; Linux x86_64", "linux"),
            ("Linux armv8l", "Linux; Android 14", "android"),
        ] {
            assert_eq!(os_token(platform), Some(want), "platform {platform}");
            assert_eq!(ua_os_token(ua), Some(want), "ua {ua}");
        }
    }

    /// An unrecognised OS must not produce a finding. Inventing a mismatch for a
    /// platform this code has never heard of would be a false positive on every
    /// future operating system.
    #[test]
    fn an_unknown_os_is_not_a_mismatch() {
        let mut s = clean();
        s.platform = Some("Haiku".into());
        s.user_agent = Some("Mozilla/5.0 (Haiku) Chrome/120".into());
        let r = report(&s);
        assert!(
            !has(&r, "os.platform_ua_mismatch"),
            "invented a mismatch for an unknown OS: {:#?}",
            r.findings
        );
    }

    /// The host is not necessarily macOS, so the expectation has to be able to
    /// say so.
    #[test]
    fn a_profile_from_another_host_is_flagged() {
        let mut s = clean();
        s.platform = Some("Win32".into());
        s.user_agent = Some("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/120.0.0.0".into());
        let r = check(
            &s,
            &Expectation {
                host_os: "macos".into(),
                ..Default::default()
            },
        );
        assert!(has(&r, "os.unexpected_platform"));
    }

    #[test]
    fn a_software_renderer_is_fatal() {
        for renderer in [
            "ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero)))",
            "llvmpipe (LLVM 15.0.7, 256 bits)",
            "Mesa Offscreen",
        ] {
            let mut s = clean();
            s.webgl_renderer = Some(renderer.into());
            let r = report(&s);
            assert!(
                has(&r, "gpu.software_renderer"),
                "missed software renderer {renderer}"
            );
            assert_eq!(r.worst(), Some(Severity::Fatal));
        }
    }

    /// A software renderer on a host configured for one is expected, and must
    /// not be reported as a fatal.
    #[test]
    fn a_software_renderer_can_be_expected() {
        let mut s = clean();
        s.webgl_renderer = Some("llvmpipe".into());
        let r = check(
            &s,
            &Expectation {
                software_gpu_expected: true,
                ..Default::default()
            },
        );
        assert_eq!(
            severity_of(&r, "gpu.software_renderer"),
            Some(Severity::Info)
        );
        assert_ne!(r.worst(), Some(Severity::Fatal));
    }

    /// A hardware renderer must not trip the substring search. This is the
    /// false-positive risk in a keyword list.
    #[test]
    fn a_hardware_renderer_is_not_mistaken_for_software() {
        let mut s = clean();
        s.webgl_renderer = Some("ANGLE (Apple, Apple M2 Pro, OpenGL 4.1)".into());
        assert!(!has(&report(&s), "gpu.software_renderer"));
    }

    #[test]
    fn webgl_renderer_contradicting_user_agent_os_is_fatal() {
        let mut s = clean();
        s.user_agent = Some(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36"
                .into(),
        );
        s.app_version = Some(
            "5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36"
                .into(),
        );
        s.platform = Some("Win32".into());
        s.ua_platform = Some("Windows".into());
        // Leave webgl_renderer as Apple M2 Pro -> contradicts Windows UA!
        let r = report(&s);
        assert!(has(&r, "gpu.os_renderer_mismatch"));
        assert_eq!(
            severity_of(&r, "gpu.os_renderer_mismatch"),
            Some(Severity::Fatal)
        );

        let mut linux_d3d = clean();
        linux_d3d.user_agent = Some(
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36"
                .into(),
        );
        linux_d3d.platform = Some("Linux x86_64".into());
        linux_d3d.ua_platform = Some("Linux".into());
        linux_d3d.webgl_renderer =
            Some("ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)".into());
        let r2 = check(
            &linux_d3d,
            &Expectation {
                host_os: "linux".into(),
                ..Default::default()
            },
        );
        assert_eq!(
            severity_of(&r2, "gpu.os_renderer_mismatch"),
            Some(Severity::Fatal)
        );
    }

    #[test]
    fn iframe_instrumentation_is_caught() {
        let mut s = clean();
        s.iframe_cdc_properties = vec![
            "$cdc_asdjflasutopfhvcuzmcj_".into(),
            "$cdc_adoQpoasnfa76pfcZLmcfl_".into(),
        ];
        let r = report(&s);
        assert!(has(&r, "automation.iframe_cdc"));
        assert_eq!(r.worst(), Some(Severity::Fatal));
    }

    #[test]
    fn automation_globals_are_recognised_case_insensitively() {
        for name in [
            "cdc_adoQpoasnfa76pfcZLmcfl_Array",
            "domAutomation",
            "domAutomationController",
            "__playwright",
            "__playwright__binding",
            "callPhantom",
            "_phantom",
            "$chrome_asyncScriptInfo",
        ] {
            assert!(is_automation_global(name), "missed {name}");
        }
        for name in ["chrome", "performance", "caches", "indexedDB", "webdriverX"] {
            assert!(!is_automation_global(name), "false positive on {name}");
        }
    }

    #[test]
    fn the_permissions_inconsistency_is_caught() {
        let mut s = clean();
        s.permissions_notifications = Some("denied".into());
        assert!(has(&report(&s), "os.permission_inconsistency"));
    }

    #[test]
    fn a_zero_screen_is_reported() {
        let mut s = clean();
        s.screen_width = Some(0);
        s.screen_height = Some(0);
        assert!(has(&report(&s), "os.zero_screen"));
    }

    #[test]
    fn an_empty_plugin_list_is_reported() {
        let mut s = clean();
        s.plugins = Some(vec![]);
        assert!(has(&report(&s), "os.empty_plugins"));
    }

    #[test]
    fn a_missing_chrome_object_is_reported() {
        let mut s = clean();
        s.chrome_object = false;
        assert!(has(&report(&s), "os.no_chrome_object"));
    }

    #[test]
    fn an_app_version_that_disagrees_with_the_ua_is_reported() {
        let mut s = clean();
        s.app_version = Some("5.0 (Windows NT 10.0)".into());
        assert!(has(&report(&s), "os.app_version_mismatch"));
    }

    /// A missing property is a different problem from an empty one, and both
    /// have to be reported - by different checks, since the fixes differ.
    #[test]
    fn absent_and_empty_are_distinguished() {
        let mut s = clean();
        s.plugins = None;
        s.languages = Some(vec![]);
        let r = report(&s);
        assert!(has(&r, "os.no_plugins"), "absent plugins not reported");
        assert!(
            !has(&r, "os.empty_plugins"),
            "reported an absent plugin list as empty"
        );
        assert!(has(&r, "os.empty_languages"));
    }

    /// The whole point of the type: a snapshot with no data must produce a
    /// report, not a panic, and must say something useful.
    #[test]
    fn an_empty_snapshot_reports_rather_than_panicking() {
        let r = report(&Snapshot::default());
        assert!(!r.is_clean());
        assert!(has(&r, "os.no_screen"));
        assert!(has(&r, "gpu.no_renderer"));
        assert!(has(&r, "os.no_chrome_object"));
        assert!(has(&r, "os.no_languages"));
    }

    /// Findings are ordered worst-first, and the order is stable, so a caller
    /// can diff two reports and see only what changed.
    #[test]
    fn findings_are_ordered_worst_first_and_stably() {
        let mut s = clean();
        s.webdriver = Some(true);
        s.chrome_object = false;
        s.screen_width = Some(0);
        s.screen_height = Some(0);
        s.plugins = Some(vec![]);

        let first = report(&s);
        let second = report(&s);
        assert_eq!(first.findings, second.findings, "report is not stable");

        let severities: Vec<_> = first.findings.iter().map(|f| f.severity).collect();
        let mut sorted = severities.clone();
        sorted.sort_by(|a, b| b.cmp(a));
        assert_eq!(severities, sorted, "findings are not worst-first");
        assert_eq!(first.findings[0].severity, Severity::Fatal);
    }

    #[test]
    fn the_report_carries_its_own_evidence() {
        let mut s = clean();
        s.webdriver = Some(true);
        let r = report(&s);
        assert_eq!(r.snapshot.webdriver, Some(true));
    }

    #[test]
    fn counts_by_severity_add_up() {
        let mut s = clean();
        s.webdriver = Some(true);
        s.chrome_object = false;
        let r = report(&s);
        assert_eq!(
            r.count_at(Severity::Fatal)
                + r.count_at(Severity::Warning)
                + r.count_at(Severity::Info),
            r.findings.len()
        );
        assert!(!r.is_clean());
    }

    #[test]
    fn phase_a_extended_checks_detect_tostring_kernel_lag_fonts_webgpu_and_webrtc() {
        let mut s = clean();
        s.function_tostring_symbols = vec!["Symbol(v8::fp::state)".into()];
        s.detected_os_fonts = Some(vec!["Segoe UI".into()]);
        s.webgpu_vendor = Some("nvidia".into());
        s.webgl_max_texture_size = Some(4096);
        s.webgl_renderer = Some("ANGLE (Apple, Apple M3 Pro, OpenGL 4.1)".into());
        s.ua_brands = Some(vec!["Chromium".into(), "Not-A.Brand".into()]);
        s.languages = Some(vec!["en-US".into(), "en;q=0.9".into()]);
        s.webrtc_host_ip_leak = true;

        let r = check(
            &s,
            &Expectation {
                host_os: "macos".into(),
                headless_expected: false,
                software_gpu_expected: false,
                engine_major: Some(146),
                proxied: true,
            },
        );
        assert!(has(&r, "automation.tostring_tamper"));
        assert!(has(&r, "browser.kernel_lag"));
        assert!(has(&r, "browser.missing_google_chrome_brand"));
        assert!(has(&r, "entropy.font_os_mismatch"));
        assert!(has(&r, "entropy.webgpu_leak"));
        assert!(has(&r, "gpu.param_model_mismatch"));
        assert!(has(&r, "locale.quality_weight_leak"));
        assert!(has(&r, "network.webrtc_host_leak"));
    }

    #[test]
    fn cross_realm_iframe_css_canvas_and_ua_brand_version_checks_fire_accurately() {
        let mut s = clean();
        s.iframe_platform = Some("Win32".into()); // contradicts MacIntel top window
        s.iframe_hardware_concurrency = Some(16); // contradicts top window cores
        s.css_device_width_matches = Some(false);
        s.canvas_solid_invariant = Some(false);
        s.ua_brand_chrome_major = Some(133); // contradicts Chrome/120 in clean()
        let r = report(&s);
        assert_eq!(
            severity_of(&r, "realm.iframe_platform_mismatch"),
            Some(Severity::Fatal)
        );
        assert_eq!(
            severity_of(&r, "realm.iframe_hardware_mismatch"),
            Some(Severity::Warning)
        );
        assert_eq!(
            severity_of(&r, "realm.css_screen_mismatch"),
            Some(Severity::Warning)
        );
        assert_eq!(
            severity_of(&r, "entropy.canvas_solid_tamper"),
            Some(Severity::Fatal)
        );
        assert_eq!(
            severity_of(&r, "os.ua_brand_version_mismatch"),
            Some(Severity::Fatal)
        );

        // When all aligned, zero findings!
        let mut ok = clean();
        ok.iframe_platform = ok.platform.clone();
        ok.iframe_hardware_concurrency = ok.hardware_concurrency;
        ok.css_device_width_matches = Some(true);
        ok.canvas_solid_invariant = Some(true);
        ok.ua_brand_chrome_major = Some(120);
        assert!(report(&ok).is_clean(), "aligned snapshot must be clean");
    }

    #[test]
    fn mobile_viewport_pdf_pointer_intl_and_ios_uach_leaks_are_detected() {
        let mut android = clean();
        android.user_agent = Some(
            "Mozilla/5.0 (Linux; Android 15; Pixel 8 Pro) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36".into(),
        );
        android.app_version = Some(
            "5.0 (Linux; Android 15; Pixel 8 Pro) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Mobile Safari/537.36".into(),
        );
        android.platform = Some("Linux armv8l".into());
        android.iframe_platform = Some("Linux armv8l".into());
        android.ua_platform = Some("Android".into());
        android.ua_mobile = Some(true);
        android.ua_brand_chrome_major = Some(146);
        android.max_touch_points = Some(5);
        android.webgl_vendor = Some("Google Inc. (ARM)".into());
        android.webgl_renderer =
            Some("ANGLE (ARM, Mali-G715-Immortalis MC7, OpenGL ES 3.2)".into());
        android.screen_width = Some(412);
        android.screen_height = Some(915);
        android.screen_avail_width = Some(412);
        // Leaks: desktop viewport 1512 > 412, desktop PDF plugins, fine mouse pointer, en-GB Intl under de-DE nav!
        android.visual_viewport_width = Some(1512);
        android.pdf_viewer_enabled = Some(true);
        android.plugins = Some(vec!["PDF Viewer".into()]);
        android.pointer_coarse = Some(false);
        android.hover_none = Some(false);
        android.languages = Some(vec!["de-DE".into(), "de".into()]);
        android.intl_locale = Some("en-GB".into());

        let r = check(
            &android,
            &Expectation {
                host_os: "android".into(),
                ..Default::default()
            },
        );
        assert_eq!(
            severity_of(&r, "os.viewport_exceeds_screen"),
            Some(Severity::Fatal)
        );
        assert!(has(&r, "os.mobile_pdf_plugins_leak"));
        assert!(has(&r, "os.mobile_pdf_viewer_enabled"));
        assert!(has(&r, "os.mobile_pointer_mismatch"));
        assert!(has(&r, "locale.intl_navigator_mismatch"));

        // Fix all mobile leaks -> clean!
        android.visual_viewport_width = Some(412);
        android.pdf_viewer_enabled = Some(false);
        android.plugins = Some(vec![]);
        android.pointer_coarse = Some(true);
        android.hover_none = Some(true);
        android.intl_locale = Some("de-DE".into());
        let r_clean = check(
            &android,
            &Expectation {
                host_os: "android".into(),
                ..Default::default()
            },
        );
        assert!(
            r_clean.is_clean(),
            "coherent mobile snapshot must be clean: {:?}",
            r_clean.findings
        );

        // iOS WebKit UA-CH leak check
        let mut ios = android.clone();
        ios.user_agent = Some(
            "Mozilla/5.0 (iPhone; CPU iPhone OS 18_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Mobile/15E148 Safari/604.1".into(),
        );
        ios.app_version = Some(
            "5.0 (iPhone; CPU iPhone OS 18_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Mobile/15E148 Safari/604.1".into(),
        );
        ios.platform = Some("iPhone".into());
        ios.iframe_platform = Some("iPhone".into());
        ios.webgl_vendor = Some("Apple Inc.".into());
        ios.webgl_renderer = Some("Apple GPU".into());
        // Leave ua_platform = Some("Android") -> triggers ios_client_hints_leak!
        let r_ios_leak = check(
            &ios,
            &Expectation {
                host_os: "ios".into(),
                ..Default::default()
            },
        );
        assert_eq!(
            severity_of(&r_ios_leak, "os.ios_client_hints_leak"),
            Some(Severity::Fatal)
        );

        // Clean iOS Safari surface -> 0 findings!
        ios.ua_platform = None;
        ios.ua_brands = None;
        ios.ua_mobile = None;
        ios.ua_brand_chrome_major = None;
        ios.chrome_object = false;
        ios.vendor = Some("Apple Computer, Inc.".into());
        let r_ios_clean = check(
            &ios,
            &Expectation {
                host_os: "ios".into(),
                ..Default::default()
            },
        );
        assert!(
            r_ios_clean.is_clean(),
            "coherent iOS Safari snapshot must be clean: {:?}",
            r_ios_clean.findings
        );

        ios.tz_offset_matches_intl = Some(false);
        let r_tz = check(
            &ios,
            &Expectation {
                host_os: "ios".into(),
                ..Default::default()
            },
        );
        assert_eq!(
            severity_of(&r_tz, "tz.offset_intl_mismatch"),
            Some(Severity::Fatal)
        );
    }
}
