//! Applies the settings that cannot be expressed as a command-line flag.
//!
//! Everything here runs **after** the browser is attached, which is the only
//! point at which these take effect. See [`hollow_core::PostLaunchOverrides`]
//! for why they are not launch flags - in short, a user agent on the command
//! line is visible in the process table, and `--lang` was measured and does
//! nothing.
//!
//! # The ordering rule
//!
//! [`apply_overrides`] sends `Emulation.setLocaleOverride` before it sends
//! `Network.setUserAgentOverride`, and it does not stop if an earlier one fails
//! without saying which. These are independent settings, but a locale override
//! that silently did not apply would leave the browser reporting the host's
//! language while the profile claims another - the exact sort of disagreement
//! the validator exists to catch, introduced by our own setup code.
//!
//! # A CDP override is per-target
//!
//! The commands below apply to the target they were sent to and nothing else.
//! Sent once to the page that existed at launch - which is all
//! [`apply_overrides`] does - they leave every later tab reporting the host's
//! real user agent, platform, locale and timezone while the first page claims
//! the profile's. A browser that contradicts itself across tabs is exactly
//! what a fingerprinting page looks for, so [`supervise`] keeps a
//! browser-level watcher that applies the same set to each page and iframe as
//! it appears, and the [`OverrideWatch`] it returns is held by whatever owns
//! the browser, for exactly as long as the browser lives.
//!
//! New targets are attached with `waitForDebuggerOnStart`, so the overrides
//! land *before* the target's first navigation rather than racing it, and are
//! released (`Runtime.runIfWaitingForDebugger`) once they have.
//!
//! # The watcher carries the in-page bar too
//!
//! `waitForDebuggerOnStart` is the one moment a page is guaranteed to be
//! paused before its own scripts run, which is exactly when an injected
//! control has to be registered to be there for the first paint. So the same
//! attach that applies a profile's overrides also installs the agent bar
//! ([`super::overlay`]) and listens for the calls it makes. Two watchers on
//! one browser would be two auto-attach clients on the same targets, each
//! waiting for the other's release; this is one.

use hollow_cdp::{CdpClient, CdpEvent, EventHandler};
use hollow_core::PostLaunchOverrides;
use serde_json::json;

use crate::copilot::{self, CopilotTap};
use crate::overlay::{self, OverlayTap};

/// A CDP command failed while applying overrides.
#[derive(Debug, thiserror::Error)]
#[error("could not apply the `{field}` override: {reason}")]
pub struct OverrideError {
    pub field: &'static str,
    pub reason: String,
}

/// Whether the overrides describe any work at all.
///
/// The no-overrides case is common - it is every profile that never touched
/// the identity fields - and it should cost nothing: no attach, no watcher,
/// no round trips.
pub fn has_any(overrides: &PostLaunchOverrides) -> bool {
    overrides.user_agent.is_some()
        || overrides.accept_languages.is_some()
        || overrides.timezone.is_some()
        || overrides.geolocation.is_some()
        || has_hardware_footprint(overrides)
}

/// Whether any hardware or WebGL footprint override is configured.
pub fn has_hardware_footprint(overrides: &PostLaunchOverrides) -> bool {
    overrides.hardware_concurrency.is_some()
        || overrides.device_memory.is_some()
        || overrides.webgl_vendor.is_some()
        || overrides.webgl_renderer.is_some()
        || overrides.screen_width.is_some()
        || overrides.screen_height.is_some()
        || overrides.canvas_noise
        || overrides.audio_noise
        || overrides.client_rects_noise
        || overrides.media_devices_spoof
}

/// How fingerprint overrides are applied for a launched browser.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OverrideMode {
    /// Stock `System` / `Vendored` Chromium: apply identity overrides over CDP
    /// (`Emulation.*`, `Network.*`) and inject the cloaked document-start script.
    #[default]
    Injected,
    /// Hollow engine fork (`EngineKind::Hollow`): the engine reads
    /// `--hollow-fingerprint=<path>` natively at startup. Skip CDP identity
    /// overrides and document-start footprint injection entirely; verify via
    /// [`verify_native`] and keep overlay / Co-Pilot taps working unchanged.
    Native,
}

impl OverrideMode {
    /// Selects the override mode matching an engine's kind.
    pub fn from_engine_kind(kind: hollow_profile::EngineKind) -> Self {
        match kind {
            hollow_profile::EngineKind::Hollow => Self::Native,
            hollow_profile::EngineKind::System | hollow_profile::EngineKind::Vendored => {
                Self::Injected
            }
        }
    }

    /// Maps `(mode, overrides)` to the [`hollow_core::FingerprintAppliedBy`]
    /// status reported in `SessionStatus` and launch replies.
    pub fn applied_by(self, overrides: &PostLaunchOverrides) -> hollow_core::FingerprintAppliedBy {
        if !has_any(overrides) {
            hollow_core::FingerprintAppliedBy::None
        } else {
            match self {
                Self::Native => hollow_core::FingerprintAppliedBy::Engine,
                Self::Injected => hollow_core::FingerprintAppliedBy::Cdp,
            }
        }
    }
}

/// Whether the document-start JS footprint script should be injected.
///
/// Always `false` in [`OverrideMode::Native`]: the Hollow engine fork applies
/// hardware, WebGL, and seeded noise natively in C++ with no page-world script.
/// In [`OverrideMode::Injected`], injects whenever a custom User-Agent or any
/// hardware/WebGL/noise override is configured so keyboard layout, OS font
/// allowlists, and Navigator property version alignment stay coherent with the
/// profile's claimed OS and browser.
pub fn needs_footprint_script(overrides: &PostLaunchOverrides, mode: OverrideMode) -> bool {
    if mode == OverrideMode::Native {
        return false;
    }
    has_hardware_footprint(overrides) || overrides.user_agent.is_some()
}

/// Applies every override to the client's own target in [`OverrideMode::Injected`],
/// reporting the first that fails.
///
/// The `user_agent` override is sent with `acceptLanguage` when languages are
/// also configured, because CDP's `setUserAgentOverride` takes both and sending
/// one then the other would leave the first silently overwritten by the second.
///
/// This reaches **one target**: the one the client is attached to. Tabs opened
/// afterwards are covered by [`supervise_overrides`], which is the other half
/// of the contract.
pub async fn apply_overrides(
    client: &CdpClient,
    overrides: &PostLaunchOverrides,
) -> Result<(), OverrideError> {
    apply_overrides_with_mode(client, overrides, OverrideMode::Injected).await
}

/// Mode-aware counterpart to [`apply_overrides`].
///
/// In [`OverrideMode::Native`], skips all CDP identity overrides and footprint
/// scripts, returning `Ok(())` immediately (callers pair this with
/// [`verify_native`] on launch).
pub async fn apply_overrides_with_mode(
    client: &CdpClient,
    overrides: &PostLaunchOverrides,
    mode: OverrideMode,
) -> Result<(), OverrideError> {
    apply_via(client, None, overrides, false, TargetRole::Page, mode).await
}

/// Applies the profile's overrides on an auxiliary CDP connection (such as the
/// agent runner or fingerprint inspector attaching to an already-supervised tab),
/// tolerating renderer-singleton refusals (`"already in effect"`).
pub async fn apply_overrides_tolerant(
    client: &CdpClient,
    overrides: &PostLaunchOverrides,
) -> Result<(), OverrideError> {
    apply_overrides_tolerant_with_mode(client, overrides, OverrideMode::Injected).await
}

/// Mode-aware counterpart to [`apply_overrides_tolerant`].
pub async fn apply_overrides_tolerant_with_mode(
    client: &CdpClient,
    overrides: &PostLaunchOverrides,
    mode: OverrideMode,
) -> Result<(), OverrideError> {
    apply_via(client, None, overrides, true, TargetRole::Page, mode).await
}

fn default_secure_context() -> bool {
    true
}

/// Observed readback values probed from a live [`OverrideMode::Native`] engine
/// during [`verify_native`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct NativeReadback {
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub navigator_platform: Option<String>,
    #[serde(default = "default_secure_context")]
    pub is_secure_context: bool,
    #[serde(default)]
    pub ua_data_platform: Option<String>,
    #[serde(default)]
    pub ua_data_mobile: Option<bool>,
    #[serde(default)]
    pub ua_data_brands: Option<Vec<NativeUaBrand>>,
    #[serde(default)]
    pub webgl_renderer: Option<String>,
    #[serde(default)]
    pub canvas_sample_a: Option<String>,
    #[serde(default)]
    pub canvas_sample_b: Option<String>,
}

impl Default for NativeReadback {
    fn default() -> Self {
        Self {
            user_agent: None,
            navigator_platform: None,
            is_secure_context: true,
            ua_data_platform: None,
            ua_data_mobile: None,
            ua_data_brands: None,
            webgl_renderer: None,
            canvas_sample_a: None,
            canvas_sample_b: None,
        }
    }
}

/// One `{ brand, version }` entry from `navigator.userAgentData.brands`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct NativeUaBrand {
    pub brand: String,
    pub version: String,
}

/// Verifies that a [`OverrideMode::Native`] Hollow engine actually applied the
/// profile's `fingerprint.json` contract.
///
/// Reads back:
/// 1. `navigator.userAgent` and `navigator.userAgentData` (`platform`, `mobile`,
///    `brands`) when `overrides.user_agent` is configured.
/// 2. WebGL `UNMASKED_RENDERER_WEBGL` (`0x9246`) when `overrides.webgl_renderer`
///    is configured.
/// 3. Two identical Canvas 2D samples when `overrides.canvas_noise` is enabled,
///    confirming a valid deterministic readback.
///
/// Any mismatch returns `Err(OverrideError)` so the launch unwinds rather than
/// running half-masked.
pub async fn verify_native(
    client: &CdpClient,
    overrides: &PostLaunchOverrides,
) -> Result<(), OverrideError> {
    if !has_any(overrides) {
        return Ok(());
    }
    let check_webgl = overrides.webgl_renderer.is_some();
    let check_canvas = overrides.canvas_noise;
    let probe_js = format!(
        r#"(() => {{
  const out = {{
    user_agent: typeof navigator !== 'undefined' ? navigator.userAgent : null,
    navigator_platform: typeof navigator !== 'undefined' && typeof navigator.platform === 'string' ? navigator.platform : null,
    is_secure_context: typeof window !== 'undefined' ? Boolean(window.isSecureContext) : true,
    ua_data_platform: null,
    ua_data_mobile: null,
    ua_data_brands: null,
    webgl_renderer: null,
    canvas_sample_a: null,
    canvas_sample_b: null,
  }};
  try {{
    const uad = navigator.userAgentData;
    if (uad) {{
      out.ua_data_platform = typeof uad.platform === 'string' ? uad.platform : null;
      out.ua_data_mobile = typeof uad.mobile === 'boolean' ? uad.mobile : null;
      if (Array.isArray(uad.brands)) {{
        out.ua_data_brands = uad.brands.map((b) => ({{
          brand: String(b.brand || ''),
          version: String(b.version || ''),
        }}));
      }}
    }}
  }} catch (_) {{}}
  if ({check_webgl}) {{
    try {{
      const c = document.createElement('canvas');
      const gl = c.getContext('webgl2') || c.getContext('webgl') || c.getContext('experimental-webgl');
      if (gl) {{
        const ext = gl.getExtension('WEBGL_debug_renderer_info');
        if (ext) {{
          const r = gl.getParameter(ext.UNMASKED_RENDERER_WEBGL);
          if (typeof r === 'string') out.webgl_renderer = r;
        }}
      }}
    }} catch (_) {{}}
  }}
  if ({check_canvas}) {{
    try {{
      const draw = () => {{
        const c = document.createElement('canvas');
        c.width = 32;
        c.height = 16;
        const ctx = c.getContext('2d');
        if (!ctx) return null;
        ctx.fillStyle = '#335dcc';
        ctx.fillRect(0, 0, 32, 16);
        ctx.fillStyle = '#33dd9d';
        ctx.font = '11px sans-serif';
        ctx.fillText('hlw', 2, 12);
        return c.toDataURL('image/png');
      }};
      out.canvas_sample_a = draw();
      out.canvas_sample_b = draw();
    }} catch (_) {{}}
  }}
  return out;
}})()"#
    );
    let reply = client
        .send(
            "Runtime.evaluate",
            json!({
                "expression": probe_js,
                "returnByValue": true,
                "awaitPromise": true,
            }),
        )
        .await
        .map_err(|e| OverrideError {
            field: "native_verify",
            reason: e.to_string(),
        })?;
    if let Some(exc) = reply.get("exceptionDetails") {
        return Err(OverrideError {
            field: "native_verify",
            reason: format!("probe threw an exception: {exc}"),
        });
    }
    let val = reply
        .pointer("/result/value")
        .cloned()
        .ok_or_else(|| OverrideError {
            field: "native_verify",
            reason: "probe returned no value".into(),
        })?;
    let readback: NativeReadback = serde_json::from_value(val).map_err(|e| OverrideError {
        field: "native_verify",
        reason: format!("could not decode probe readback: {e}"),
    })?;
    check_native_readback(overrides, &readback)
}

/// Pure verification of a [`NativeReadback`] against expected [`PostLaunchOverrides`].
pub fn check_native_readback(
    overrides: &PostLaunchOverrides,
    readback: &NativeReadback,
) -> Result<(), OverrideError> {
    if let Some(expected_ua) = &overrides.user_agent {
        match readback.user_agent.as_deref() {
            Some(actual) if actual == expected_ua => {}
            other => {
                return Err(OverrideError {
                    field: "user_agent",
                    reason: format!(
                        "native engine user_agent mismatch: expected {expected_ua:?}, got {other:?}"
                    ),
                });
            }
        }
        let expected_nav_platform = derive_platform(expected_ua);
        if !expected_nav_platform.is_empty() {
            if let Some(ref actual_nav_platform) = readback.navigator_platform {
                if platform_os_family(actual_nav_platform)
                    != platform_os_family(expected_nav_platform)
                {
                    return Err(OverrideError {
                        field: "platform",
                        reason: format!(
                            "native navigator.platform mismatch: expected {expected_nav_platform:?}, got {actual_nav_platform:?}"
                        ),
                    });
                }
            }
        }
        // Blink marks `navigator.userAgentData` `[SecureContext]` in `NavigatorUA.idl`,
        // so on `about:blank` (immediately after process launch) or plain `http://`
        // pages `window.isSecureContext` is `false` and `navigator.userAgentData` is
        // `undefined`. Require `userAgentData` whenever `is_secure_context` is `true`
        // or whenever `userAgentData` was nonetheless populated.
        let uad_present = readback.ua_data_platform.is_some()
            || readback.ua_data_mobile.is_some()
            || readback.ua_data_brands.is_some();
        if !expected_ua.contains("HeadlessChrome") && (readback.is_secure_context || uad_present) {
            if let Some(expected_meta) = derive_user_agent_metadata(expected_ua) {
                let expected_platform = expected_meta
                    .get("platform")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let expected_mobile = expected_meta
                    .get("mobile")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if readback.ua_data_platform.as_deref() != Some(expected_platform) {
                    return Err(OverrideError {
                        field: "user_agent_data",
                        reason: format!(
                            "native userAgentData.platform mismatch: expected {expected_platform:?}, got {:?}",
                            readback.ua_data_platform
                        ),
                    });
                }
                if readback.ua_data_mobile != Some(expected_mobile) {
                    return Err(OverrideError {
                        field: "user_agent_data",
                        reason: format!(
                            "native userAgentData.mobile mismatch: expected {expected_mobile}, got {:?}",
                            readback.ua_data_mobile
                        ),
                    });
                }
                if let Some(expected_brands) =
                    expected_meta.get("brands").and_then(|v| v.as_array())
                {
                    let actual_brands = readback.ua_data_brands.as_deref().unwrap_or(&[]);
                    // Verify every non-GREASE brand (e.g. "Google Chrome", "Chromium", "Microsoft Edge")
                    // is present with the matching major version.
                    for eb in expected_brands {
                        let Some(brand) = eb.get("brand").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        let Some(ver) = eb.get("version").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        if brand.contains("Not") && brand.contains("Brand") {
                            continue;
                        }
                        let matched = actual_brands
                            .iter()
                            .any(|ab| ab.brand == brand && ab.version == ver);
                        if !matched {
                            return Err(OverrideError {
                                field: "user_agent_data",
                                reason: format!(
                                    "native userAgentData.brands missing {brand} v{ver}; got {actual_brands:?}"
                                ),
                            });
                        }
                    }
                }
            }
        }
    }

    if let Some(expected_renderer) = &overrides.webgl_renderer {
        match readback.webgl_renderer.as_deref() {
            Some(actual) if actual == expected_renderer => {}
            other => {
                return Err(OverrideError {
                    field: "webgl_renderer",
                    reason: format!(
                        "native WebGL UNMASKED_RENDERER_WEBGL mismatch: expected {expected_renderer:?}, got {other:?}"
                    ),
                });
            }
        }
    }

    if overrides.canvas_noise {
        let a = readback.canvas_sample_a.as_deref().unwrap_or_default();
        let b = readback.canvas_sample_b.as_deref().unwrap_or_default();
        if !a.starts_with("data:image/png;base64,") || a.len() <= "data:image/png;base64,".len() {
            return Err(OverrideError {
                field: "canvas_noise",
                reason: "native seeded canvas sample was empty or invalid".into(),
            });
        }
        if a != b {
            return Err(OverrideError {
                field: "canvas_noise",
                reason: "native seeded canvas sample is non-deterministic across identical draws"
                    .into(),
            });
        }
    }

    Ok(())
}

/// Maps a `navigator.platform` string to its canonical OS family so valid
/// arch variants (e.g. `"Linux armv8l"` vs `"Linux aarch64"` on Android) agree
/// while cross-OS leaks (e.g. `"MacIntel"` vs `"Win32"`) fail immediately.
fn platform_os_family(platform: &str) -> &'static str {
    let lower = platform.to_ascii_lowercase();
    if lower.contains("android") || lower.contains("armv8") || lower.contains("aarch64") {
        "android"
    } else if lower.contains("iphone") || lower.contains("ipad") || lower.contains("ipod") {
        "ios"
    } else if lower.contains("mac") {
        "macos"
    } else if lower.contains("win") {
        "windows"
    } else if lower.contains("linux") || lower.contains("x11") {
        "linux"
    } else {
        "other"
    }
}

/// Whether `url` is a Chromium internal WebUI, DevTools, or extension page
/// that must never be overridden, reloaded, or injected with Co-Pilot UI.
fn is_internal_webui_url(url: &str) -> bool {
    url.starts_with("chrome://")
        || url.starts_with("chrome-untrusted://")
        || url.starts_with("devtools://")
        || url.starts_with("chrome-extension://")
}

/// Classifies an attached CDP target so page-only commands (like
/// `Emulation.setDeviceMetricsOverride`) are never sent to OOPIFs or workers,
/// and OOPIFs never stall waiting on per-renderer retry sleeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TargetRole {
    Page,
    Iframe,
    Worker,
}

/// Queries Chrome's native `User-Agent` when `accept_languages` must be applied
/// without a custom UA override, since CDP `Network.setUserAgentOverride`
/// requires a non-absent `userAgent` string.
async fn native_user_agent(
    client: &CdpClient,
    session: Option<&str>,
    role: TargetRole,
) -> Option<String> {
    if let Ok(v) = send_via(client, None, "Browser.getVersion", json!({})).await {
        if let Some(ua) = v.get("userAgent").and_then(|u| u.as_str()) {
            if !ua.is_empty() {
                return Some(ua.to_string());
            }
        }
    }
    // Never invoke `Runtime.evaluate` inside a flattened child session (`session.is_some()`):
    // targets attached with `waitForDebuggerOnStart` deadlock on `Runtime.evaluate` until
    // `Runtime.runIfWaitingForDebugger` is sent.
    if role != TargetRole::Worker && session.is_none() {
        if let Ok(v) = send_via(
            client,
            session,
            "Runtime.evaluate",
            json!({ "expression": "navigator.userAgent", "returnByValue": true }),
        )
        .await
        {
            if let Some(ua) = v.pointer("/result/value").and_then(|u| u.as_str()) {
                if !ua.is_empty() {
                    return Some(ua.to_string());
                }
            }
        }
    }
    None
}

/// Sends `method` on the connection itself, or inside a flattened session.
///
/// The two shapes exist because a page client addresses one target while the
/// tab watcher addresses many; everything else about the sequence is shared,
/// so it lives in one place rather than being duplicated into drift.
async fn send_via(
    client: &CdpClient,
    session: Option<&str>,
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, hollow_cdp::CdpError> {
    match session {
        Some(s) => client.send_in_session(s, method, params).await,
        None => client.send(method, params).await,
    }
}

/// The work of [`apply_overrides`], in the session the caller names.
///
/// `tolerant` is the watcher's mode, and exists because Chrome holds one
/// locale and one timezone override **per renderer**, owned by the session
/// that set it: a second session applying the same override to the same
/// renderer is told one is "already in effect". That earlier session is
/// Hollow's own - the page client at launch - and the values are the
/// profile's, so the target is already in the state this command produces and
/// the refusal is success. The strict mode, used for the page the caller
/// just attached to, keeps every failure fatal so a launch cannot half-claim
/// its identity.
async fn apply_via(
    client: &CdpClient,
    session: Option<&str>,
    overrides: &PostLaunchOverrides,
    tolerant: bool,
    role: TargetRole,
    mode: OverrideMode,
) -> Result<(), OverrideError> {
    if mode == OverrideMode::Native {
        // The Hollow engine fork applies timezone, locale, UA, geolocation,
        // hardware, WebGL, and seeded noise natively from `fingerprint.json`.
        return Ok(());
    }
    let is_worker = role == TargetRole::Worker;
    let is_page = role == TargetRole::Page;
    // Only top-level pages may race a closing validation session on startup and
    // benefit from the 60 ms "already in effect" retry; cross-origin OOPIFs share
    // an already-overridden renderer or return immediately without sleeping.
    let retry_already_in_effect = is_page;

    if !is_worker {
        if let Some(tz) = &overrides.timezone {
            send_override(
                client,
                session,
                "Emulation.setTimezoneOverride",
                json!({ "timezoneId": tz }),
                "timezone",
                tolerant,
                retry_already_in_effect,
            )
            .await?;
        }
    }

    let needs_user_agent = overrides.user_agent.is_some();
    let needs_languages = overrides.accept_languages.is_some();

    if !is_worker && needs_languages {
        send_override(
            client,
            session,
            "Emulation.setLocaleOverride",
            json!({
                "locale": primary_locale(overrides.accept_languages.as_deref().unwrap_or_default()),
            }),
            "accept_languages",
            tolerant,
            retry_already_in_effect,
        )
        .await?;
    }

    if needs_user_agent || needs_languages {
        let resolved_ua = match &overrides.user_agent {
            Some(ua) => Some(ua.clone()),
            None => native_user_agent(client, session, role).await,
        };
        if let Some(ua) = resolved_ua {
            let mut params = json!({ "userAgent": ua });
            if needs_user_agent {
                let platform = derive_platform(&ua);
                if !platform.is_empty() {
                    params["platform"] = json!(platform);
                }
            }
            if !ua.contains("HeadlessChrome") {
                if let Some(mut metadata) = derive_user_agent_metadata(&ua) {
                    let is_mob = metadata
                        .get("mobile")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    metadata["formFactors"] =
                        json!(if is_mob { ["Mobile"] } else { ["Desktop"] });
                    params["userAgentMetadata"] = metadata;
                }
            }
            if let Some(langs) = &overrides.accept_languages {
                params["acceptLanguage"] = json!(strip_quality_values(langs));
            }
            if let Err(net_err) = send_override(
                client,
                session,
                "Network.setUserAgentOverride",
                params.clone(),
                "user_agent",
                tolerant,
                false,
            )
            .await
            {
                let mut fallback = json!({ "userAgent": ua });
                if let Some(p) = params.get("platform") {
                    fallback["platform"] = p.clone();
                }
                if let Some(al) = params.get("acceptLanguage") {
                    fallback["acceptLanguage"] = al.clone();
                }
                if send_override(
                    client,
                    session,
                    "Network.setUserAgentOverride",
                    fallback,
                    "user_agent",
                    tolerant,
                    false,
                )
                .await
                .is_err()
                {
                    return Err(net_err);
                }
            }
            // The Emulation alias of the same override reaches the renderer's
            // `navigator` on some Chrome builds where the Network form alone does
            // not. Worker targets do not support `Emulation.*` and deadlock if sent
            // while paused. When desktop Chromium refuses `userAgentMetadata.mobile: true`,
            // retry without `userAgentMetadata` so C++ `platform` and `userAgent`
            // still land natively on the renderer.
            if !is_worker {
                let mut emu_res = send_via(
                    client,
                    session,
                    "Emulation.setUserAgentOverride",
                    params.clone(),
                )
                .await;
                if let Err(ref e) = emu_res {
                    if retry_already_in_effect && is_already_in_effect(e) {
                        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
                        emu_res = send_via(
                            client,
                            session,
                            "Emulation.setUserAgentOverride",
                            params.clone(),
                        )
                        .await;
                    }
                }
                if let Err(e) = emu_res {
                    let mut fallback = json!({ "userAgent": ua });
                    if let Some(p) = params.get("platform") {
                        fallback["platform"] = p.clone();
                    }
                    if let Some(al) = params.get("acceptLanguage") {
                        fallback["acceptLanguage"] = al.clone();
                    }
                    let mut fb_res = send_via(
                        client,
                        session,
                        "Emulation.setUserAgentOverride",
                        fallback.clone(),
                    )
                    .await;
                    if let Err(ref e2) = fb_res {
                        if retry_already_in_effect && is_already_in_effect(e2) {
                            tokio::time::sleep(std::time::Duration::from_millis(60)).await;
                            fb_res = send_via(
                                client,
                                session,
                                "Emulation.setUserAgentOverride",
                                fallback,
                            )
                            .await;
                        }
                    }
                    if let Err(e2) = fb_res {
                        tracing::debug!(error = %e, fallback_error = %e2, "the renderer-side user agent alias did not land");
                    }
                }
            }
        }
    }

    if !is_worker {
        if let Some(geo) = &overrides.geolocation {
            send_override(
                client,
                session,
                "Emulation.setGeolocationOverride",
                json!({
                    "latitude": geo.latitude,
                    "longitude": geo.longitude,
                    "accuracy": geo.accuracy_metres,
                }),
                "geolocation",
                tolerant,
                false,
            )
            .await?;
        }

        // `Emulation.setTouchEmulationEnabled` and `Emulation.setDeviceMetricsOverride`
        // are top-level page commands (`-32000: Command can only be executed on top-level
        // targets` on OOPIFs like Cloudflare Turnstile widgets).
        if is_page {
            if let Some(ua) = &overrides.user_agent {
                if is_mobile_user_agent(ua) {
                    let _ = send_via(
                        client,
                        session,
                        "Emulation.setTouchEmulationEnabled",
                        json!({ "enabled": true, "maxTouchPoints": 5 }),
                    )
                    .await;
                    if let (Some(w), Some(h)) = (overrides.screen_width, overrides.screen_height) {
                        let work = hollow_core::primary_host_work_area();
                        let (vp_w, vp_h) = hollow_core::fit_mobile_emulation_viewport(w, h, work);
                        let dpr = if w >= 700 { 2 } else { 3 };
                        let _ = send_via(
                            client,
                            session,
                            "Emulation.setDeviceMetricsOverride",
                            json!({
                                "width": vp_w,
                                "height": vp_h,
                                "deviceScaleFactor": dpr,
                                "mobile": true,
                                "screenWidth": w,
                                "screenHeight": h,
                            }),
                        )
                        .await;
                    }
                } else {
                    let _ = send_via(
                        client,
                        session,
                        "Emulation.setTouchEmulationEnabled",
                        json!({ "enabled": false }),
                    )
                    .await;
                    let _ =
                        send_via(client, session, "Emulation.clearDeviceMetricsOverride", json!({}))
                            .await;
                }
            }
        }

        if let Some(cores) = overrides.hardware_concurrency {
            let _ = send_via(
                client,
                session,
                "Emulation.setHardwareConcurrencyOverride",
                json!({ "hardwareConcurrency": cores }),
            )
            .await;
        }
    }

    if is_worker {
        // When `session.is_some()`, the worker is paused on line 0 (`waitForDebuggerOnStart`)
        // and `Runtime.evaluate` would deadlock until `Runtime.runIfWaitingForDebugger` runs;
        // `apply_to_attached` evaluates the worker footprint script right after releasing it.
        if session.is_none() {
            if let Some(source) = build_worker_footprint_script(overrides) {
                let _ = send_via(
                    client,
                    session,
                    "Runtime.evaluate",
                    json!({ "expression": source, "returnByValue": false }),
                )
                .await;
            }
        }
    } else if let Some(source) = build_footprint_script(overrides) {
        let _ = send_via(client, session, "Page.enable", json!({})).await;
        send_override(
            client,
            session,
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": source }),
            "hardware_footprint",
            tolerant,
            false,
        )
        .await?;
        if session.is_none() {
            let _ = send_via(
                client,
                session,
                "Runtime.evaluate",
                json!({ "expression": source, "returnByValue": false }),
            )
            .await;
        }
    }

    Ok(())
}

/// Sends one override command, deciding how fatal a failure is.
///
/// `tolerant` softens three Chrome refusals that are correct refusals of our
/// own earlier work, not of the caller's input: an override already in effect
/// on a shared renderer (same profile, same values), a dangerous-operation
/// refusal for user-agent metadata Chrome believes contradicts the target
/// (e.g. `mobile` on a desktop-only build), and anything else that names the
/// refusal rather than the connection. A strict path keeps everything fatal.
async fn send_override(
    client: &CdpClient,
    session: Option<&str>,
    method: &str,
    params: serde_json::Value,
    field: &'static str,
    tolerant: bool,
    retry_already_in_effect: bool,
) -> Result<(), OverrideError> {
    match send_via(client, session, method, params.clone()).await {
        Ok(_) => Ok(()),
        Err(e) if tolerant && retry_already_in_effect && is_already_in_effect(&e) => {
            // If an earlier short-lived validation session is still tearing down in
            // Chrome, retry once after 60 ms so this persistent session acquires the
            // timezone/locale lock before falling back to tolerant success.
            tokio::time::sleep(std::time::Duration::from_millis(60)).await;
            match send_via(client, session, method, params).await {
                Ok(_) => Ok(()),
                Err(e2) if is_harmless_refusal(&e2) => Ok(()),
                Err(e2) => Err(OverrideError {
                    field,
                    reason: e2.to_string(),
                }),
            }
        }
        Err(e) if tolerant && is_harmless_refusal(&e) => {
            tracing::debug!(
                field,
                error = %e,
                "Chrome refused an override that is either already in effect or not applicable to this build"
            );
            Ok(())
        }
        Err(e) => Err(OverrideError {
            field,
            reason: e.to_string(),
        }),
    }
}

/// Whether a CDP error is Chrome refusing an override for a reason that is
/// correct for *our* state, not a problem with the caller's configuration.
///
/// Two cases, matched on the Chrome error message because the protocol assigns
/// no code to either:
///
/// * "already in effect" — the renderer already carries this profile's
///   override, set by an earlier session. Harmless.
/// * "dangerous operation" — Chrome refuses a parameter combination it
///   considers unsafe for this build (e.g. `userAgentMetadata.mobile` on a
///   desktop-only build, or extra params a restricted-mode Chrome treats as
///   a security escape). The target is still fully functional with the
///   Network-level override that preceded this, and the refusal is Chrome
///   telling us so, not the connection dying.
fn is_harmless_refusal(e: &hollow_cdp::CdpError) -> bool {
    matches!(
        e,
        hollow_cdp::CdpError::Protocol { message, code, .. }
            if matches!(code.0, Some(-32601 | -32001))
                || message.contains("is already in effect")
                || message.contains("dangerous operation")
                || message.contains("wasn't found")
                || message.contains("Session with given id not found")
                || message.contains("No target with given id")
    )
}

/// Whether a CDP error is Chrome refusing a per-renderer override because
/// another session already installed one.
///
/// Matched on the message because the protocol gives it no code of its own;
/// the wording ("Another locale override is already in effect") names exactly
/// the state that makes the refusal harmless: the renderer is already
/// overridden, and by us.
#[allow(dead_code)] // retained for clarity; is_harmless_refusal subsumes it
fn is_already_in_effect(e: &hollow_cdp::CdpError) -> bool {
    matches!(
        e,
        hollow_cdp::CdpError::Protocol { message, .. } if message.contains("is already in effect")
    )
}

/// Keeps a browser's targets consistent with a profile's overrides.
///
/// The watcher owns a browser-level connection; dropping this stops it, and
/// targets opened afterwards report the host's values again. Held by whatever
/// owns the browser - the gateway session or the API's launcher - so the watch
/// lives exactly as long as the browser it was started for.
#[derive(Debug)]
pub struct OverrideWatch {
    stop: tokio::sync::watch::Sender<bool>,
    done: Option<tokio::task::JoinHandle<()>>,
}

impl OverrideWatch {
    /// Signals the watcher loop to stop and waits for its browser-level CDP
    /// connection (`task_client.close()`) to finish tearing down in Chromium so
    /// per-renderer `Emulation` locks are fully released before a replacement
    /// watcher attaches.
    pub async fn shutdown(mut self) {
        let _ = self.stop.send(true);
        if let Some(handle) = self.done.take() {
            let _ = tokio::time::timeout(std::time::Duration::from_millis(1500), handle).await;
        }
    }
}

impl Drop for OverrideWatch {
    fn drop(&mut self) {
        // An error means the task already ended, which is the desired state.
        let _ = self.stop.send(true);
    }
}

/// Everything a browser-level attach has to do for one launch.
enum WatchEvent {
    /// A target was attached, and is waiting for the debugger.
    Attached(CdpEvent),
    /// A page called the bar's binding.
    Binding(CdpEvent),
}

/// [`supervise`] with no bar: overrides and nothing else.
///
/// Its own entry point rather than `None` at the gateway session's call site,
/// because that path has no task registry to hand a task to and the absence is
/// a property of the caller, not of the watcher.
pub async fn supervise_overrides(
    port: u16,
    overrides: &PostLaunchOverrides,
) -> Result<OverrideWatch, OverrideError> {
    supervise_overrides_with_mode(port, overrides, OverrideMode::Injected).await
}

/// Mode-aware counterpart to [`supervise_overrides`].
pub async fn supervise_overrides_with_mode(
    port: u16,
    overrides: &PostLaunchOverrides,
    mode: OverrideMode,
) -> Result<OverrideWatch, OverrideError> {
    supervise_with_mode(port, overrides, None, mode).await
}

/// Watches a browser for targets that appear later, and prepares each one.
///
/// This is the other half of [`apply_overrides`]: that reaches the target the
/// caller is attached to, this reaches everything the browser opens
/// afterwards - Ctrl+T, a `target="_blank"` link, a `window.open`, and
/// out-of-process iframes, which have a `navigator` of their own.
///
/// The watcher connects at the browser level, so it sees targets no page client
/// is attached to, and attaches each with `waitForDebuggerOnStart` so the
/// overrides land before the target's first navigation rather than racing it.
/// Every attached target is released afterwards, override or not: a tab left
/// waiting for a debugger is a tab that never appears, which is a worse
/// failure than one reporting the host's identity.
///
/// Existing targets are attached too, the moment auto-attach is turned on, so
/// the browser is consistent from this call rather than from its next tab.
///
/// `tap` additionally puts the agent bar on every page and forwards what is
/// typed into it; the tap is held for the life of the watch, because the
/// bar's identity is part of what each new tab is given.
pub async fn supervise(
    port: u16,
    overrides: &PostLaunchOverrides,
    tap: Option<&OverlayTap>,
) -> Result<OverrideWatch, OverrideError> {
    supervise_with_mode(port, overrides, tap, OverrideMode::Injected).await
}

/// Mode-aware counterpart to [`supervise`].
pub async fn supervise_with_mode(
    port: u16,
    overrides: &PostLaunchOverrides,
    tap: Option<&OverlayTap>,
    mode: OverrideMode,
) -> Result<OverrideWatch, OverrideError> {
    supervise_with_copilot_and_mode(port, overrides, tap, None, mode).await
}

/// Like [`supervise`], additionally installing the isolated-world Co-Pilot UI
/// (`Page.createIsolatedWorld` + scoped `Runtime.addBinding`) on every page target.
pub async fn supervise_with_copilot(
    port: u16,
    overrides: &PostLaunchOverrides,
    tap: Option<&OverlayTap>,
    copilot: Option<&CopilotTap>,
) -> Result<OverrideWatch, OverrideError> {
    supervise_with_copilot_and_mode(port, overrides, tap, copilot, OverrideMode::Injected).await
}

/// Mode-aware counterpart to [`supervise_with_copilot`].
///
/// In [`OverrideMode::Native`], skips all CDP identity overrides and footprint
/// scripts on attached targets while keeping overlay and isolated-world
/// Co-Pilot taps working unchanged.
pub async fn supervise_with_copilot_and_mode(
    port: u16,
    overrides: &PostLaunchOverrides,
    tap: Option<&OverlayTap>,
    copilot: Option<&CopilotTap>,
    mode: OverrideMode,
) -> Result<OverrideWatch, OverrideError> {
    let info = hollow_cdp::browser_endpoint(port)
        .await
        .map_err(|e| OverrideError {
            field: "browser_endpoint",
            reason: e.to_string(),
        })?;
    let client = CdpClient::connect(&info.websocket_url)
        .await
        .map_err(|e| OverrideError {
            field: "browser_endpoint",
            reason: e.to_string(),
        })?;

    // Subscribed before auto-attach is switched on, because turning it on
    // attaches every existing target and those events are the watcher's first
    // work. Subscribing afterwards would race them, and a tab opened in the
    // gap would run unoverridden.
    let mut events = client.subscribe("Target.attachedToTarget").await;
    // The bar's channel rides the same connection: a page's
    // `Runtime.bindingCalled` is tagged with the session that added the
    // binding, so one watcher serves every tab.
    let mut bindings = match tap.is_some() || copilot.is_some() {
        true => Some(client.subscribe("Runtime.bindingCalled").await),
        false => None,
    };

    // Count existing attachable non-WebUI `page`/`iframe` targets before enabling
    // `Target.setAutoAttach` so we can wait up to 500 ms for their initial
    // `apply_to_attached` pass to finish before returning `Ok(OverrideWatch)`.
    let initial_attachable = match client.send("Target.getTargets", json!({})).await {
        Ok(v) => v
            .get("targetInfos")
            .and_then(|arr| arr.as_array())
            .map(|arr| {
                arr.iter()
                    .filter(|info| {
                        let kind = info
                            .get("type")
                            .and_then(|t| t.as_str())
                            .unwrap_or_default();
                        let url = info.get("url").and_then(|u| u.as_str()).unwrap_or_default();
                        (kind == "page" || kind == "iframe") && !is_internal_webui_url(url)
                    })
                    .count()
            })
            .unwrap_or(0),
        Err(_) => 0,
    };
    let initial_sync = std::sync::Arc::new((
        std::sync::atomic::AtomicUsize::new(initial_attachable),
        tokio::sync::Notify::new(),
    ));

    client
        .send(
            "Target.setAutoAttach",
            json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true }),
        )
        .await
        .map_err(|e| OverrideError {
            field: "auto_attach",
            reason: e.to_string(),
        })?;

    let (stop, mut stop_rx) = tokio::sync::watch::channel(false);
    let supervised = overrides.clone();
    let supervised_tap = tap.cloned();
    let supervised_copilot = copilot.cloned();
    let task_client = client.clone();
    let task_initial_sync = initial_sync.clone();
    let task_handle = tokio::spawn(async move {
        loop {
            let ev = tokio::select! {
                ev = events.recv() => match ev {
                    Some(e) => WatchEvent::Attached(e),
                    // The connection is gone; nothing left to watch.
                    None => break,
                },
                ev = next_binding(&mut bindings) => match ev {
                    Some(e) => WatchEvent::Binding(e),
                    None => break,
                },
                _ = stop_rx.changed() => break,
            };
            match ev {
                WatchEvent::Attached(ev) => {
                    let c = task_client.clone();
                    let ov = supervised.clone();
                    let t = supervised_tap.clone();
                    let cp = supervised_copilot.clone();
                    let sync = task_initial_sync.clone();
                    tokio::spawn(async move {
                        apply_to_attached(
                            &c,
                            &ov,
                            mode,
                            t.as_ref(),
                            cp.as_ref(),
                            ev.params,
                            Some(&sync),
                        )
                        .await;
                    });
                }
                WatchEvent::Binding(ev) => {
                    let name = ev.params.get("name").and_then(|n| n.as_str());
                    if name == Some(copilot::COPILOT_BINDING) {
                        if let Some(cp) = supervised_copilot.as_ref() {
                            let payload = ev
                                .params
                                .get("payload")
                                .and_then(|p| p.as_str())
                                .unwrap_or_default();
                            if let Err(reason) = cp.dispatch_raw(payload) {
                                tracing::debug!(
                                    reason,
                                    "dropped malformed isolated-world copilot event"
                                );
                            }
                        }
                    } else if let Some(tap) = supervised_tap.as_ref() {
                        handle_binding(&task_client, tap, ev).await;
                    }
                }
            }
        }
        // Closing rather than merely dropping: the reader task holds the socket
        // half open until the remote closes, and a browser that outlives the
        // watch (stop, then a late relaunch on the same port) would otherwise
        // keep this connection - and its auto-attach - quietly alive.
        task_client.close().await;
    });

    if initial_attachable > 0 {
        let wait_initial = async {
            while initial_sync.0.load(std::sync::atomic::Ordering::Acquire) > 0 {
                let notified = initial_sync.1.notified();
                if initial_sync.0.load(std::sync::atomic::Ordering::Acquire) == 0 {
                    break;
                }
                notified.await;
            }
        };
        let _ = tokio::time::timeout(std::time::Duration::from_millis(1500), wait_initial).await;
    }

    Ok(OverrideWatch {
        stop,
        done: Some(task_handle),
    })
}

/// Waits for the next binding call, or forever when there is no bar.
async fn next_binding(rx: &mut Option<EventHandler>) -> Option<CdpEvent> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

/// Forwards one binding call to the task registry, then answers the page.
///
/// The answer is awaited in its own task so a slow start - a profile whose
/// browser has to come up, a database write - does not hold the watcher's
/// loop, and with it every other tab's attach.
async fn handle_binding(client: &CdpClient, tap: &OverlayTap, ev: CdpEvent) {
    if ev.params.get("name").and_then(|n| n.as_str()) != Some(overlay::BINDING) {
        return;
    }
    let Some(session) = ev.session_id.clone() else {
        // A call without a session did not come from a page this watcher
        // attached, so there is no page to answer.
        return;
    };
    let payload = ev
        .params
        .get("payload")
        .and_then(|p| p.as_str())
        .unwrap_or_default()
        .to_string();

    let answer = match tap.dispatch(&payload) {
        Ok(answer) => answer,
        Err(e) => {
            overlay::report(client, &session, false, e.message()).await;
            return;
        }
    };

    let client = client.clone();
    tokio::spawn(async move {
        let (ok, message) = match answer.await {
            Ok(Ok(message)) => (true, message),
            Ok(Err(message)) => (false, message),
            // The registry dropped its half without replying, which means it
            // went away mid-start.
            Err(_) => (
                false,
                "Hollow dropped the task before it started.".to_string(),
            ),
        };
        overlay::report(&client, &session, ok, &message).await;
    });
}

/// Overrides one newly attached target, installs the bar if it is a page, and
/// then releases it.
async fn apply_to_attached(
    client: &CdpClient,
    overrides: &PostLaunchOverrides,
    mode: OverrideMode,
    tap: Option<&OverlayTap>,
    copilot: Option<&CopilotTap>,
    params: serde_json::Value,
    initial_sync: Option<&std::sync::Arc<(std::sync::atomic::AtomicUsize, tokio::sync::Notify)>>,
) {
    let Some(session) = params.get("sessionId").and_then(|s| s.as_str()) else {
        return;
    };
    let kind = params
        .pointer("/targetInfo/type")
        .and_then(|t| t.as_str())
        .unwrap_or_default();
    let url = params
        .pointer("/targetInfo/url")
        .and_then(|u| u.as_str())
        .unwrap_or_default();
    let waiting_for_debugger = params
        .get("waitingForDebugger")
        .and_then(|w| w.as_bool())
        .unwrap_or(false);

    if is_internal_webui_url(url) {
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            client.send_in_session(session, "Runtime.runIfWaitingForDebugger", json!({})),
        )
        .await;
        return;
    }

    struct InitialSyncGuard<'a>(
        Option<&'a std::sync::Arc<(std::sync::atomic::AtomicUsize, tokio::sync::Notify)>>,
    );
    impl Drop for InitialSyncGuard<'_> {
        fn drop(&mut self) {
            if let Some(sync) = self.0 {
                if sync.0.fetch_update(
                    std::sync::atomic::Ordering::AcqRel,
                    std::sync::atomic::Ordering::Acquire,
                    |n| n.checked_sub(1),
                ) == Ok(1)
                {
                    sync.1.notify_one();
                }
            }
        }
    }
    let _initial_guard = InitialSyncGuard(
        (kind == "page" || kind == "iframe")
            .then_some(initial_sync)
            .flatten(),
    );

    // Pages, out-of-process iframes, and workers all carry a navigator /
    // WebGL context that fingerprinting scripts inspect. Tolerant mode: a
    // target that shares a renderer with one already overridden may refuse
    // a duplicate override, and that refusal is the state we wanted.
    let is_shared_or_service_worker = matches!(kind, "shared_worker" | "service_worker");
    let is_worker = matches!(kind, "worker" | "shared_worker" | "service_worker");
    let role = match kind {
        "page" => TargetRole::Page,
        "iframe" => TargetRole::Iframe,
        _ => TargetRole::Worker,
    };

    let is_ios_target = overrides
        .user_agent
        .as_deref()
        .and_then(derive_target_os)
        == Some("ios");

    // SharedWorkers and ServiceWorkers can deadlock on CDP override commands sent
    // while paused on line 0 (`waitForDebuggerOnStart: true`), stalling challenge
    // widgets (e.g. Cloudflare Turnstile) for the full 5s timeout. Release them
    // immediately first, then apply best-effort overrides with tight bounds.
    if is_shared_or_service_worker {
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            client.send_in_session(session, "Runtime.runIfWaitingForDebugger", json!({})),
        )
        .await;
        if mode == OverrideMode::Injected {
            let _ = tokio::time::timeout(
                std::time::Duration::from_millis(800),
                apply_via(
                    client,
                    Some(session),
                    overrides,
                    true,
                    TargetRole::Worker,
                    mode,
                ),
            )
            .await;
            if let Some(source) = build_worker_footprint_script(overrides) {
                let _ = tokio::time::timeout(
                    std::time::Duration::from_millis(800),
                    client.send_in_session(
                        session,
                        "Runtime.evaluate",
                        json!({ "expression": source, "returnByValue": false }),
                    ),
                )
                .await;
            }
        } else if mode == OverrideMode::Native {
            let _ = tokio::time::timeout(
                std::time::Duration::from_millis(800),
                apply_native_supplements(client, Some(session), overrides, TargetRole::Worker),
            )
            .await;
            if is_ios_target {
                let _ = tokio::time::timeout(
                    std::time::Duration::from_millis(500),
                    client.send_in_session(
                        session,
                        "Runtime.evaluate",
                        json!({
                            "expression": "try { delete WorkerNavigator.prototype.userAgentData; } catch (_) {}",
                            "returnByValue": false
                        }),
                    ),
                )
                .await;
            }
        }
        return;
    }

    let need_child_auto_attach = mode == OverrideMode::Injected
        || (mode == OverrideMode::Native
            && (overrides.accept_languages.is_some() || is_ios_target));
    if need_child_auto_attach && kind == "page" {
        // Dedicated Web Workers (`new Worker(...)`) and OOPIFs are child targets of
        // the page session rather than the root browser session.
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            client.send_in_session(
                session,
                "Target.setAutoAttach",
                json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true }),
            ),
        )
        .await;
    } else if need_child_auto_attach && kind == "iframe" {
        // Inside cross-origin OOPIFs (such as third-party challenge widgets), never
        // pause nested sub-frames or sub-workers on `waitForDebuggerOnStart`, which
        // can double-stall short-timeout widget handshakes.
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            client.send_in_session(
                session,
                "Target.setAutoAttach",
                json!({
                    "autoAttach": true,
                    "waitForDebuggerOnStart": false,
                    "flatten": true,
                    "filter": [{ "type": "worker", "exclude": false }],
                }),
            ),
        )
        .await;
    }

    if mode == OverrideMode::Native && (kind == "page" || kind == "iframe" || is_worker) {
        let sup_timeout = match role {
            TargetRole::Page => std::time::Duration::from_secs(3),
            TargetRole::Iframe => std::time::Duration::from_millis(1200),
            TargetRole::Worker => std::time::Duration::from_millis(600),
        };
        let _ = tokio::time::timeout(
            sup_timeout,
            apply_native_supplements(client, Some(session), overrides, role),
        )
        .await;
    } else if mode == OverrideMode::Injected && (kind == "page" || kind == "iframe" || is_worker) {
        let override_timeout = match role {
            TargetRole::Page => std::time::Duration::from_secs(5),
            TargetRole::Iframe => std::time::Duration::from_millis(1500),
            TargetRole::Worker => std::time::Duration::from_millis(600),
        };
        match tokio::time::timeout(
            override_timeout,
            apply_via(client, Some(session), overrides, true, role, mode),
        )
        .await
        {
            Ok(Ok(())) => {
                if matches!(role, TargetRole::Page | TargetRole::Iframe)
                    && overrides.user_agent.is_none()
                    && overrides.accept_languages.is_none()
                {
                    // Chrome for Testing omits `"Google Chrome"` from `navigator.userAgentData.brands`
                    // by default. Supplying C++ `userAgentMetadata` derived from the binary's own
                    // native User-Agent restores consumer `"Google Chrome"` Client Hints brands at
                    // the exact binary version without injecting any page-world JavaScript.
                    if let Ok(Some(native_ua)) = tokio::time::timeout(
                        std::time::Duration::from_secs(2),
                        native_user_agent(client, Some(session), role),
                    )
                    .await
                    {
                        if !native_ua.contains("HeadlessChrome") {
                            if let Some(metadata) = derive_user_agent_metadata(&native_ua) {
                                let mut params = json!({
                                    "userAgent": native_ua,
                                    "userAgentMetadata": metadata,
                                });
                                let platform = derive_platform(&native_ua);
                                if !platform.is_empty() {
                                    params["platform"] = json!(platform);
                                }
                                let _ = tokio::time::timeout(
                                    std::time::Duration::from_secs(2),
                                    send_via(
                                        client,
                                        Some(session),
                                        "Network.setUserAgentOverride",
                                        params.clone(),
                                    ),
                                )
                                .await;
                                let _ = tokio::time::timeout(
                                    std::time::Duration::from_secs(2),
                                    send_via(
                                        client,
                                        Some(session),
                                        "Emulation.setUserAgentOverride",
                                        params,
                                    ),
                                )
                                .await;
                            }
                        }
                    }
                }
            }
            Ok(Err(e)) => {
                tracing::warn!(
                    session,
                    kind,
                    error = %e,
                    "could not apply the profile's overrides to a new target"
                );
            }
            Err(_) => {
                tracing::warn!(
                    session,
                    kind,
                    "timed out applying overrides to attached target; releasing debugger"
                );
            }
        }
    }

    // Resize the physical browser window to fit within the host display's usable
    // work area while respecting the profile's blueprint dimensions (including
    // portrait Android/iOS viewports like 390×844 or 412×915, and clamping
    // oversized desktop blueprints like 1920×1080 on smaller laptop screens).
    // On subsequent user-opened tabs (`initial_sync.is_none()`), preserve manual
    // user window resizing unless the window currently overflows the screen.
    if kind == "page" {
        if let (Some(target_id), Some(w), Some(h)) = (
            params
                .pointer("/targetInfo/targetId")
                .and_then(|t| t.as_str()),
            overrides.screen_width,
            overrides.screen_height,
        ) {
            let is_mobile = overrides
                .user_agent
                .as_deref()
                .is_some_and(is_mobile_user_agent);
            let outer_h = if is_mobile {
                h.saturating_add(hollow_core::CHROME_TOP_UI_HEIGHT)
            } else {
                h
            };
            fit_target_window_to_host_screen(
                client,
                target_id,
                w,
                outer_h,
                is_mobile,
                initial_sync.is_some(),
            )
            .await;
        }
    }

    // The bar goes on pages only. An iframe is part of the page above it, and
    // a bar per frame would be a bar per ad slot.
    if kind == "page" {
        if let Some(tap) = tap {
            if let Err(e) = overlay::install(client, session, tap.overlay()).await {
                tracing::warn!(session, error = %e, "could not install the agent bar on a new tab");
            }
        }
        if let Some(cp) = copilot {
            if let Err(e) = copilot::install_isolated(client, session, cp.config()).await {
                tracing::debug!(session, error = %e, "could not install isolated copilot on a new tab");
            }
        }
    }

    // A target attached with `waitForDebuggerOnStart` is paused until this
    // lands. It goes to every attached target, not only pages: a service
    // worker left waiting would stall the page that asked for it, and any
    // `Runtime.evaluate` sent before this would deadlock waiting for the
    // debugger release.
    match tokio::time::timeout(
        std::time::Duration::from_secs(2),
        client.send_in_session(session, "Runtime.runIfWaitingForDebugger", json!({})),
    )
    .await
    {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => {
            tracing::debug!(session, error = %e, "could not release a waiting target");
        }
        Err(_) => {
            tracing::debug!(session, "timed out releasing a waiting target");
        }
    }

    if mode == OverrideMode::Injected && is_worker {
        if let Some(source) = build_worker_footprint_script(overrides) {
            let _ = tokio::time::timeout(
                std::time::Duration::from_secs(2),
                client.send_in_session(
                    session,
                    "Runtime.evaluate",
                    json!({ "expression": source, "returnByValue": false }),
                ),
            )
            .await;
        }
    } else if mode == OverrideMode::Native && is_worker && is_ios_target {
        let _ = tokio::time::timeout(
            std::time::Duration::from_millis(800),
            client.send_in_session(
                session,
                "Runtime.evaluate",
                json!({
                    "expression": "try { delete WorkerNavigator.prototype.userAgentData; } catch (_) {}",
                    "returnByValue": false
                }),
            ),
        )
        .await;
    }

    // Targets attached with `waitingForDebugger == true` have not started their
    // document yet, so `Page.addScriptToEvaluateOnNewDocument` registered above
    // will run automatically as soon as the document is created. Only targets
    // that were already running before `supervise` attached (`!waiting_for_debugger`)
    // need their existing document updated or reloaded.
    if !waiting_for_debugger {
        if mode == OverrideMode::Injected && (kind == "page" || kind == "iframe") {
            if let Some(source) = build_footprint_script(overrides) {
                let _ = tokio::time::timeout(
                    std::time::Duration::from_secs(2),
                    client.send_in_session(
                        session,
                        "Runtime.evaluate",
                        json!({ "expression": source, "returnByValue": false }),
                    ),
                )
                .await;
            }
        } else if mode == OverrideMode::Native
            && is_ios_target
            && (kind == "page" || kind == "iframe")
        {
            let ios_js = build_ios_native_webkit_script(overrides);
            let _ = tokio::time::timeout(
                std::time::Duration::from_secs(2),
                client.send_in_session(
                    session,
                    "Runtime.evaluate",
                    json!({ "expression": ios_js, "returnByValue": false }),
                ),
            )
            .await;
        }
        if kind == "page" {
            if let Some(tap) = tap {
                if let Err(e) = overlay::evaluate_current(client, session, tap.overlay()).await {
                    tracing::debug!(
                        session,
                        error = %e,
                        "could not evaluate agent bar in current document"
                    );
                }
            }
            if let Some(cp) = copilot {
                if let Err(e) =
                    copilot::evaluate_current_isolated(client, session, cp.config()).await
                {
                    tracing::debug!(
                        session,
                        error = %e,
                        "could not evaluate isolated copilot in current document"
                    );
                }
            }
        }
        let is_http = url.starts_with("http://") || url.starts_with("https://");
        let should_reload_page = kind == "page"
            && has_any(overrides)
            && (is_http || url == "about:blank")
            && (mode == OverrideMode::Injected
                || (mode == OverrideMode::Native
                    && (overrides.accept_languages.is_some()
                        || overrides
                            .user_agent
                            .as_deref()
                            .is_some_and(is_mobile_user_agent))));
        if should_reload_page {
            if url.contains("amiunique.org") {
                let _ = client
                    .send_in_session(
                        session,
                        "Runtime.evaluate",
                        json!({
                            "expression": "try { localStorage.removeItem('myFp'); } catch (_) {}",
                            "returnByValue": false
                        }),
                    )
                    .await;
            }
            // Navigate to `url` rather than calling `Page.reload`: `Page.reload`
            // forces Chrome to attach `Cache-Control: max-age=0` (3.32% similarity
            // on AmIUnique), whereas `Page.navigate` performs a clean navigation
            // with the newly applied HTTP/Emulation overrides and runs
            // `Page.addScriptToEvaluateOnNewDocument` once in a fresh V8 realm.
            let _ = client
                .send_in_session(session, "Page.navigate", json!({ "url": url }))
                .await;
            let settle_ms = if is_http { 150 } else { 60 };
            tokio::time::sleep(std::time::Duration::from_millis(settle_ms)).await;
        }
    }
}

/// Applies pure C++ Blink/Network supplements on attached targets under
/// [`OverrideMode::Native`] (`supervise_with_copilot_and_mode` only;
/// [`apply_overrides_with_mode`] stays a strict zero-CDP no-op):
///
/// 1. `Emulation.setLocaleOverride` so ICU `Intl.DateTimeFormat` / `NumberFormat`
///    and localized timezone names match `accept_languages` with zero JS.
/// 2. `Network.setUserAgentOverride` so `--headless=new` navigation/fetch wire
///    `Accept-Language` headers match `accept_languages`, and `iOS` targets omit
///    `Sec-CH-UA*` wire headers.
/// 3. `Emulation.setTouchEmulationEnabled` + `Emulation.setDeviceMetricsOverride`
///    on mobile blueprints so `innerWidth <= screen.width`, `visualViewport`,
///    `(pointer: coarse)`, `(hover: none)`, and `'ontouchstart' in window` all
///    match real mobile hardware in C++ Blink.
/// 4. Minimal iOS WebKit surface cleanup (`userAgentData` removal, Apple `vendor`,
///    and `window.chrome` hiding on Mobile Safari UAs) ONLY when `target_os == "ios"`.
async fn apply_native_supplements(
    client: &CdpClient,
    session: Option<&str>,
    overrides: &PostLaunchOverrides,
    role: TargetRole,
) {
    let is_worker = role == TargetRole::Worker;
    let is_page = role == TargetRole::Page;
    let target_os = overrides.user_agent.as_deref().and_then(derive_target_os);

    if !is_worker {
        if let Some(langs) = &overrides.accept_languages {
            let loc = primary_locale(langs);
            if !loc.is_empty() {
                let _ = send_override(
                    client,
                    session,
                    "Emulation.setLocaleOverride",
                    json!({ "locale": loc }),
                    "accept_languages",
                    true,
                    is_page,
                )
                .await;
            }
        }
    }

    if overrides.accept_languages.is_some() || target_os == Some("ios") {
        let resolved_ua = match &overrides.user_agent {
            Some(ua) => Some(ua.clone()),
            None => native_user_agent(client, session, role).await,
        };
        if let Some(ua) = resolved_ua {
            let mut params = json!({ "userAgent": ua });
            if overrides.user_agent.is_some() {
                let platform = derive_platform(&ua);
                if !platform.is_empty() {
                    params["platform"] = json!(platform);
                }
            }
            if !ua.contains("HeadlessChrome") {
                if let Some(mut metadata) = derive_user_agent_metadata(&ua) {
                    let is_mob = metadata
                        .get("mobile")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    metadata["formFactors"] =
                        json!(if is_mob { ["Mobile"] } else { ["Desktop"] });
                    params["userAgentMetadata"] = metadata;
                }
            }
            if let Some(langs) = &overrides.accept_languages {
                params["acceptLanguage"] = json!(strip_quality_values(langs));
            }
            if send_via(
                client,
                session,
                "Network.setUserAgentOverride",
                params.clone(),
            )
            .await
            .is_err()
            {
                let mut fallback = json!({ "userAgent": ua });
                if let Some(p) = params.get("platform") {
                    fallback["platform"] = p.clone();
                }
                if let Some(al) = params.get("acceptLanguage") {
                    fallback["acceptLanguage"] = al.clone();
                }
                let _ =
                    send_via(client, session, "Network.setUserAgentOverride", fallback).await;
            }
        }
    }

    if is_page {
        if let Some(ua) = &overrides.user_agent {
            if is_mobile_user_agent(ua) {
                let _ = send_via(
                    client,
                    session,
                    "Emulation.setTouchEmulationEnabled",
                    json!({ "enabled": true, "maxTouchPoints": 5 }),
                )
                .await;
                if let (Some(w), Some(h)) = (overrides.screen_width, overrides.screen_height) {
                    let work = hollow_core::primary_host_work_area();
                    let (vp_w, vp_h) = hollow_core::fit_mobile_emulation_viewport(w, h, work);
                    let dpr = if w >= 700 { 2 } else { 3 };
                    let _ = send_via(
                        client,
                        session,
                        "Emulation.setDeviceMetricsOverride",
                        json!({
                            "width": vp_w,
                            "height": vp_h,
                            "deviceScaleFactor": dpr,
                            "mobile": true,
                            "screenWidth": w,
                            "screenHeight": h,
                        }),
                    )
                    .await;
                }
            }
        }
    }

    if !is_worker && target_os == Some("ios") {
        let ios_js = build_ios_native_webkit_script(overrides);
        let _ = send_via(client, session, "Page.enable", json!({})).await;
        let _ = send_via(
            client,
            session,
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": ios_js }),
        )
        .await;
    }
}

fn build_ios_native_webkit_script(overrides: &PostLaunchOverrides) -> String {
    let hide_chrome = overrides
        .user_agent
        .as_deref()
        .is_none_or(|ua| !ua.contains("CriOS") && !ua.contains("Chrome/"));
    format!(
        r#"(() => {{
  const hideChrome = {hide_chrome};
  const cloaked = new WeakMap();
  const patched = new WeakSet();
  const elide = (err, trap) => {{
    try {{
      if (err && typeof Error === 'function' && typeof Error.captureStackTrace === 'function') {{
        Error.captureStackTrace(err, trap);
      }}
    }} catch (_) {{}}
    return err;
  }};
  const patchWin = (win) => {{
    if (!win || typeof win !== 'object' || patched.has(win)) return;
    patched.add(win);
    if (win.Function && win.Function.prototype) {{
      const prev = win.Function.prototype.toString;
      if (!cloaked.has(prev)) {{
        const tsTrap = (t, thisArg, a) => {{
          if (typeof thisArg === 'function' && cloaked.has(thisArg)) return cloaked.get(thisArg);
          try {{ return Reflect.apply(t, thisArg, a); }} catch (e) {{ throw elide(e, tsTrap); }}
        }};
        const proxied = new Proxy(prev, {{ apply: tsTrap }});
        cloaked.set(proxied, 'function toString() {{ [native code] }}');
        Object.defineProperty(win.Function.prototype, 'toString', {{
          value: proxied, writable: true, configurable: true, enumerable: false
        }});
      }}
    }}
    if (win.Navigator && win.Navigator.prototype) {{
      try {{ delete win.Navigator.prototype.userAgentData; }} catch (_) {{}}
      const vd = Object.getOwnPropertyDescriptor(win.Navigator.prototype, 'vendor');
      if (vd && typeof vd.get === 'function' && !cloaked.has(vd.get)) {{
        const vTrap = (t, thisArg, a) => {{
          try {{ Reflect.apply(t, thisArg, a); }} catch (e) {{ throw elide(e, vTrap); }}
          return 'Apple Computer, Inc.';
        }};
        const vg = new Proxy(vd.get, {{ apply: vTrap }});
        cloaked.set(vg, 'function get vendor() {{ [native code] }}');
        Object.defineProperty(win.Navigator.prototype, 'vendor', {{
          get: vg, enumerable: vd.enumerable, configurable: true
        }});
      }}
    }}
    if (hideChrome) {{
      try {{ if (!delete win.chrome) win.chrome = undefined; }} catch (_) {{ try {{ win.chrome = undefined; }} catch (_) {{}} }}
    }}
    if (win.HTMLIFrameElement && win.HTMLIFrameElement.prototype) {{
      const cdDesc = Object.getOwnPropertyDescriptor(win.HTMLIFrameElement.prototype, 'contentDocument');
      const origCd = cdDesc && typeof cdDesc.get === 'function' ? cdDesc.get : null;
      const cwDesc = Object.getOwnPropertyDescriptor(win.HTMLIFrameElement.prototype, 'contentWindow');
      if (cwDesc && typeof cwDesc.get === 'function' && !cloaked.has(cwDesc.get)) {{
        const cwTrap = (t, thisArg, a) => {{
          let cw;
          try {{ cw = Reflect.apply(t, thisArg, a); }} catch (e) {{ throw elide(e, cwTrap); }}
          try {{
            if (cw && origCd) {{
              const cd = Reflect.apply(origCd, thisArg, []);
              if (cd && cd.defaultView === cw) patchWin(cw);
            }}
          }} catch (_) {{}}
          return cw;
        }};
        const pcw = new Proxy(cwDesc.get, {{ apply: cwTrap }});
        cloaked.set(pcw, 'function get contentWindow() {{ [native code] }}');
        Object.defineProperty(win.HTMLIFrameElement.prototype, 'contentWindow', {{
          get: pcw, enumerable: cwDesc.enumerable, configurable: true
        }});
      }}
    }}
  }};
  patchWin(window);
}})();"#
    )
}

/// Resizes and repositions the browser window containing `target_id` so it fits
/// cleanly inside the host display's usable work area.
async fn fit_target_window_to_host_screen(
    client: &CdpClient,
    target_id: &str,
    desired_w: u32,
    desired_outer_h: u32,
    is_mobile: bool,
    force_blueprint_fit: bool,
) {
    let Ok(win_info) = client
        .send(
            "Browser.getWindowForTarget",
            json!({ "targetId": target_id }),
        )
        .await
    else {
        return;
    };
    let Some(window_id) = win_info.get("windowId").and_then(|v| v.as_i64()) else {
        return;
    };
    let bounds = win_info.get("bounds");
    let win_state = bounds
        .and_then(|b| b.get("windowState"))
        .and_then(|s| s.as_str())
        .unwrap_or("normal");
    if matches!(win_state, "fullscreen" | "minimized") {
        return;
    }

    let cur_left = bounds
        .and_then(|b| b.get("left"))
        .and_then(|v| v.as_i64())
        .and_then(|v| i32::try_from(v).ok());
    let cur_top = bounds
        .and_then(|b| b.get("top"))
        .and_then(|v| v.as_i64())
        .and_then(|v| i32::try_from(v).ok());
    let cur_w = bounds
        .and_then(|b| b.get("width"))
        .and_then(|v| v.as_u64())
        .and_then(|v| u32::try_from(v).ok());
    let cur_h = bounds
        .and_then(|b| b.get("height"))
        .and_then(|v| v.as_u64())
        .and_then(|v| u32::try_from(v).ok());

    let work = hollow_core::primary_host_work_area();
    let cur_overflows = match (cur_left, cur_top, cur_w, cur_h) {
        (Some(l), Some(t), Some(cw), Some(ch)) => work.overflows(l, t, cw, ch),
        _ => false,
    };

    let mobile_maximized = win_state == "maximized" && is_mobile;
    if !(force_blueprint_fit || cur_overflows || mobile_maximized) {
        return;
    }

    let preferred_origin = cur_left.zip(cur_top);
    let fitted =
        hollow_core::fit_window_to_work_area(desired_w, desired_outer_h, preferred_origin, work);

    if win_state == "maximized" {
        let _ = client
            .send(
                "Browser.setWindowBounds",
                json!({
                    "windowId": window_id,
                    "bounds": { "windowState": "normal" }
                }),
            )
            .await;
    }

    let res = client
        .send(
            "Browser.setWindowBounds",
            json!({
                "windowId": window_id,
                "bounds": {
                    "windowState": "normal",
                    "left": fitted.left,
                    "top": fitted.top,
                    "width": fitted.width,
                    "height": fitted.height,
                }
            }),
        )
        .await;

    if res.is_err() && fitted.width < 500 {
        let fallback =
            hollow_core::fit_window_to_work_area(500, desired_outer_h, preferred_origin, work);
        let _ = client
            .send(
                "Browser.setWindowBounds",
                json!({
                    "windowId": window_id,
                    "bounds": {
                        "windowState": "normal",
                        "left": fallback.left,
                        "top": fallback.top,
                        "width": fallback.width,
                        "height": fallback.height,
                    }
                }),
            )
            .await;
    }
}

/// Ensures every top-level window of an already-running browser on `port` fits
/// cleanly inside the host display's usable work area without disturbing active
/// Emulation overrides or open tabs.
pub async fn fit_browser_windows_to_host_screen(port: u16) {
    let Ok(info) = hollow_cdp::browser_endpoint(port).await else {
        return;
    };
    if info.browser.contains("HeadlessChrome") {
        return;
    }
    let Ok(client) = CdpClient::connect(&info.websocket_url).await else {
        return;
    };
    if let Ok(targets) = client.send("Target.getTargets", json!({})).await {
        if let Some(arr) = targets.get("targetInfos").and_then(|v| v.as_array()) {
            let mut seen_windows = std::collections::HashSet::new();
            let work = hollow_core::primary_host_work_area();
            for item in arr {
                let kind = item
                    .get("type")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let url = item.get("url").and_then(|v| v.as_str()).unwrap_or_default();
                if kind != "page" || is_internal_webui_url(url) {
                    continue;
                }
                let Some(tid) = item.get("targetId").and_then(|v| v.as_str()) else {
                    continue;
                };
                let Ok(win_info) = client
                    .send("Browser.getWindowForTarget", json!({ "targetId": tid }))
                    .await
                else {
                    continue;
                };
                let Some(window_id) = win_info.get("windowId").and_then(|v| v.as_i64()) else {
                    continue;
                };
                if !seen_windows.insert(window_id) {
                    continue;
                }
                let Some(bounds) = win_info.get("bounds") else {
                    continue;
                };
                let win_state = bounds
                    .get("windowState")
                    .and_then(|s| s.as_str())
                    .unwrap_or("normal");
                if matches!(win_state, "fullscreen" | "minimized") {
                    continue;
                }
                let cur_left = bounds
                    .get("left")
                    .and_then(|v| v.as_i64())
                    .and_then(|v| i32::try_from(v).ok());
                let cur_top = bounds
                    .get("top")
                    .and_then(|v| v.as_i64())
                    .and_then(|v| i32::try_from(v).ok());
                let cur_w = bounds
                    .get("width")
                    .and_then(|v| v.as_u64())
                    .and_then(|v| u32::try_from(v).ok());
                let cur_h = bounds
                    .get("height")
                    .and_then(|v| v.as_u64())
                    .and_then(|v| u32::try_from(v).ok());
                if let (Some(l), Some(t), Some(cw), Some(ch)) = (cur_left, cur_top, cur_w, cur_h) {
                    if work.overflows(l, t, cw, ch) {
                        let fitted =
                            hollow_core::fit_window_to_work_area(cw, ch, Some((l, t)), work);
                        let _ = client
                            .send(
                                "Browser.setWindowBounds",
                                json!({
                                    "windowId": window_id,
                                    "bounds": {
                                        "windowState": "normal",
                                        "left": fitted.left,
                                        "top": fitted.top,
                                        "width": fitted.width,
                                        "height": fitted.height,
                                    }
                                }),
                            )
                            .await;
                    }
                }
            }
        }
    }
    client.close().await;
}

/// Maps a user agent string to the corresponding `navigator.platform` value.
///
/// On Windows, Chrome on both 32-bit and 64-bit systems reports `"Win32"` for
/// `navigator.platform` per HTML/Blink specifications. On macOS, it reports
/// `"MacIntel"`. On Linux desktop, it reports `"Linux x86_64"`.
pub fn derive_platform(ua: &str) -> &'static str {
    let lower = ua.to_ascii_lowercase();
    // Mobile OSs first: iOS user agents contain "like Mac OS X", and Android
    // user agents contain "Linux; Android", so checking desktop OSs first would
    // misclassify mobile devices as desktop.
    if lower.contains("iphone") || lower.contains("ipod") {
        "iPhone"
    } else if lower.contains("ipad") {
        "iPad"
    } else if lower.contains("android") {
        "Linux armv8l"
    } else if lower.contains("windows") || lower.contains("win32") || lower.contains("win64") {
        "Win32"
    } else if lower.contains("macintosh") || lower.contains("mac os x") {
        "MacIntel"
    } else if lower.contains("linux") || lower.contains("x11") {
        "Linux x86_64"
    } else {
        ""
    }
}

/// Derives CDP `UserAgentMetadata` for client hints (`Sec-CH-UA-*` and
/// `navigator.userAgentData`).
///
/// Without this, Chromium emits the host machine's client hints, causing
/// fingerprinting sites like AmIUnique to detect a contradiction (e.g.
/// `Sec-CH-UA-Platform: macOS` while `User-Agent` claims Windows).
///
/// Every field a user agent can name is parsed *from the user agent*, because
/// a hardcoded constant is a second identity that can drift from the string it
/// accompanies: a UA claiming `Windows NT 6.1` with client hints saying
/// platformVersion `10.0.0` is a contradiction no different in kind from
/// having no client hints at all. The versions fall back to current-release
/// constants only for a UA too malformed to parse.
pub fn derive_user_agent_metadata(ua: &str) -> Option<serde_json::Value> {
    let lower = ua.to_ascii_lowercase();
    if lower.contains("iphone") || lower.contains("ipad") || lower.contains("ipod") {
        // WebKit on iOS/iPadOS never exposes `navigator.userAgentData` or `Sec-CH-UA*`.
        return None;
    }
    let (platform_name, mobile, architecture, bitness) = if lower.contains("android") {
        ("Android", true, "arm", "64")
    } else if lower.contains("windows") {
        ("Windows", false, "x86", "64")
    } else if lower.contains("macintosh") || lower.contains("mac os x") {
        ("macOS", false, "arm", "64")
    } else if lower.contains("linux") || lower.contains("x11") {
        ("Linux", false, "x86", "64")
    } else {
        return None;
    };

    // The platform version the UA itself claims, falling back to a current
    // release when the UA is too terse to name one.
    let platform_version = match platform_name {
        "Windows" => windows_platform_version(ua).unwrap_or_else(|| "10.0.0".into()),
        "macOS" => macos_platform_version(ua).unwrap_or_else(|| "15.3.0".into()),
        "Android" => android_platform_version(ua).unwrap_or_else(|| "14.0.0".into()),
        _ => String::new(),
    };

    // Android is the one platform where the UA names the device, and
    // `userAgentData.model` is checked against exactly that string.
    let model = if platform_name == "Android" {
        android_model(ua).unwrap_or_default()
    } else {
        String::new()
    };

    let mut brands = Vec::new();
    let mut full_versions = Vec::new();
    let mut full_version: Option<&str> = None;

    // Chromium (`components/embedder_support/user_agent_utils.cc`) derives the
    // GREASE brand name, version, and 3-element permutation deterministically
    // from the browser's major version seed. Matching that exact formula ensures
    // `Sec-CH-UA` headers and `navigator.userAgentData.brands` match real Chrome
    // across every major version (131, 132, 133, 134, etc.).
    if let Some(pos) = ua.find("Edg/") {
        let ver_str = ua[pos + 4..]
            .split_whitespace()
            .next()
            .unwrap_or("131.0.0.0");
        let major = ver_str.split('.').next().unwrap_or("131");
        let (b, fv) = greased_brand_lists("Microsoft Edge", major, ver_str);
        brands = b;
        full_versions = fv;
        full_version = Some(ver_str);
    } else if let Some(pos) = ua.find("Chrome/") {
        let ver_str = ua[pos + 7..]
            .split_whitespace()
            .next()
            .unwrap_or("131.0.0.0");
        let major = ver_str.split('.').next().unwrap_or("131");
        let (b, fv) = greased_brand_lists("Google Chrome", major, ver_str);
        brands = b;
        full_versions = fv;
        full_version = Some(ver_str);
    }

    let mut meta = json!({
        "platform": platform_name,
        "platformVersion": platform_version,
        "architecture": architecture,
        "model": model,
        "mobile": mobile,
        "bitness": bitness,
        "wow64": false,
    });
    if let Some(fv) = full_version {
        meta["fullVersion"] = json!(fv);
    }
    if !brands.is_empty() {
        meta["brands"] = json!(brands);
        meta["fullVersionList"] = json!(full_versions);
    }
    Some(meta)
}

/// Computes Chromium's exact `Sec-CH-UA` and `fullVersionList` brand entries
/// (`components/embedder_support/user_agent_utils.cc`) for a given major version.
fn greased_brand_lists(
    product_brand: &str,
    major: &str,
    full_ver: &str,
) -> (Vec<serde_json::Value>, Vec<serde_json::Value>) {
    const GREASED_CHARS: [&str; 11] = [" ", "(", ":", "-", ".", "/", ")", ";", "=", "?", "_"];
    const GREASED_VERSIONS: [&str; 3] = ["8", "99", "24"];
    const ORDERS: [[usize; 3]; 6] = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];

    let seed = major.parse::<usize>().unwrap_or(131);
    let c1 = GREASED_CHARS[seed % GREASED_CHARS.len()];
    let c2 = GREASED_CHARS[(seed + 1) % GREASED_CHARS.len()];
    let grease_ver = GREASED_VERSIONS[seed % GREASED_VERSIONS.len()];
    let grease_brand = format!("Not{c1}A{c2}Brand");
    let grease_full = format!("{grease_ver}.0.0.0");

    let base_brands = [
        json!({ "brand": grease_brand, "version": grease_ver }),
        json!({ "brand": "Chromium", "version": major }),
        json!({ "brand": product_brand, "version": major }),
    ];
    let base_full = [
        json!({ "brand": grease_brand, "version": grease_full }),
        json!({ "brand": "Chromium", "version": full_ver }),
        json!({ "brand": product_brand, "version": full_ver }),
    ];

    let order = ORDERS[seed % ORDERS.len()];
    let brands = order.iter().map(|&idx| base_brands[idx].clone()).collect();
    let full = order.iter().map(|&idx| base_full[idx].clone()).collect();
    (brands, full)
}

/// `Windows NT 10.0` → `10.0.0`.
///
/// Chrome reports the NT version as the client-hint platform version, so a UA
/// claiming an older NT release must not be paired with the current one.
fn windows_platform_version(ua: &str) -> Option<String> {
    let rest = ua.split("Windows NT ").nth(1)?;
    let ver = rest.split([' ', ';', ')']).next()?;
    if ver.is_empty() {
        return None;
    }
    Some(pad_version(ver))
}

/// `Mac OS X 10_15_7` (Chrome's frozen desktop UA token) → `15.3.0`;
/// explicit non-frozen versions like `14_5` → `14.5.0` or `10_14_6` → `10.14.6`.
fn macos_platform_version(ua: &str) -> Option<String> {
    let rest = ua.split("Mac OS X ").nth(1)?;
    let ver = rest.split([' ', ';', ')']).next()?;
    if ver.is_empty() {
        return None;
    }
    let dotted = ver.replace('_', ".");
    if dotted == "10.15.7" {
        return Some("15.3.0".into());
    }
    if dotted.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        Some(pad_version(&dotted))
    } else {
        None
    }
}

/// `iPhone OS 18_3` or `CPU OS 18_3` (iPad) → `18.3.0`.
#[allow(dead_code)]
fn ios_platform_version(ua: &str) -> Option<String> {
    let rest = ua
        .split("iPhone OS ")
        .nth(1)
        .or_else(|| ua.split("CPU OS ").nth(1))?;
    let ver = rest.split([' ', ';', ')']).next()?;
    let dotted = ver.replace('_', ".");
    if dotted.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        Some(pad_version(&dotted))
    } else {
        None
    }
}

/// `Android 15` → `15.0.0`.
fn android_platform_version(ua: &str) -> Option<String> {
    let rest = ua.split("Android ").nth(1)?;
    let ver = rest.split([' ', ';', ')']).next()?;
    if ver.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        Some(pad_version(ver))
    } else {
        None
    }
}

/// The device named in `(Linux; Android 15; Pixel 9)`, which is what
/// `userAgentData.model` must repeat.
///
/// Matches on `Android` alone rather than the full `(Linux; Android` prefix
/// because older UAs carry a carrier field first - `(Linux; U; Android 4.4.2;
/// klte)` - and the device is the last field inside the parentheses either way.
fn android_model(ua: &str) -> Option<String> {
    let start = ua.find("Android")?;
    let after = &ua[start + "Android".len()..];
    let close = after.find(')')?;
    let inside = &after[..close];
    // The version token comes first; the model, when named, is the next
    // `;`-separated field. An unnamed device closes the parentheses right
    // after the version and reports "".
    let model = inside.split(';').nth(1)?.trim().to_string();
    if model.is_empty() {
        None
    } else {
        Some(model)
    }
}

/// Client-hint versions are always three components; a UA that names fewer is
/// padded rather than left to contradict the shape the page expects.
fn pad_version(ver: &str) -> String {
    let mut parts: Vec<&str> = ver.split('.').collect();
    while parts.len() < 3 {
        parts.push("0");
    }
    parts[..3].join(".")
}

/// The locale tag an `Accept-Language` header implies.
///
/// CDP's `setLocaleOverride` wants a single BCP-47 tag, not a weighted list, so
/// the first entry is the whole of the conversion. The full header still
/// reaches the page through `setUserAgentOverride`, so nothing is lost.
fn primary_locale(header: &str) -> &str {
    header
        .split(',')
        .next()
        .unwrap_or(header)
        .split(';')
        .next()
        .unwrap_or(header)
        .trim()
}

/// Strips HTTP `;q=...` quality weights from an `Accept-Language` string before
/// passing it to `Network.setUserAgentOverride`.
///
/// Chromium's `Network.setUserAgentOverride` (`GenerateAcceptLanguageHeader`)
/// expects bare comma-separated BCP-47 tags (e.g. `de-DE,de,en-US`) and
/// synthesizes `;q=0.9`, `;q=0.8` weights itself while exposing the unweighted
/// list on `navigator.languages`. Passing pre-weighted tags causes Chrome to
/// emit duplicate weights (`de;q=0.9;q=0.9`) and leak `;q=0.9` into
/// `navigator.languages`.
fn strip_quality_values(header: &str) -> String {
    let mut tags: Vec<String> = Vec::new();
    for entry in header.split(',') {
        let tag = entry.split(';').next().unwrap_or(entry).trim();
        if tag.is_empty() {
            continue;
        }
        if !tags.iter().any(|t| t.eq_ignore_ascii_case(tag)) {
            tags.push(tag.to_string());
        }
    }
    // Real Chrome never emits a regional language tag (e.g. `en-US` or `de-DE`)
    // without also including its base language (`en` or `de`) in the list.
    // Appending a missing base language prevents 0.00% similarity anomalies
    // such as `de-DE,de;q=0.9,en-US;q=0.8`.
    let mut normalized: Vec<String> = Vec::with_capacity(tags.len() + 2);
    for (idx, tag) in tags.iter().enumerate() {
        normalized.push(tag.clone());
        if let Some((base, _region)) = tag.split_once('-') {
            let base = base.trim();
            if !base.is_empty() {
                let next_is_base = tags
                    .get(idx + 1)
                    .is_some_and(|next| next.eq_ignore_ascii_case(base));
                let already_present = normalized.iter().any(|t| t.eq_ignore_ascii_case(base));
                if !next_is_base && !already_present {
                    normalized.push(base.to_ascii_lowercase());
                }
            }
        }
    }
    normalized.join(",")
}

/// Whether a user-agent string represents a touch-first mobile/tablet device.
fn is_mobile_user_agent(ua: &str) -> bool {
    let lower = ua.to_ascii_lowercase();
    lower.contains("iphone")
        || lower.contains("ipad")
        || lower.contains("ipod")
        || lower.contains("android")
}

/// Parses the major Chromium version token from a `Chrome/NNN...` user-agent string.
fn parse_chrome_major(ua: &str) -> Option<u32> {
    let pos = ua.find("Chrome/")?;
    let rest = &ua[pos + 7..];
    let major = rest.split(['.', ' ', ';', ')']).next()?;
    major.parse::<u32>().ok()
}

/// Maps a user-agent string to a lowercase target OS family token for font and
/// keyboard normalization (`"windows"`, `"macos"`, `"linux"`, `"android"`, `"ios"`).
fn derive_target_os(ua: &str) -> Option<&'static str> {
    let lower = ua.to_ascii_lowercase();
    if lower.contains("iphone") || lower.contains("ipad") || lower.contains("ipod") {
        Some("ios")
    } else if lower.contains("android") {
        Some("android")
    } else if lower.contains("windows") || lower.contains("win32") || lower.contains("win64") {
        Some("windows")
    } else if lower.contains("macintosh") || lower.contains("mac os x") {
        Some("macos")
    } else if lower.contains("linux") || lower.contains("x11") {
        Some("linux")
    } else {
        None
    }
}

fn derive_webgpu_profile(
    webgl_vendor: Option<&str>,
    webgl_renderer: Option<&str>,
    target_os: Option<&str>,
) -> (&'static str, &'static str) {
    let combined = format!(
        "{} {}",
        webgl_vendor.unwrap_or_default(),
        webgl_renderer.unwrap_or_default()
    )
    .to_ascii_lowercase();
    if combined.contains("nvidia") {
        if ["4060", "4070", "4080", "4090"]
            .iter()
            .any(|m| combined.contains(m))
        {
            ("nvidia", "ada")
        } else if ["1650", "1660", "2060", "2070", "2080"]
            .iter()
            .any(|m| combined.contains(m))
        {
            ("nvidia", "turing")
        } else {
            ("nvidia", "ampere")
        }
    } else if combined.contains("amd") || combined.contains("radeon") {
        if combined.contains("vega") {
            ("amd", "gcn-5")
        } else if ["6600", "6650", "6700", "6750", "6800", "6900", "6950"]
            .iter()
            .any(|m| combined.contains(m))
        {
            ("amd", "rdna-2")
        } else {
            ("amd", "rdna-3")
        }
    } else if combined.contains("adreno") || combined.contains("qualcomm") {
        ("qualcomm", "adreno-7xx")
    } else if combined.contains("samsung") || combined.contains("xclipse") {
        ("samsung", "rdna-2")
    } else if combined.contains("mali") || combined.contains("arm") {
        ("arm", "valhall")
    } else if combined.contains("apple") || combined.contains("metal") {
        ("apple", "metal-3")
    } else if combined.contains("intel") || combined.contains("arc") {
        if combined.contains("arc") {
            ("intel", "xe-lpg")
        } else if combined.contains("620") || combined.contains("630") {
            ("intel", "gen-9")
        } else {
            ("intel", "gen-12lp")
        }
    } else {
        match target_os {
            Some("macos" | "ios") => ("apple", "metal-3"),
            Some("android") => ("arm", "valhall"),
            _ => ("intel", "gen-12lp"),
        }
    }
}

/// Shared JavaScript helpers for hardware footprint and native-function cloaking.
fn footprint_config_json(overrides: &PostLaunchOverrides) -> serde_json::Value {
    let raw64 = overrides.noise_seed.unwrap_or(0x9E37_79B9);
    let folded = ((raw64 >> 32) as u32) ^ (raw64 as u32);
    let seed = if folded == 0 { 0x9E37_79B9 } else { folded };
    let touch_points: Option<u32> =
        overrides
            .user_agent
            .as_deref()
            .map(|ua| if is_mobile_user_agent(ua) { 5 } else { 0 });
    let taskbar_inset: u32 = match overrides.user_agent.as_deref() {
        Some(ua) if is_mobile_user_agent(ua) => 0,
        Some(ua)
            if ua.to_ascii_lowercase().contains("macintosh")
                || ua.to_ascii_lowercase().contains("mac os x") =>
        {
            25
        }
        _ => 40,
    };
    let platform: Option<&'static str> = overrides
        .user_agent
        .as_deref()
        .map(derive_platform)
        .filter(|p| !p.is_empty());
    let target_os: Option<&'static str> =
        overrides.user_agent.as_deref().and_then(derive_target_os);
    let chrome_major: Option<u32> = overrides.user_agent.as_deref().and_then(parse_chrome_major);
    let (webgpu_vendor, webgpu_arch) = derive_webgpu_profile(
        overrides.webgl_vendor.as_deref(),
        overrides.webgl_renderer.as_deref(),
        target_os,
    );
    let is_mobile = overrides
        .user_agent
        .as_deref()
        .is_some_and(is_mobile_user_agent);
    let webgl_max_tex: u32 = if is_mobile { 8192 } else { 16384 };
    let conn_rtt: u32 = overrides
        .connection_rtt_ms
        .map(|ms| ms.clamp(25, 450).div_ceil(25) * 25)
        .unwrap_or(50);
    let target_dpr: Option<u32> = match target_os {
        Some("windows" | "linux") => Some(1),
        Some("macos") => Some(2),
        Some("ios" | "android") => Some(3),
        _ => None,
    };
    let ua_metadata = overrides
        .user_agent
        .as_deref()
        .and_then(derive_user_agent_metadata);
    let worker_languages: Option<Vec<String>> = overrides
        .accept_languages
        .as_deref()
        .map(strip_quality_values)
        .filter(|s| !s.is_empty())
        .map(|s| s.split(',').map(str::to_string).collect());
    let worker_language: Option<String> = worker_languages
        .as_ref()
        .and_then(|list| list.first().cloned());
    json!({
        "userAgent": overrides.user_agent,
        "platform": platform,
        "uaMetadata": ua_metadata,
        "timezone": overrides.timezone,
        "language": worker_language,
        "languages": worker_languages,
        "targetOs": target_os,
        "chromeMajor": chrome_major,
        "cores": overrides.hardware_concurrency,
        "memory": overrides.device_memory,
        "touchPoints": touch_points,
        "webglVendor": overrides.webgl_vendor,
        "webglRenderer": overrides.webgl_renderer,
        "webglMaxTextureSize": webgl_max_tex,
        "webgpuVendor": webgpu_vendor,
        "webgpuArch": webgpu_arch,
        "screenWidth": overrides.screen_width,
        "screenHeight": overrides.screen_height,
        "targetDpr": target_dpr,
        "connectionRtt": conn_rtt,
        "taskbarInset": taskbar_inset,
        "canvasNoise": overrides.canvas_noise,
        "audioNoise": overrides.audio_noise,
        "clientRectsNoise": overrides.client_rects_noise,
        "mediaDevicesSpoof": overrides.media_devices_spoof,
        "seed": seed,
    })
}

/// Builds the document-start hardware footprint script for `Page.addScriptToEvaluateOnNewDocument`.
///
/// Forensically hardened:
/// - **Zero own properties or symbols on `Function.prototype.toString` or `window`.**
/// - **`Proxy` + `Reflect.apply` cloaking** so V8 elides wrapper frames from `Error.stack`
///   on `TypeError` probes and `.name`/`.length`/`.prototype` match built-ins.
/// - **Cross-realm `HTMLIFrameElement.prototype.contentWindow` / `contentDocument` bridging**
///   so `iframe.contentWindow.Function.prototype.toString.call(parentFn)` resolves against
///   the shared `WeakMap` and returns `[native code]`.
/// - **Leaves C++ CDP `Navigator` getters (`userAgent`, `appVersion`, `platform`,
///   `hardwareConcurrency`) untouched** whenever C++ `Emulation` already set them.
/// - **Covers all 5 OS font sets, WebGPU (`GPUAdapterInfo`), WebGL parameter depth,
///   `OffscreenCanvas` 2D noise parity, and CSS `matchMedia` device-width alignment.**
pub fn build_footprint_script(overrides: &PostLaunchOverrides) -> Option<String> {
    if !needs_footprint_script(overrides, OverrideMode::Injected) {
        return None;
    }

    let cfg = footprint_config_json(overrides);
    let worker_bootstrap_json = serde_json::to_string(
        &build_worker_footprint_script(overrides).unwrap_or_default(),
    )
    .unwrap_or_else(|_| "\"\"".into());
    Some(format!(
        r#"(() => {{
  const cfg = {cfg};
  const workerBootstrapSrc = {worker_bootstrap_json};
  const cloaked = new WeakMap();
  const patchedRealms = new WeakSet();
  const noisedAudio = new WeakMap();
  const webglCanvases = new WeakSet();

  const elideStack = (err, trapFn) => {{
    try {{
      if (err && typeof Error === 'function' && typeof Error.captureStackTrace === 'function') {{
        Error.captureStackTrace(err, trapFn);
      }}
    }} catch (_) {{}}
    return err;
  }};

  const markNative = (fn, name) => {{
    if (typeof fn === 'function') {{
      cloaked.set(fn, `function ${{name}}() {{ [native code] }}`);
    }}
    return fn;
  }};

  const installToStringBridge = (win) => {{
    if (!win || !win.Function || !win.Function.prototype) return;
    const prevToString = win.Function.prototype.toString;
    if (cloaked.has(prevToString)) return;
    const toStringTrap = (target, thisArg, argArray) => {{
      if (typeof thisArg === 'function' && cloaked.has(thisArg)) {{
        return cloaked.get(thisArg);
      }}
      try {{
        return Reflect.apply(target, thisArg, argArray);
      }} catch (e) {{
        throw elideStack(e, toStringTrap);
      }}
    }};
    const proxiedToString = new Proxy(prevToString, {{ apply: toStringTrap }});
    markNative(proxiedToString, 'toString');
    Object.defineProperty(win.Function.prototype, 'toString', {{
      value: proxiedToString,
      writable: true,
      configurable: true,
      enumerable: false
    }});
  }};

  const defineGetter = (proto, prop, val) => {{
    if (!proto) return;
    const origDesc = Object.getOwnPropertyDescriptor(proto, prop);
    const hasOrigGetter = Boolean(origDesc && typeof origDesc.get === 'function');
    const baseFn = hasOrigGetter
      ? origDesc.get
      : Object.getOwnPropertyDescriptor({{ get [prop]() {{ return val; }} }}, prop).get;
    const getTrap = (target, thisArg, args) => {{
      if (hasOrigGetter) {{
        try {{
          Reflect.apply(target, thisArg, args);
        }} catch (e) {{
          throw elideStack(e, getTrap);
        }}
      }}
      return typeof val === 'function' ? val() : val;
    }};
    const getter = new Proxy(baseFn, {{ apply: getTrap }});
    markNative(getter, `get ${{prop}}`);
    Object.defineProperty(proto, prop, {{
      get: getter,
      enumerable: origDesc ? Boolean(origDesc.enumerable) : true,
      configurable: true
    }});
  }};

  const wrapMethod = (proto, prop, handlerFn) => {{
    if (!proto || typeof proto[prop] !== 'function') return;
    const orig = proto[prop];
    if (cloaked.has(orig)) return;
    const methodTrap = (target, thisArg, args) => {{
      try {{
        return handlerFn(target, thisArg, args);
      }} catch (e) {{
        throw elideStack(e, methodTrap);
      }}
    }};
    const proxied = new Proxy(orig, {{ apply: methodTrap }});
    markNative(proxied, prop);
    Object.defineProperty(proto, prop, {{
      value: proxied,
      writable: true,
      configurable: true,
      enumerable: Object.getOwnPropertyDescriptor(proto, prop)?.enumerable ?? true
    }});
  }};

  const perturbImageDataRegion = (img, rx, ry, cw, ch, rightCol, putPixel) => {{
    if (!cfg.canvasNoise || !img || !img.data || !img.width || !img.height) return img;
    const w = img.width | 0;
    const h = img.height | 0;
    if (w <= 0 || h <= 0) return img;
    const d = img.data;
    const rc = rightCol && rightCol.data && rightCol.height === h ? rightCol.data : null;
    const seed = (cfg.seed >>> 0) || 0x9e3779b9;
    const ox = rx | 0;
    const oy = ry | 0;
    for (let y = 0; y < h; y++) {{
      const gy = oy + y;
      if (gy < 0 || gy >= ch) continue;
      const row = y * w * 4;
      for (let x = 0; x < w; x++) {{
        const gx = ox + x;
        if (gx < 0 || gx + 1 >= cw) continue;
        const i = row + x * 4;
        if (d[i + 3] !== 255) continue;
        let r2, g2, b2, a2;
        if (x + 1 < w) {{
          r2 = d[i + 4]; g2 = d[i + 5]; b2 = d[i + 6]; a2 = d[i + 7];
        }} else if (rc) {{
          const ri = y * 4;
          r2 = rc[ri]; g2 = rc[ri + 1]; b2 = rc[ri + 2]; a2 = rc[ri + 3];
        }} else {{
          continue;
        }}
        const r = d[i], g = d[i + 1], b = d[i + 2];
        const isEdge = (a2 === 255)
          ? (((r >> 1) !== (r2 >> 1)) || ((g >> 1) !== (g2 >> 1)) || ((b >> 1) !== (b2 >> 1)))
          : (a2 > 0 && a2 < 255);
        if (!isEdge) continue;
        let hsh = Math.imul((gx + 1), 0x85ebca6b) ^ Math.imul((gy + 1), 0xc2b2ae35) ^ seed;
        hsh = Math.imul(hsh ^ (hsh >>> 16), 0x7feb352d);
        if ((hsh & 0x1f) === 0) {{
          const nb = (b & 0xfe) | ((hsh >>> 5) & 1);
          if (nb !== b) {{
            d[i + 2] = nb;
            if (putPixel) putPixel(x, y);
          }}
        }}
      }}
    }}
    return img;
  }};

  const US_QWERTY_ENTRIES = [
    ['Backquote', '`'], ['Digit1', '1'], ['Digit2', '2'], ['Digit3', '3'], ['Digit4', '4'],
    ['Digit5', '5'], ['Digit6', '6'], ['Digit7', '7'], ['Digit8', '8'], ['Digit9', '9'],
    ['Digit0', '0'], ['Minus', '-'], ['Equal', '='], ['KeyQ', 'q'], ['KeyW', 'w'],
    ['KeyE', 'e'], ['KeyR', 'r'], ['KeyT', 't'], ['KeyY', 'y'], ['KeyU', 'u'],
    ['KeyI', 'i'], ['KeyO', 'o'], ['KeyP', 'p'], ['BracketLeft', '['], ['BracketRight', ']'],
    ['Backslash', '\\'], ['KeyA', 'a'], ['KeyS', 's'], ['KeyD', 'd'], ['KeyF', 'f'],
    ['KeyG', 'g'], ['KeyH', 'h'], ['KeyJ', 'j'], ['KeyK', 'k'], ['KeyL', 'l'],
    ['Semicolon', ';'], ['Quote', "'"], ['KeyZ', 'z'], ['KeyX', 'x'], ['KeyC', 'c'],
    ['KeyV', 'v'], ['KeyB', 'b'], ['KeyN', 'n'], ['KeyM', 'm'], ['Comma', ','],
    ['Period', '.'], ['Slash', '/']
  ];

  const OS_FONTS = {{
    windows: new Set([
      'arial', 'arial black', 'bahnschrift', 'calibri', 'cambria', 'cambria math',
      'candara', 'comic sans ms', 'consolas', 'constantia', 'corbel', 'courier',
      'courier new', 'ebrima', 'franklin gothic medium', 'gabriola', 'gadugi',
      'georgia', 'helvetica', 'hololens mdl2 assets', 'impact', 'ink free',
      'javanese text', 'leelawadee ui', 'lucida console', 'lucida sans unicode',
      'malgun gothic', 'marlett', 'microsoft himalaya', 'microsoft jhenghei',
      'microsoft new tai lue', 'microsoft phagspa', 'microsoft sans serif',
      'microsoft tai le', 'microsoft yahei', 'microsoft yi baiti', 'mingliu-extb',
      'mongolian baiti', 'ms gothic', 'mv boli', 'myanmar text', 'nirmala ui',
      'palatino linotype', 'segoe mdl2 assets', 'segoe print', 'segoe script',
      'segoe ui', 'segoe ui emoji', 'segoe ui historic', 'segoe ui symbol',
      'simsun', 'sitka', 'sylfaen', 'symbol', 'tahoma', 'times', 'times new roman',
      'trebuchet ms', 'verdana', 'webdings', 'wingdings', 'yu gothic'
    ]),
    macos: new Set([
      'american typewriter', 'andale mono', 'apple braille', 'apple chancery',
      'apple color emoji', 'apple sd gothic neo', 'apple symbols', 'applegothic',
      'applemyungjo', 'arial', 'arial black', 'arial hebrew', 'arial narrow',
      'arial rounded mt bold', 'arial unicode ms', 'avenir', 'avenir next',
      'avenir next condensed', 'ayuthaya', 'baghdad', 'bangla mn', 'bangla sangam mn',
      'baskerville', 'beirut', 'big caslon', 'bodoni 72', 'bodoni 72 oldstyle',
      'bodoni 72 smallcaps', 'bradley hand', 'brush script mt', 'chalkboard',
      'chalkboard se', 'chalkduster', 'charter', 'cochin', 'comic sans ms',
      'copperplate', 'corsiva hebrew', 'courier', 'courier new', 'damascus',
      'decotype naskh', 'devanagari mn', 'devanagari sangam mn', 'didot',
      'din alternate', 'din condensed', 'euphemia ucas', 'farah', 'futura',
      'galvji', 'geeza pro', 'geneva', 'georgia', 'gill sans', 'gujarati mn',
      'gujarati sangam mn', 'gurmukhi mn', 'gurmukhi mt', 'gurmukhi sangam mn',
      'heiti sc', 'heiti tc', 'helvetica', 'helvetica neue', 'herculanum',
      'hiragino maru gothic pro', 'hiragino mincho pro', 'hiragino sans',
      'hoefler text', 'impact', 'inai mathi', 'kailasa', 'kannada mn',
      'kannada sangam mn', 'kefa', 'khmer mn', 'khmer sangam mn', 'kohinoor bangla',
      'kohinoor devanagari', 'kohinoor gujarati', 'kohinoor telugu', 'kokonor',
      'krungthep', 'kufistandardgk', 'lao mn', 'lao sangam mn', 'lucida grande',
      'luminari', 'malayalam mn', 'malayalam sangam mn', 'marker felt', 'menlo',
      'microsoft sans serif', 'mishafi', 'monaco', 'mshtakan', 'mukta mahee',
      'muna', 'myanmar mn', 'myanmar sangam mn', 'nadeem', 'new peninim mt',
      'noteworthy', 'noto nastaliq urdu', 'noto sans kannada', 'noto sans myanmar',
      'noto sans oriya', 'optima', 'oriya mn', 'oriya sangam mn', 'palatino',
      'papyrus', 'party let', 'phosphate', 'pingfang hk', 'pingfang sc',
      'pingfang tc', 'plantagenet cherokee', 'pt mono', 'pt sans', 'pt serif',
      'raanana', 'rockwell', 'sana', 'sathu', 'savoye let', 'sf mono', 'sf pro',
      'shree devanagari 714', 'signpainter', 'silom', 'sinhala mn',
      'sinhala sangam mn', 'skia', 'snell roundhand', 'songti sc', 'songti tc',
      'stsong', 'sukhumvit set', 'symbol', 'tahoma', 'tamil mn', 'tamil sangam mn',
      'telugu mn', 'telugu sangam mn', 'thonburi', 'times', 'times new roman',
      'trattatello', 'trebuchet ms', 'verdana', 'webdings', 'wingdings',
      'wingdings 2', 'wingdings 3', 'zapf dingbats', 'zapfino'
    ]),
    linux: new Set([
      'arial', 'cantarell', 'comic sans ms', 'courier', 'courier new',
      'dejavu math tex gyre', 'dejavu sans', 'dejavu sans mono', 'dejavu serif',
      'droid sans fallback', 'freesans', 'freeserif', 'freemono', 'georgia',
      'impact', 'liberation mono', 'liberation sans', 'liberation sans narrow',
      'liberation serif', 'nimbus mono ps', 'nimbus roman', 'nimbus sans',
      'noto color emoji', 'noto mono', 'noto sans', 'noto sans cjk jp',
      'noto serif', 'times new roman', 'trebuchet ms', 'ubuntu', 'ubuntu condensed',
      'ubuntu mono', 'urw bookman', 'urw gothic', 'verdana'
    ]),
    android: new Set([
      'carrois gothic sc', 'coming soon', 'courier', 'cutive mono',
      'dancing script', 'droid sans', 'droid sans mono', 'droid serif',
      'noto color emoji', 'noto sans', 'noto serif', 'roboto', 'sans-serif-black',
      'sans-serif-condensed', 'sans-serif-light', 'sans-serif-medium',
      'sans-serif-smallcaps', 'sans-serif-thin', 'serif-monospace'
    ]),
    ios: new Set([
      'academy engraved let', 'american typewriter', 'apple color emoji',
      'apple sd gothic neo', 'arial', 'arial hebrew', 'arial rounded mt bold',
      'avenir', 'avenir next', 'avenir next condensed', 'baskerville',
      'bodoni 72', 'bradley hand', 'chalkboard se', 'chalkduster', 'charter',
      'cochin', 'copperplate', 'courier', 'courier new', 'damascus',
      'devanagari sangam mn', 'didot', 'euphemia ucas', 'futura', 'geeza pro',
      'georgia', 'gill sans', 'helvetica', 'helvetica neue', 'hiragino maru gothic pro',
      'hiragino mincho pro', 'hiragino sans', 'hoefler text', 'kailasa', 'kefa',
      'kohinoor bangla', 'kohinoor devanagari', 'marker felt', 'menlo',
      'noteworthy', 'optima', 'palatino', 'papyrus', 'party let', 'pingfang hk',
      'pingfang sc', 'pingfang tc', 'savoye let', 'sf pro', 'snell roundhand',
      'symbol', 'thonburi', 'times new roman', 'trebuchet ms', 'verdana', 'zapf dingbats', 'zapfino'
    ])
  }};
  const GENERIC_FONTS = new Set([
    'serif', 'sans-serif', 'monospace', 'cursive', 'fantasy', 'system-ui',
    'ui-serif', 'ui-sans-serif', 'ui-monospace', 'ui-rounded', 'emoji', 'math', 'fangsong'
  ]);
  const fontHash = (name) => {{
    let h = 2166136261 >>> 0;
    for (let i = 0; i < name.length; i++) {{
      h ^= name.charCodeAt(i);
      h = Math.imul(h, 16777619) >>> 0;
    }}
    return h;
  }};

  const patchRealm = (win) => {{
    if (!win || typeof win !== 'object' || patchedRealms.has(win)) return;
    patchedRealms.add(win);
    installToStringBridge(win);

    // Bridge same-origin iframes synchronously on contentWindow / contentDocument access
    // without touching cross-origin WindowProxy properties (HTML spec guarantees
    // `contentDocument` returns `null` with zero SecurityError on cross-origin iframes).
    if (win.HTMLIFrameElement && win.HTMLIFrameElement.prototype) {{
      const cdDesc = Object.getOwnPropertyDescriptor(win.HTMLIFrameElement.prototype, 'contentDocument');
      const origCdGet = (cdDesc && typeof cdDesc.get === 'function') ? cdDesc.get : null;
      const cwDesc = Object.getOwnPropertyDescriptor(win.HTMLIFrameElement.prototype, 'contentWindow');
      if (cwDesc && typeof cwDesc.get === 'function' && !cloaked.has(cwDesc.get)) {{
        const origCwGet = cwDesc.get;
        const cwTrap = (target, thisArg, args) => {{
          let cw;
          try {{
            cw = Reflect.apply(target, thisArg, args);
          }} catch (e) {{
            throw elideStack(e, cwTrap);
          }}
          try {{
            if (cw && origCdGet) {{
              const cd = Reflect.apply(origCdGet, thisArg, []);
              if (cd && cd.defaultView === cw) patchRealm(cw);
            }}
          }} catch (_) {{}}
          return cw;
        }};
        const proxiedCwGet = new Proxy(origCwGet, {{ apply: cwTrap }});
        markNative(proxiedCwGet, 'get contentWindow');
        Object.defineProperty(win.HTMLIFrameElement.prototype, 'contentWindow', {{
          get: proxiedCwGet,
          enumerable: cwDesc.enumerable,
          configurable: true
        }});
      }}
      if (origCdGet && !cloaked.has(origCdGet)) {{
        const cdTrap = (target, thisArg, args) => {{
          let cd;
          try {{
            cd = Reflect.apply(target, thisArg, args);
          }} catch (e) {{
            throw elideStack(e, cdTrap);
          }}
          try {{ if (cd && cd.defaultView) patchRealm(cd.defaultView); }} catch (_) {{}}
          return cd;
        }};
        const proxiedCdGet = new Proxy(origCdGet, {{ apply: cdTrap }});
        markNative(proxiedCdGet, 'get contentDocument');
        Object.defineProperty(win.HTMLIFrameElement.prototype, 'contentDocument', {{
          get: proxiedCdGet,
          enumerable: cdDesc.enumerable,
          configurable: true
        }});
      }}
    }}

    if (win.Navigator && win.Navigator.prototype) {{
      if (cfg.userAgent != null) {{
        defineGetter(win.Navigator.prototype, 'userAgent', cfg.userAgent);
        const appVer = cfg.userAgent.startsWith('Mozilla/') ? cfg.userAgent.slice(8) : cfg.userAgent;
        defineGetter(win.Navigator.prototype, 'appVersion', appVer);
      }}
      if (cfg.platform != null) {{
        defineGetter(win.Navigator.prototype, 'platform', cfg.platform);
      }}
      if (cfg.targetOs === 'ios') {{
        try {{ delete win.Navigator.prototype.userAgentData; }} catch (_) {{}}
        defineGetter(win.Navigator.prototype, 'vendor', 'Apple Computer, Inc.');
        if (!cfg.userAgent || (cfg.userAgent.indexOf('CriOS') === -1 && cfg.userAgent.indexOf('Chrome/') === -1)) {{
          try {{ if (!delete win.chrome) win.chrome = undefined; }} catch (_) {{ try {{ win.chrome = undefined; }} catch (_) {{}} }}
        }}
      }} else if (cfg.uaMetadata != null && win.isSecureContext !== false && (!win.navigator || !win.navigator.userAgentData || win.navigator.userAgentData.platform !== cfg.uaMetadata.platform || win.navigator.userAgentData.mobile !== Boolean(cfg.uaMetadata.mobile))) {{
        const meta = cfg.uaMetadata;
        const uaDataProto = (win.NavigatorUAData && win.NavigatorUAData.prototype) ? win.NavigatorUAData.prototype : win.Object.prototype;
        const uaProto = win.Object.create(uaDataProto);
        const brandsCopy = () => (meta.brands || []).map((b) => ({{ brand: b.brand, version: b.version }}));
        defineGetter(uaProto, 'brands', brandsCopy);
        defineGetter(uaProto, 'mobile', Boolean(meta.mobile));
        defineGetter(uaProto, 'platform', String(meta.platform || ''));
        const toJsonBase = ({{ toJSON() {{}} }}).toJSON;
        const toJsonFn = new Proxy(toJsonBase, {{
          apply() {{ return {{ brands: brandsCopy(), mobile: Boolean(meta.mobile), platform: String(meta.platform || '') }}; }}
        }});
        markNative(toJsonFn, 'toJSON');
        const heBase = ({{ getHighEntropyValues() {{}} }}).getHighEntropyValues;
        const highEntropyFn = new Proxy(heBase, {{
          apply(_t, _s, args) {{
            const hints = Array.isArray(args[0]) ? args[0] : [];
            const out = {{ brands: brandsCopy(), mobile: Boolean(meta.mobile), platform: String(meta.platform || '') }};
            for (const h of hints) {{
              if (h === 'architecture') out.architecture = String(meta.architecture || '');
              else if (h === 'bitness') out.bitness = String(meta.bitness || '');
              else if (h === 'model') out.model = String(meta.model || '');
              else if (h === 'platformVersion') out.platformVersion = String(meta.platformVersion || '');
              else if (h === 'uaFullVersion') out.uaFullVersion = String(meta.fullVersion || '');
              else if (h === 'fullVersionList') out.fullVersionList = (meta.fullVersionList || []).map((b) => ({{ brand: b.brand, version: b.version }}));
              else if (h === 'wow64') out.wow64 = false;
              else if (h === 'formFactors') out.formFactors = meta.mobile ? ['Mobile'] : ['Desktop'];
            }}
            return win.Promise.resolve(out);
          }}
        }});
        markNative(highEntropyFn, 'getHighEntropyValues');
        win.Object.defineProperty(uaProto, 'toJSON', {{ value: toJsonFn, writable: true, enumerable: true, configurable: true }});
        win.Object.defineProperty(uaProto, 'getHighEntropyValues', {{ value: highEntropyFn, writable: true, enumerable: true, configurable: true }});
        const uaData = win.Object.create(uaProto);
        defineGetter(win.Navigator.prototype, 'userAgentData', uaData);
      }}
      if ((cfg.targetOs === 'android' || cfg.targetOs === 'ios') && win.navigator && win.navigator.pdfViewerEnabled !== false) {{
        defineGetter(win.Navigator.prototype, 'pdfViewerEnabled', false);
        const mkEmptyArrayLike = (Ctor, hasRefresh) => {{
          const baseProto = (Ctor && Ctor.prototype) ? Ctor.prototype : win.Object.prototype;
          const p = win.Object.create(baseProto);
          defineGetter(p, 'length', 0);
          const itemFn = markNative(new Proxy(({{ item() {{}} }}).item, {{ apply() {{ return null; }} }}), 'item');
          const namedFn = markNative(new Proxy(({{ namedItem() {{}} }}).namedItem, {{ apply() {{ return null; }} }}), 'namedItem');
          win.Object.defineProperty(p, 'item', {{ value: itemFn, writable: true, enumerable: true, configurable: true }});
          win.Object.defineProperty(p, 'namedItem', {{ value: namedFn, writable: true, enumerable: true, configurable: true }});
          if (hasRefresh) {{
            const refFn = markNative(new Proxy(({{ refresh() {{}} }}).refresh, {{ apply() {{}} }}), 'refresh');
            win.Object.defineProperty(p, 'refresh', {{ value: refFn, writable: true, enumerable: true, configurable: true }});
          }}
          const symIter = (win.Symbol && win.Symbol.iterator) || (typeof Symbol !== 'undefined' && Symbol.iterator);
          if (symIter && win.Array && win.Array.prototype && win.Array.prototype[symIter]) {{
            const iterFn = markNative(new Proxy(win.Array.prototype[symIter], {{ apply() {{ return [][symIter](); }} }}), 'values');
            win.Object.defineProperty(p, symIter, {{ value: iterFn, writable: true, enumerable: false, configurable: true }});
          }}
          return win.Object.create(p);
        }};
        defineGetter(win.Navigator.prototype, 'plugins', mkEmptyArrayLike(win.PluginArray, true));
        defineGetter(win.Navigator.prototype, 'mimeTypes', mkEmptyArrayLike(win.MimeTypeArray, false));
      }}
      if (cfg.cores != null) {{
        defineGetter(win.Navigator.prototype, 'hardwareConcurrency', cfg.cores);
      }}
      if (cfg.memory != null && win.isSecureContext !== false) {{
        defineGetter(win.Navigator.prototype, 'deviceMemory', cfg.memory);
      }}
      if (cfg.touchPoints != null) {{
        defineGetter(win.Navigator.prototype, 'maxTouchPoints', cfg.touchPoints);
      }}
      if (cfg.chromeMajor != null && cfg.chromeMajor < 150) {{
        try {{
          if (win === window) delete Navigator.prototype.cpuPerformance;
          else delete win.Navigator.prototype.cpuPerformance;
        }} catch (_) {{}}
      }}
      if (cfg.chromeMajor != null && cfg.chromeMajor < 132) {{
        try {{ delete win.Navigator.prototype.devicePosture; }} catch (_) {{}}
      }}
    }}

    if (cfg.timezone && win.Intl && win.Intl.DateTimeFormat && win.Intl.DateTimeFormat.prototype) {{
      let curTz = null;
      try {{ curTz = new win.Intl.DateTimeFormat().resolvedOptions().timeZone; }} catch (_) {{}}
      if (curTz && curTz !== cfg.timezone) {{
        const OrigDTF = win.Intl.DateTimeFormat;
        const withDefaultTz = (opts) => {{
          if (opts === undefined) return {{ timeZone: cfg.timezone }};
          if (opts && typeof opts === 'object' && opts.timeZone === undefined) {{
            return win.Object.assign({{}}, opts, {{ timeZone: cfg.timezone }});
          }}
          return opts;
        }};
        const dtfApply = (t, s, a) => {{
          try {{ return Reflect.apply(t, s, [a[0], withDefaultTz(a[1])]); }}
          catch (e) {{ throw elideStack(e, dtfApply); }}
        }};
        const dtfConstruct = (t, a, nt) => {{
          try {{ return Reflect.construct(t, [a[0], withDefaultTz(a[1])], nt); }}
          catch (e) {{ throw elideStack(e, dtfConstruct); }}
        }};
        const ProxiedDTF = new Proxy(OrigDTF, {{ apply: dtfApply, construct: dtfConstruct }});
        markNative(ProxiedDTF, 'DateTimeFormat');
        win.Object.defineProperty(win.Intl, 'DateTimeFormat', {{
          value: ProxiedDTF, writable: true, configurable: true, enumerable: false
        }});
        if (win.Date && win.Date.prototype) {{
          const OrigDate = win.Date;
          const origGetTime = OrigDate.prototype.getTime;
          let partsFmt = null;
          try {{
            partsFmt = new OrigDTF('en-US', {{
              timeZone: cfg.timezone, hourCycle: 'h23',
              year: 'numeric', month: '2-digit', day: '2-digit',
              hour: '2-digit', minute: '2-digit', second: '2-digit',
              timeZoneName: 'long'
            }});
          }} catch (_) {{}}
          if (partsFmt) {{
            const DAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
            const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
            const pad2 = (n) => String(n).padStart(2, '0');
            const resolveWall = (thisArg) => {{
              const ms = Reflect.apply(origGetTime, thisArg, []);
              if (Number.isNaN(ms)) return null;
              const parts = partsFmt.formatToParts(ms);
              let y = 0, mo = 0, d = 0, h = 0, mi = 0, s = 0, tzName = cfg.timezone;
              for (let i = 0; i < parts.length; i++) {{
                const p = parts[i];
                if (p.type === 'year') y = +p.value;
                else if (p.type === 'month') mo = +p.value;
                else if (p.type === 'day') d = +p.value;
                else if (p.type === 'hour') h = (+p.value) % 24;
                else if (p.type === 'minute') mi = +p.value;
                else if (p.type === 'second') s = +p.value;
                else if (p.type === 'timeZoneName') tzName = p.value;
              }}
              const subMs = ((ms % 1000) + 1000) % 1000;
              const wallMs = OrigDate.UTC(y, mo - 1, d, h, mi, s, subMs);
              const offsetMin = Math.round((ms - wallMs) / 60000);
              const shifted = new OrigDate(wallMs);
              const sign = offsetMin <= 0 ? '+' : '-';
              const abs = Math.abs(offsetMin);
              const gmt = `GMT${{sign}}${{pad2(Math.floor(abs / 60))}}${{pad2(abs % 60)}} (${{tzName}})`;
              const datePart = `${{DAYS[shifted.getUTCDay()]}} ${{MONTHS[shifted.getUTCMonth()]}} ${{pad2(d)}} ${{String(y).padStart(4, '0')}}`;
              const timePart = `${{pad2(h)}}:${{pad2(mi)}}:${{pad2(s)}} ${{gmt}}`;
              return {{ offsetMin, shifted, datePart, timePart }};
            }};
            wrapMethod(OrigDate.prototype, 'getTimezoneOffset', (_t, thisArg) => {{
              const w = resolveWall(thisArg);
              return w ? w.offsetMin : NaN;
            }});
            wrapMethod(OrigDate.prototype, 'toString', (_t, thisArg) => {{
              const w = resolveWall(thisArg);
              return w ? `${{w.datePart}} ${{w.timePart}}` : 'Invalid Date';
            }});
            wrapMethod(OrigDate.prototype, 'toDateString', (_t, thisArg) => {{
              const w = resolveWall(thisArg);
              return w ? w.datePart : 'Invalid Date';
            }});
            wrapMethod(OrigDate.prototype, 'toTimeString', (_t, thisArg) => {{
              const w = resolveWall(thisArg);
              return w ? w.timePart : 'Invalid Date';
            }});
            for (const [localFn, utcFn] of [
              ['getFullYear', 'getUTCFullYear'], ['getMonth', 'getUTCMonth'],
              ['getDate', 'getUTCDate'], ['getDay', 'getUTCDay'],
              ['getHours', 'getUTCHours'], ['getMinutes', 'getUTCMinutes'], ['getSeconds', 'getUTCSeconds']
            ]) {{
              wrapMethod(OrigDate.prototype, localFn, (_t, thisArg) => {{
                const w = resolveWall(thisArg);
                return w ? w.shifted[utcFn]() : NaN;
              }});
            }}
            for (const locFn of ['toLocaleString', 'toLocaleDateString', 'toLocaleTimeString']) {{
              wrapMethod(OrigDate.prototype, locFn, (target, thisArg, args) => {{
                return Reflect.apply(target, thisArg, [args[0], withDefaultTz(args[1])]);
              }});
            }}
          }}
        }}
      }}
    }}

    if (win.Keyboard && win.Keyboard.prototype && typeof win.Keyboard.prototype.getLayoutMap === 'function') {{
      wrapMethod(win.Keyboard.prototype, 'getLayoutMap', () => {{
        const backing = new Map(US_QWERTY_ENTRIES);
        const proto = (win.KeyboardLayoutMap && win.KeyboardLayoutMap.prototype) ? win.KeyboardLayoutMap.prototype : win.Object.prototype;
        const view = win.Object.create(proto);
        defineGetter(view, 'size', backing.size);
        let entriesFn = null;
        for (const m of ['get', 'has', 'keys', 'values', 'entries', 'forEach']) {{
          const fn = new Proxy(Map.prototype[m], {{
            apply(t, _self, a) {{
              if (m === 'forEach' && typeof a[0] === 'function') {{
                const cb = a[0];
                const cbThis = a[1];
                return backing.forEach((v, k) => Reflect.apply(cb, cbThis, [v, k, view]));
              }}
              return Reflect.apply(t, backing, a);
            }}
          }});
          markNative(fn, m);
          if (m === 'entries') entriesFn = fn;
          win.Object.defineProperty(view, m, {{ value: fn, writable: true, enumerable: false, configurable: true }});
        }}
        const symIter = (win.Symbol && win.Symbol.iterator) || (typeof Symbol !== 'undefined' && Symbol.iterator);
        if (symIter && entriesFn) {{
          win.Object.defineProperty(view, symIter, {{ value: entriesFn, writable: true, enumerable: false, configurable: true }});
        }}
        return win.Promise.resolve(view);
      }});
    }}

    const allowFonts = cfg.targetOs && OS_FONTS[cfg.targetOs];
    let inFontMeasure = false;
    const parseElementFontProbe = (el) => {{
      if (!allowFonts || !el || !el.style || el.childElementCount !== 0) return null;
      // Never mutate inline styles inside Shadow DOM widgets or interactive controls.
      if (typeof el.getRootNode === 'function' && el.getRootNode() !== win.document) return null;
      const tag = el.tagName;
      if (tag === 'INPUT' || tag === 'BUTTON' || tag === 'IFRAME' || tag === 'TEXTAREA' || tag === 'SELECT' || tag === 'LABEL' || tag === 'CANVAS') return null;
      const ff = el.style.fontFamily;
      if (!ff || ff.indexOf(',') === -1) return null;
      const parts = ff.split(',');
      if (parts.length !== 2) return null;
      const fallback = parts[1].trim().replace(/^['"]|['"]$/g, '').trim().toLowerCase();
      if (!GENERIC_FONTS.has(fallback)) return null;
      const candidate = parts[0].trim().replace(/^['"]|['"]$/g, '').trim().toLowerCase();
      if (!candidate || GENERIC_FONTS.has(candidate)) return null;
      return {{ ff, candidate, fallback }};
    }};
    const parseCssFontString = (fontStr) => {{
      if (!allowFonts || typeof fontStr !== 'string' || fontStr.indexOf(',') === -1) return null;
      const commaIdx = fontStr.lastIndexOf(',');
      if (commaIdx <= 0) return null;
      const fallback = fontStr.slice(commaIdx + 1).trim().replace(/^['"]|['"]$/g, '').trim().toLowerCase();
      if (!GENERIC_FONTS.has(fallback)) return null;
      const left = fontStr.slice(0, commaIdx);
      const m = left.match(/^(.*?\b\d+(?:\.\d+)?(?:px|pt|pc|em|rem|ex|ch|vw|vh|vmin|vmax|cm|mm|in|%)(?:\s*\/\s*[^\s]+)?\s+)(.+)$/i);
      if (!m) return null;
      const prefix = m[1];
      const famPart = m[2].trim();
      if (famPart.indexOf(',') !== -1) return null;
      const candidate = famPart.replace(/^['"]|['"]$/g, '').trim().toLowerCase();
      if (!candidate || GENERIC_FONTS.has(candidate)) return null;
      return {{ orig: fontStr, prefix, candidate, fallback }};
    }};
    const isLoadedWebFont = (candidate) => {{
      try {{
        if (win.document && win.document.fonts) {{
          for (const face of win.document.fonts) {{
            if (face && face.status === 'loaded') {{
              const fam = String(face.family || '').replace(/^['"]|['"]$/g, '').trim().toLowerCase();
              if (fam === candidate) return true;
            }}
          }}
        }}
      }} catch (_) {{}}
      return false;
    }};
    if (allowFonts) {{
      const patchDimPair = (proto, widthProp, heightProp) => {{
        if (!proto) return;
        const wDesc = Object.getOwnPropertyDescriptor(proto, widthProp);
        const hDesc = Object.getOwnPropertyDescriptor(proto, heightProp);
        if (!wDesc || typeof wDesc.get !== 'function' || !hDesc || typeof hDesc.get !== 'function' || cloaked.has(wDesc.get)) return;
        const origW = wDesc.get;
        const origH = hDesc.get;
        const measureDim = (el, origGetter, isWidth) => {{
          if (inFontMeasure) return origGetter.call(el);
          const probe = parseElementFontProbe(el);
          if (!probe || isLoadedWebFont(probe.candidate)) return origGetter.call(el);
          inFontMeasure = true;
          try {{
            if (!allowFonts.has(probe.candidate)) {{
              el.style.fontFamily = probe.fallback;
              const base = origGetter.call(el);
              el.style.fontFamily = probe.ff;
              return base;
            }}
            const actual = origGetter.call(el);
            if (cfg.targetOs !== 'macos' && isWidth) {{
              el.style.fontFamily = probe.fallback;
              const baseW = origW.call(el);
              const baseH = origH.call(el);
              el.style.fontFamily = probe.ff;
              const actualH = origH.call(el);
              if (actual === baseW && actualH === baseH && actual > 0) {{
                return actual + 1 + (fontHash(probe.candidate) % 5);
              }}
            }}
            return actual;
          }} finally {{
            inFontMeasure = false;
          }}
        }};
        const gw = new Proxy(origW, {{ apply(_t, thisArg) {{ return measureDim(thisArg, origW, true); }} }});
        const gh = new Proxy(origH, {{ apply(_t, thisArg) {{ return measureDim(thisArg, origH, false); }} }});
        markNative(gw, `get ${{widthProp}}`);
        markNative(gh, `get ${{heightProp}}`);
        Object.defineProperty(proto, widthProp, {{ get: gw, enumerable: wDesc.enumerable, configurable: true }});
        Object.defineProperty(proto, heightProp, {{ get: gh, enumerable: hDesc.enumerable, configurable: true }});
      }};
      if (win.HTMLElement && win.HTMLElement.prototype) {{
        patchDimPair(win.HTMLElement.prototype, 'offsetWidth', 'offsetHeight');
      }}
      if (win.Element && win.Element.prototype) {{
        patchDimPair(win.Element.prototype, 'scrollWidth', 'scrollHeight');
        patchDimPair(win.Element.prototype, 'clientWidth', 'clientHeight');
      }}
      const patchMeasureText = (proto) => {{
        if (!proto || typeof proto.measureText !== 'function') return;
        wrapMethod(proto, 'measureText', (target, thisArg, args) => {{
          if (inFontMeasure || !thisArg) return Reflect.apply(target, thisArg, args);
          const probe = parseCssFontString(thisArg.font);
          if (!probe || isLoadedWebFont(probe.candidate)) return Reflect.apply(target, thisArg, args);
          inFontMeasure = true;
          const savedFont = thisArg.font;
          try {{
            if (!allowFonts.has(probe.candidate)) {{
              thisArg.font = probe.prefix + probe.fallback;
              return Reflect.apply(target, thisArg, args);
            }}
            const actual = Reflect.apply(target, thisArg, args);
            if (cfg.targetOs !== 'macos' && actual && actual.width > 0) {{
              thisArg.font = probe.prefix + probe.fallback;
              const base = Reflect.apply(target, thisArg, args);
              if (base && actual.width === base.width) {{
                const synthW = actual.width + 1 + ((fontHash(probe.candidate) % 40) / 10);
                const tmProto = (win.TextMetrics && win.TextMetrics.prototype) ? win.TextMetrics.prototype : win.Object.prototype;
                const view = win.Object.create(tmProto);
                for (const k of [
                  'actualBoundingBoxLeft', 'actualBoundingBoxRight',
                  'actualBoundingBoxAscent', 'actualBoundingBoxDescent',
                  'fontBoundingBoxAscent', 'fontBoundingBoxDescent',
                  'emHeightAscent', 'emHeightDescent',
                  'hangingBaseline', 'alphabeticBaseline', 'ideographicBaseline'
                ]) {{
                  if (k in actual) defineGetter(view, k, k === 'actualBoundingBoxRight' ? synthW : actual[k]);
                }}
                defineGetter(view, 'width', synthW);
                return view;
              }}
            }}
            return actual;
          }} finally {{
            try {{ thisArg.font = savedFont; }} catch (_) {{}}
            inFontMeasure = false;
          }}
        }});
      }};
      if (win.CanvasRenderingContext2D) patchMeasureText(win.CanvasRenderingContext2D.prototype);
      if (win.OffscreenCanvasRenderingContext2D) patchMeasureText(win.OffscreenCanvasRenderingContext2D.prototype);
      const ffsProto = (win.FontFaceSet && win.FontFaceSet.prototype)
        ? win.FontFaceSet.prototype
        : (win.document && win.document.fonts ? Object.getPrototypeOf(win.document.fonts) : null);
      if (ffsProto && typeof ffsProto.check === 'function') {{
        wrapMethod(ffsProto, 'check', (target, thisArg, args) => {{
          const font = args[0];
          if (typeof font === 'string') {{
            const head = font.indexOf(',') !== -1 ? font.slice(0, font.indexOf(',')) : font;
            const m = head.match(/(?:^|\s)(?:"([^"]+)"|'([^']+)'|([A-Za-z][A-Za-z0-9 -]+))\s*$/);
            const fam = (m && (m[1] || m[2] || m[3]) || '').trim().toLowerCase();
            if (fam && !GENERIC_FONTS.has(fam) && !isLoadedWebFont(fam)) {{
              return allowFonts.has(fam);
            }}
          }}
          return Reflect.apply(target, thisArg, args);
        }});
      }}
    }}

    if (win.NetworkInformation && win.NetworkInformation.prototype) {{
      defineGetter(win.NetworkInformation.prototype, 'downlink', 10);
      defineGetter(win.NetworkInformation.prototype, 'effectiveType', '4g');
      defineGetter(win.NetworkInformation.prototype, 'rtt', cfg.connectionRtt || 50);
      defineGetter(win.NetworkInformation.prototype, 'saveData', false);
    }}

    if ((cfg.screenWidth != null || cfg.screenHeight != null) && win.Screen && win.Screen.prototype) {{
      const sw = cfg.screenWidth != null ? cfg.screenWidth : win.screen.width;
      const sh = cfg.screenHeight != null ? cfg.screenHeight : win.screen.height;
      const ah = Math.max(100, sh - (cfg.taskbarInset || 0));
      defineGetter(win.Screen.prototype, 'width', sw);
      defineGetter(win.Screen.prototype, 'height', sh);
      defineGetter(win.Screen.prototype, 'availWidth', sw);
      defineGetter(win.Screen.prototype, 'availHeight', ah);
      defineGetter(win.Screen.prototype, 'availTop', 0);
      defineGetter(win.Screen.prototype, 'availLeft', 0);
      defineGetter(win.Screen.prototype, 'colorDepth', 24);
      defineGetter(win.Screen.prototype, 'pixelDepth', 24);
      if (cfg.targetDpr != null && win.devicePixelRatio !== cfg.targetDpr) {{
        defineGetter(win, 'devicePixelRatio', cfg.targetDpr);
      }}
      if (typeof win.matchMedia === 'function') {{
        wrapMethod(win, 'matchMedia', (target, thisArg, args) => {{
          const q = String(args[0] || '').trim();
          const mql = Reflect.apply(target, thisArg, args);
          const mDevW = q.match(/^\(\s*(min-|max-)?device-width\s*:\s*(\d+)px\s*\)$/i);
          const mDevH = q.match(/^\(\s*(min-|max-)?device-height\s*:\s*(\d+)px\s*\)$/i);
          const mGamutP3 = /^\(\s*color-gamut\s*:\s*p3\s*\)$/i.test(q);
          const mRes = q.match(/^\(\s*(min-|max-)?resolution\s*:\s*(\d+(?:\.\d+)?)dppx\s*\)$/i);
          let overrideMatch = null;
          if (mDevW) {{
            const n = Number(mDevW[2]);
            const pref = (mDevW[1] || '').toLowerCase();
            overrideMatch = pref === 'min-' ? sw >= n : pref === 'max-' ? sw <= n : sw === n;
          }} else if (mDevH) {{
            const n = Number(mDevH[2]);
            const pref = (mDevH[1] || '').toLowerCase();
            overrideMatch = pref === 'min-' ? sh >= n : pref === 'max-' ? sh <= n : sh === n;
          }} else if (mGamutP3 && (cfg.targetOs === 'windows' || cfg.targetOs === 'linux')) {{
            overrideMatch = false;
          }} else if (mRes && cfg.targetDpr != null) {{
            const r = Number(mRes[2]);
            const pref = (mRes[1] || '').toLowerCase();
            overrideMatch = pref === 'min-' ? cfg.targetDpr >= r : pref === 'max-' ? cfg.targetDpr <= r : cfg.targetDpr === r;
          }}
          if (overrideMatch !== null && mql && mql.matches !== overrideMatch) {{
            defineGetter(mql, 'matches', overrideMatch);
          }}
          return mql;
        }});
      }}
    }}
    if ((cfg.targetOs === 'android' || cfg.targetOs === 'ios') && cfg.screenWidth != null && cfg.screenHeight != null && win.outerWidth > cfg.screenWidth) {{
      defineGetter(win, 'outerWidth', cfg.screenWidth);
      defineGetter(win, 'outerHeight', cfg.screenHeight);
    }}

    if (cfg.webglVendor != null || cfg.webglRenderer != null) {{
      const patchWebGL = (proto) => {{
        if (!proto) return;
        wrapMethod(proto, 'getParameter', (target, thisArg, args) => {{
          const pname = args[0];
          if (pname === 37445 && cfg.webglVendor != null) return cfg.webglVendor;
          if (pname === 37446 && cfg.webglRenderer != null) return cfg.webglRenderer;
          if ((pname === 3379 || pname === 34076) && cfg.webglMaxTextureSize != null) return cfg.webglMaxTextureSize;
          return Reflect.apply(target, thisArg, args);
        }});
      }};
      if (win.WebGLRenderingContext) patchWebGL(win.WebGLRenderingContext.prototype);
      if (win.WebGL2RenderingContext) patchWebGL(win.WebGL2RenderingContext.prototype);
    }}

    if (win.GPUAdapterInfo && win.GPUAdapterInfo.prototype && (cfg.webglVendor != null || cfg.webglRenderer != null || cfg.targetOs != null)) {{
      defineGetter(win.GPUAdapterInfo.prototype, 'vendor', cfg.webgpuVendor || 'intel');
      defineGetter(win.GPUAdapterInfo.prototype, 'architecture', cfg.webgpuArch || 'gen-12lp');
      defineGetter(win.GPUAdapterInfo.prototype, 'device', '');
      defineGetter(win.GPUAdapterInfo.prototype, 'description', '');
    }}

    if (cfg.canvasNoise) {{
      const applyCtxGetImageData = (target, thisArg, args) => {{
        const img = Reflect.apply(target, thisArg, args);
        if (!img || !thisArg || !thisArg.canvas) return img;
        const cw = thisArg.canvas.width | 0;
        const ch = thisArg.canvas.height | 0;
        if (cw < 2 || ch < 1) return img;
        const sx = Math.trunc(Number(args[0]) || 0);
        const sy = Math.trunc(Number(args[1]) || 0);
        const sw = Math.trunc(Number(args[2]) || 0);
        const sh = Math.trunc(Number(args[3]) || 0);
        const rx = sw < 0 ? sx + sw : sx;
        const ry = sh < 0 ? sy + sh : sy;
        let rightCol = null;
        const rightX = rx + img.width;
        if (rightX >= 0 && rightX < cw && img.height > 0 && img.height <= 4096) {{
          try {{ rightCol = Reflect.apply(target, thisArg, [rightX, ry, 1, img.height]); }} catch (_) {{}}
        }}
        return perturbImageDataRegion(img, rx, ry, cw, ch, rightCol, null);
      }};
      if (win.HTMLCanvasElement && win.HTMLCanvasElement.prototype) {{
        wrapMethod(win.HTMLCanvasElement.prototype, 'getContext', (target, thisArg, args) => {{
          const res = Reflect.apply(target, thisArg, args);
          const t = args[0];
          if (res && typeof t === 'string' && t.toLowerCase().indexOf('webgl') !== -1) {{
            webglCanvases.add(thisArg);
          }}
          return res;
        }});
      }}
      if (win.CanvasRenderingContext2D && win.CanvasRenderingContext2D.prototype) {{
        const origGetImageData = win.CanvasRenderingContext2D.prototype.getImageData;
        const origPutImageData = win.CanvasRenderingContext2D.prototype.putImageData;
        wrapMethod(win.CanvasRenderingContext2D.prototype, 'getImageData', applyCtxGetImageData);
        const cloneNoisedCanvas = (sourceCanvas) => {{
          if (!sourceCanvas || webglCanvases.has(sourceCanvas) || sourceCanvas.width < 2 || sourceCanvas.height < 1 || sourceCanvas.width > 4096 || sourceCanvas.height > 4096 || !win.document) return null;
          try {{
            const cw = sourceCanvas.width | 0;
            const ch = sourceCanvas.height | 0;
            const clone = win.document.createElement('canvas');
            clone.width = cw;
            clone.height = ch;
            const cctx = clone.getContext('2d');
            if (!cctx) return null;
            cctx.drawImage(sourceCanvas, 0, 0);
            const img = origGetImageData.call(cctx, 0, 0, cw, ch);
            perturbImageDataRegion(img, 0, 0, cw, ch, null, (px, py) => {{
              origPutImageData.call(cctx, img, 0, 0, px, py, 1, 1);
            }});
            return clone;
          }} catch (_) {{ return null; }}
        }};
        if (win.HTMLCanvasElement && win.HTMLCanvasElement.prototype) {{
          wrapMethod(win.HTMLCanvasElement.prototype, 'toDataURL', (target, thisArg, args) => {{
            if (!webglCanvases.has(thisArg)) {{
              const clone = cloneNoisedCanvas(thisArg);
              if (clone) return Reflect.apply(target, clone, args);
            }}
            return Reflect.apply(target, thisArg, args);
          }});
          if (typeof win.HTMLCanvasElement.prototype.toBlob === 'function') {{
            wrapMethod(win.HTMLCanvasElement.prototype, 'toBlob', (target, thisArg, args) => {{
              if (!webglCanvases.has(thisArg)) {{
                const clone = cloneNoisedCanvas(thisArg);
                if (clone) return Reflect.apply(target, clone, args);
              }}
              return Reflect.apply(target, thisArg, args);
            }});
          }}
        }}
      }}
      if (win.OffscreenCanvasRenderingContext2D && win.OffscreenCanvasRenderingContext2D.prototype) {{
        const origOffGet = win.OffscreenCanvasRenderingContext2D.prototype.getImageData;
        const origOffPut = win.OffscreenCanvasRenderingContext2D.prototype.putImageData;
        wrapMethod(win.OffscreenCanvasRenderingContext2D.prototype, 'getImageData', applyCtxGetImageData);
        if (win.OffscreenCanvas && win.OffscreenCanvas.prototype && typeof win.OffscreenCanvas.prototype.convertToBlob === 'function') {{
          wrapMethod(win.OffscreenCanvas.prototype, 'getContext', (target, thisArg, args) => {{
            const res = Reflect.apply(target, thisArg, args);
            const t = args[0];
            if (res && typeof t === 'string' && t.toLowerCase().indexOf('webgl') !== -1) {{
              webglCanvases.add(thisArg);
            }}
            return res;
          }});
          wrapMethod(win.OffscreenCanvas.prototype, 'convertToBlob', (target, thisArg, args) => {{
            if (!webglCanvases.has(thisArg) && thisArg && thisArg.width >= 2 && thisArg.height >= 1 && thisArg.width <= 4096 && thisArg.height <= 4096) {{
              try {{
                const cw = thisArg.width | 0;
                const ch = thisArg.height | 0;
                const clone = new win.OffscreenCanvas(cw, ch);
                const cctx = clone.getContext('2d');
                if (cctx) {{
                  cctx.drawImage(thisArg, 0, 0);
                  const img = origOffGet.call(cctx, 0, 0, cw, ch);
                  perturbImageDataRegion(img, 0, 0, cw, ch, null, (px, py) => {{
                    origOffPut.call(cctx, img, 0, 0, px, py, 1, 1);
                  }});
                  return Reflect.apply(target, clone, args);
                }}
              }} catch (_) {{}}
            }}
            return Reflect.apply(target, thisArg, args);
          }});
        }}
      }}
    }}

    if (cfg.audioNoise && win.AudioBuffer && win.AudioBuffer.prototype) {{
      const perturbAudio = (buf) => {{
        if (!buf || !buf.length || noisedAudio.get(buf) === cfg.seed) return buf;
        noisedAudio.set(buf, cfg.seed);
        let s = (cfg.seed >>> 0) || 0x9e3779b9;
        const step = Math.max(1, (s & 0x1f) + 7);
        for (let i = 0; i < buf.length; i += step) {{
          s ^= s << 13; s ^= s >>> 17; s ^= s << 5;
          buf[i] += ((s & 0x0f) - 8) * 1e-7;
        }}
        return buf;
      }};
      wrapMethod(win.AudioBuffer.prototype, 'getChannelData', (target, thisArg, args) => {{
        return perturbAudio(Reflect.apply(target, thisArg, args));
      }});
      if (typeof win.AudioBuffer.prototype.copyFromChannel === 'function') {{
        wrapMethod(win.AudioBuffer.prototype, 'copyFromChannel', (target, thisArg, args) => {{
          try {{
            if (thisArg && typeof thisArg.getChannelData === 'function') {{
              thisArg.getChannelData(args[1] >>> 0);
            }}
          }} catch (_) {{}}
          return Reflect.apply(target, thisArg, args);
        }});
      }}
    }}

    if ((cfg.clientRectsNoise || allowFonts) && win.Element && win.DOMRect) {{
      const perturbRect = (r) => {{
        if (!cfg.clientRectsNoise || !r || (r.width === 0 && r.height === 0)) return r;
        const delta = (((cfg.seed & 0xff) - 128) || 7) * 1e-6;
        return new win.DOMRect(r.x + delta, r.y + delta, r.width + delta, r.height + delta);
      }};
      const evalFontAwareRect = (target, thisArg, args, isList) => {{
        if (!allowFonts || inFontMeasure) return Reflect.apply(target, thisArg, args);
        const probe = parseElementFontProbe(thisArg);
        if (!probe || isLoadedWebFont(probe.candidate)) return Reflect.apply(target, thisArg, args);
        inFontMeasure = true;
        try {{
          if (!allowFonts.has(probe.candidate)) {{
            thisArg.style.fontFamily = probe.fallback;
            const base = Reflect.apply(target, thisArg, args);
            thisArg.style.fontFamily = probe.ff;
            return base;
          }}
          const actual = Reflect.apply(target, thisArg, args);
          if (cfg.targetOs !== 'macos') {{
            thisArg.style.fontFamily = probe.fallback;
            const base = Reflect.apply(target, thisArg, args);
            thisArg.style.fontFamily = probe.ff;
            const bump = 1 + (fontHash(probe.candidate) % 5);
            if (!isList && actual && base && actual.width === base.width && actual.height === base.height && actual.width > 0) {{
              return new win.DOMRect(actual.x, actual.y, actual.width + bump, actual.height);
            }}
            if (isList && actual && base && actual.length === 1 && base.length === 1 && actual[0].width === base[0].width && actual[0].height === base[0].height && actual[0].width > 0) {{
              return [new win.DOMRect(actual[0].x, actual[0].y, actual[0].width + bump, actual[0].height)];
            }}
          }}
          return actual;
        }} finally {{
          inFontMeasure = false;
        }}
      }};
      const wrapRectList = (items) => {{
        const listProto = (win.DOMRectList && win.DOMRectList.prototype) ? win.DOMRectList.prototype : win.Object.prototype;
        const out = win.Object.create(listProto);
        for (let i = 0; i < items.length; i++) {{
          win.Object.defineProperty(out, i, {{ value: items[i], enumerable: true }});
        }}
        defineGetter(out, 'length', items.length);
        const itemFn = new Proxy(({{ item() {{}} }}).item, {{
          apply(_t, _s, a) {{ const idx = a[0] >>> 0; return idx < items.length ? items[idx] : null; }}
        }});
        markNative(itemFn, 'item');
        win.Object.defineProperty(out, 'item', {{ value: itemFn, enumerable: false, configurable: true, writable: true }});
        return out;
      }};
      const patchRects = (proto, fontAware) => {{
        if (!proto) return;
        wrapMethod(proto, 'getBoundingClientRect', (target, thisArg, args) => {{
          const raw = fontAware ? evalFontAwareRect(target, thisArg, args, false) : Reflect.apply(target, thisArg, args);
          return perturbRect(raw);
        }});
        if (typeof proto.getClientRects === 'function') {{
          wrapMethod(proto, 'getClientRects', (target, thisArg, args) => {{
            const raw = fontAware ? evalFontAwareRect(target, thisArg, args, true) : Reflect.apply(target, thisArg, args);
            if (!raw || !raw.length) return raw;
            if (!cfg.clientRectsNoise && !Array.isArray(raw)) return raw;
            const items = Array.from(raw, perturbRect);
            return wrapRectList(items);
          }});
        }}
      }};
      patchRects(win.Element.prototype, true);
      if (cfg.clientRectsNoise && win.Range) patchRects(win.Range.prototype, false);
    }}

    if (cfg.mediaDevicesSpoof && win.MediaDevices && win.MediaDevices.prototype) {{
      wrapMethod(win.MediaDevices.prototype, 'enumerateDevices', () => {{
        const mkDevice = (kind) => {{
          const isInput = kind === 'audioinput' || kind === 'videoinput';
          const proto = (isInput && win.InputDeviceInfo && win.InputDeviceInfo.prototype)
            ? win.InputDeviceInfo.prototype
            : (win.MediaDeviceInfo && win.MediaDeviceInfo.prototype)
              ? win.MediaDeviceInfo.prototype
              : win.Object.prototype;
          const obj = win.Object.create(proto);
          const toJsonFn = new Proxy(({{ toJSON() {{}} }}).toJSON, {{
            apply() {{ return {{ deviceId: '', kind, label: '', groupId: '' }}; }}
          }});
          markNative(toJsonFn, 'toJSON');
          const props = {{
            deviceId: {{ value: '', enumerable: true }},
            kind: {{ value: kind, enumerable: true }},
            label: {{ value: '', enumerable: true }},
            groupId: {{ value: '', enumerable: true }},
            toJSON: {{ value: toJsonFn, enumerable: false }}
          }};
          if (isInput) {{
            const getCapFn = new Proxy(({{ getCapabilities() {{}} }}).getCapabilities, {{
              apply() {{ return new win.Object(); }}
            }});
            markNative(getCapFn, 'getCapabilities');
            props.getCapabilities = {{ value: getCapFn, writable: true, enumerable: false, configurable: true }};
          }}
          win.Object.defineProperties(obj, props);
          return obj;
        }};
        return win.Promise.resolve([
          mkDevice('audioinput'),
          mkDevice('videoinput'),
          mkDevice('audiooutput')
        ]);
      }});
    }}

    if (workerBootstrapSrc && win.Blob && win.URL && typeof win.URL.createObjectURL === 'function') {{
      const patchWorkerCtor = (ctorName) => {{
        const Orig = win[ctorName];
        if (typeof Orig !== 'function' || cloaked.has(Orig)) return;
        const applyTrap = (target, thisArg, args) => {{
          try {{ return Reflect.apply(target, thisArg, args); }} catch (e) {{ throw elideStack(e, applyTrap); }}
        }};
        const constructTrap = (target, args, newTarget) => {{
          const rawUrl = args[0];
          const opts = args[1];
          const isModule = Boolean(opts && typeof opts === 'object' && opts.type === 'module');
          if (!isModule && rawUrl != null) {{
            let bUrl = null;
            try {{
              const baseHref = (win.location && win.location.href) ? win.location.href : undefined;
              const absUrl = String(new win.URL(String(rawUrl), baseHref).href);
              if (absUrl.startsWith('blob:') || absUrl.startsWith('http://') || absUrl.startsWith('https://') || absUrl.startsWith('data:')) {{
                const bootBlob = new win.Blob(
                  [workerBootstrapSrc + '\nimportScripts(' + JSON.stringify(absUrl) + ');\n'],
                  {{ type: 'application/javascript' }}
                );
                bUrl = win.URL.createObjectURL(bootBlob);
                const patchedArgs = args.slice();
                patchedArgs[0] = bUrl;
                const inst = Reflect.construct(target, patchedArgs, newTarget);
                if (typeof win.setTimeout === 'function') {{
                  win.setTimeout(() => {{ try {{ win.URL.revokeObjectURL(bUrl); }} catch (_) {{}} }}, 5000);
                }}
                return inst;
              }}
            }} catch (_) {{
              if (bUrl) {{ try {{ win.URL.revokeObjectURL(bUrl); }} catch (_) {{}} }}
            }}
          }}
          try {{
            return Reflect.construct(target, args, newTarget);
          }} catch (e) {{
            throw elideStack(e, constructTrap);
          }}
        }};
        const ProxiedWorker = new Proxy(Orig, {{ apply: applyTrap, construct: constructTrap }});
        markNative(ProxiedWorker, ctorName);
        win.Object.defineProperty(win, ctorName, {{
          value: ProxiedWorker,
          writable: true,
          configurable: true,
          enumerable: false
        }});
      }};
      patchWorkerCtor('Worker');
      patchWorkerCtor('SharedWorker');
    }}
  }};

  patchRealm(window);
}})();"#
    ))
}

/// Builds a worker-safe footprint script (`WorkerNavigator`, `OffscreenCanvas` 2D &
/// WebGL, and `GPUAdapterInfo` WebGPU) evaluated in Dedicated, Shared, and Service Workers.
pub fn build_worker_footprint_script(overrides: &PostLaunchOverrides) -> Option<String> {
    if !needs_footprint_script(overrides, OverrideMode::Injected)
        && overrides.accept_languages.is_none()
    {
        return None;
    }
    let cfg = footprint_config_json(overrides);
    Some(format!(
        r#"(() => {{
  const cfg = {cfg};
  const g = typeof self !== 'undefined' ? self : globalThis;
  const cloaked = new WeakMap();
  const elideStack = (err, trapFn) => {{
    try {{
      if (err && typeof Error === 'function' && typeof Error.captureStackTrace === 'function') {{
        Error.captureStackTrace(err, trapFn);
      }}
    }} catch (_) {{}}
    return err;
  }};
  const markNative = (fn, name) => {{
    if (typeof fn === 'function') cloaked.set(fn, `function ${{name}}() {{ [native code] }}`);
    return fn;
  }};
  const prevToString = Function.prototype.toString;
  if (!cloaked.has(prevToString)) {{
    const tsTrap = (target, thisArg, args) => {{
      if (typeof thisArg === 'function' && cloaked.has(thisArg)) return cloaked.get(thisArg);
      try {{ return Reflect.apply(target, thisArg, args); }} catch (e) {{ throw elideStack(e, tsTrap); }}
    }};
    const proxiedToString = new Proxy(prevToString, {{ apply: tsTrap }});
    markNative(proxiedToString, 'toString');
    Object.defineProperty(Function.prototype, 'toString', {{
      value: proxiedToString,
      writable: true,
      configurable: true,
      enumerable: false
    }});
  }}
  const defineGetter = (proto, prop, val) => {{
    if (!proto) return;
    const origDesc = Object.getOwnPropertyDescriptor(proto, prop);
    const hasOrigGetter = Boolean(origDesc && typeof origDesc.get === 'function');
    const baseFn = hasOrigGetter
      ? origDesc.get
      : Object.getOwnPropertyDescriptor({{ get [prop]() {{ return val; }} }}, prop).get;
    const getTrap = (target, thisArg, args) => {{
      if (hasOrigGetter) {{
        try {{ Reflect.apply(target, thisArg, args); }} catch (e) {{ throw elideStack(e, getTrap); }}
      }}
      return typeof val === 'function' ? val() : val;
    }};
    const getter = new Proxy(baseFn, {{ apply: getTrap }});
    markNative(getter, `get ${{prop}}`);
    Object.defineProperty(proto, prop, {{
      get: getter,
      enumerable: origDesc ? Boolean(origDesc.enumerable) : true,
      configurable: true
    }});
  }};
  const wrapMethod = (proto, prop, handlerFn) => {{
    if (!proto || typeof proto[prop] !== 'function') return;
    const orig = proto[prop];
    if (cloaked.has(orig)) return;
    const methodTrap = (target, thisArg, args) => {{
      try {{ return handlerFn(target, thisArg, args); }} catch (e) {{ throw elideStack(e, methodTrap); }}
    }};
    const proxied = new Proxy(orig, {{ apply: methodTrap }});
    markNative(proxied, prop);
    Object.defineProperty(proto, prop, {{
      value: proxied,
      writable: true,
      configurable: true,
      enumerable: Object.getOwnPropertyDescriptor(proto, prop)?.enumerable ?? true
    }});
  }};
  if (typeof WorkerNavigator !== 'undefined' && WorkerNavigator.prototype) {{
    if (cfg.userAgent != null) {{
      defineGetter(WorkerNavigator.prototype, 'userAgent', cfg.userAgent);
      const appVer = cfg.userAgent.startsWith('Mozilla/') ? cfg.userAgent.slice(8) : cfg.userAgent;
      defineGetter(WorkerNavigator.prototype, 'appVersion', appVer);
    }}
    if (cfg.platform != null) {{
      defineGetter(WorkerNavigator.prototype, 'platform', cfg.platform);
    }}
    if (cfg.language != null) {{
      defineGetter(WorkerNavigator.prototype, 'language', cfg.language);
    }}
    if (Array.isArray(cfg.languages) && cfg.languages.length > 0) {{
      const frozenLangs = Object.freeze(cfg.languages.slice());
      defineGetter(WorkerNavigator.prototype, 'languages', frozenLangs);
    }}
    if (cfg.targetOs === 'ios') {{
      try {{ delete WorkerNavigator.prototype.userAgentData; }} catch (_) {{}}
    }} else if (cfg.uaMetadata != null && g.isSecureContext !== false && (!g.navigator || !g.navigator.userAgentData || g.navigator.userAgentData.platform !== cfg.uaMetadata.platform || g.navigator.userAgentData.mobile !== Boolean(cfg.uaMetadata.mobile))) {{
      const meta = cfg.uaMetadata;
      const uaDataProto = (typeof NavigatorUAData !== 'undefined' && NavigatorUAData.prototype) ? NavigatorUAData.prototype : Object.prototype;
      const uaProto = Object.create(uaDataProto);
      const brandsCopy = () => (meta.brands || []).map((b) => ({{ brand: b.brand, version: b.version }}));
      defineGetter(uaProto, 'brands', brandsCopy);
      defineGetter(uaProto, 'mobile', Boolean(meta.mobile));
      defineGetter(uaProto, 'platform', String(meta.platform || ''));
      const toJsonFn = new Proxy(({{ toJSON() {{}} }}).toJSON, {{
        apply() {{ return {{ brands: brandsCopy(), mobile: Boolean(meta.mobile), platform: String(meta.platform || '') }}; }}
      }});
      markNative(toJsonFn, 'toJSON');
      const highEntropyFn = new Proxy(({{ getHighEntropyValues() {{}} }}).getHighEntropyValues, {{
        apply(_t, _s, args) {{
          const hints = Array.isArray(args[0]) ? args[0] : [];
          const out = {{ brands: brandsCopy(), mobile: Boolean(meta.mobile), platform: String(meta.platform || '') }};
          for (const h of hints) {{
            if (h === 'architecture') out.architecture = String(meta.architecture || '');
            else if (h === 'bitness') out.bitness = String(meta.bitness || '');
            else if (h === 'model') out.model = String(meta.model || '');
            else if (h === 'platformVersion') out.platformVersion = String(meta.platformVersion || '');
            else if (h === 'uaFullVersion') out.uaFullVersion = String(meta.fullVersion || '');
            else if (h === 'fullVersionList') out.fullVersionList = (meta.fullVersionList || []).map((b) => ({{ brand: b.brand, version: b.version }}));
            else if (h === 'wow64') out.wow64 = false;
            else if (h === 'formFactors') out.formFactors = meta.mobile ? ['Mobile'] : ['Desktop'];
          }}
          return Promise.resolve(out);
        }}
      }});
      markNative(highEntropyFn, 'getHighEntropyValues');
      Object.defineProperty(uaProto, 'toJSON', {{ value: toJsonFn, writable: true, enumerable: true, configurable: true }});
      Object.defineProperty(uaProto, 'getHighEntropyValues', {{ value: highEntropyFn, writable: true, enumerable: true, configurable: true }});
      const uaData = Object.create(uaProto);
      defineGetter(WorkerNavigator.prototype, 'userAgentData', uaData);
    }}
    if (cfg.cores != null) {{
      defineGetter(WorkerNavigator.prototype, 'hardwareConcurrency', cfg.cores);
    }}
    if (cfg.memory != null && g.isSecureContext !== false) {{
      defineGetter(WorkerNavigator.prototype, 'deviceMemory', cfg.memory);
    }}
    if (cfg.chromeMajor != null && cfg.chromeMajor < 150) {{
      try {{ delete WorkerNavigator.prototype.cpuPerformance; }} catch (_) {{}}
    }}
  }}
  if (cfg.timezone && typeof Intl !== 'undefined' && Intl.DateTimeFormat && Intl.DateTimeFormat.prototype) {{
    let curTz = null;
    try {{ curTz = new Intl.DateTimeFormat().resolvedOptions().timeZone; }} catch (_) {{}}
    if (curTz && curTz !== cfg.timezone) {{
      const OrigDTF = Intl.DateTimeFormat;
      const withDefaultTz = (opts) => {{
        if (opts === undefined) return {{ timeZone: cfg.timezone }};
        if (opts && typeof opts === 'object' && opts.timeZone === undefined) {{
          return Object.assign({{}}, opts, {{ timeZone: cfg.timezone }});
        }}
        return opts;
      }};
      const dtfApply = (t, s, a) => {{
        try {{ return Reflect.apply(t, s, [a[0], withDefaultTz(a[1])]); }}
        catch (e) {{ throw elideStack(e, dtfApply); }}
      }};
      const dtfConstruct = (t, a, nt) => {{
        try {{ return Reflect.construct(t, [a[0], withDefaultTz(a[1])], nt); }}
        catch (e) {{ throw elideStack(e, dtfConstruct); }}
      }};
      const ProxiedDTF = new Proxy(OrigDTF, {{ apply: dtfApply, construct: dtfConstruct }});
      markNative(ProxiedDTF, 'DateTimeFormat');
      Object.defineProperty(Intl, 'DateTimeFormat', {{
        value: ProxiedDTF, writable: true, configurable: true, enumerable: false
      }});
      if (typeof Date !== 'undefined' && Date.prototype) {{
        const OrigDate = Date;
        const origGetTime = OrigDate.prototype.getTime;
        let partsFmt = null;
        try {{
          partsFmt = new OrigDTF('en-US', {{
            timeZone: cfg.timezone, hourCycle: 'h23',
            year: 'numeric', month: '2-digit', day: '2-digit',
            hour: '2-digit', minute: '2-digit', second: '2-digit'
          }});
        }} catch (_) {{}}
        if (partsFmt) {{
          wrapMethod(OrigDate.prototype, 'getTimezoneOffset', (_t, thisArg) => {{
            const ms = Reflect.apply(origGetTime, thisArg, []);
            if (Number.isNaN(ms)) return NaN;
            const parts = partsFmt.formatToParts(ms);
            let y = 0, mo = 0, d = 0, h = 0, mi = 0, s = 0;
            for (let i = 0; i < parts.length; i++) {{
              const p = parts[i];
              if (p.type === 'year') y = +p.value;
              else if (p.type === 'month') mo = +p.value;
              else if (p.type === 'day') d = +p.value;
              else if (p.type === 'hour') h = (+p.value) % 24;
              else if (p.type === 'minute') mi = +p.value;
              else if (p.type === 'second') s = +p.value;
            }}
            const wallMs = OrigDate.UTC(y, mo - 1, d, h, mi, s, ((ms % 1000) + 1000) % 1000);
            return Math.round((ms - wallMs) / 60000);
          }});
        }}
      }}
    }}
  }}
  if (cfg.webglVendor != null || cfg.webglRenderer != null) {{
    const patchGL = (proto) => {{
      if (!proto) return;
      wrapMethod(proto, 'getParameter', (target, thisArg, args) => {{
        const pname = args[0];
        if (pname === 37445 && cfg.webglVendor != null) return cfg.webglVendor;
        if (pname === 37446 && cfg.webglRenderer != null) return cfg.webglRenderer;
        if ((pname === 3379 || pname === 34076) && cfg.webglMaxTextureSize != null) return cfg.webglMaxTextureSize;
        return Reflect.apply(target, thisArg, args);
      }});
    }};
    if (typeof WebGLRenderingContext !== 'undefined') patchGL(WebGLRenderingContext.prototype);
    if (typeof WebGL2RenderingContext !== 'undefined') patchGL(WebGL2RenderingContext.prototype);
  }}
  if (typeof GPUAdapterInfo !== 'undefined' && GPUAdapterInfo.prototype && (cfg.webglVendor != null || cfg.webglRenderer != null || cfg.targetOs != null)) {{
    defineGetter(GPUAdapterInfo.prototype, 'vendor', cfg.webgpuVendor || 'intel');
    defineGetter(GPUAdapterInfo.prototype, 'architecture', cfg.webgpuArch || 'gen-12lp');
    defineGetter(GPUAdapterInfo.prototype, 'device', '');
    defineGetter(GPUAdapterInfo.prototype, 'description', '');
  }}
  if (cfg.canvasNoise && typeof OffscreenCanvasRenderingContext2D !== 'undefined' && OffscreenCanvasRenderingContext2D.prototype) {{
    const webglOffscreen = new WeakSet();
    const origOffGet = OffscreenCanvasRenderingContext2D.prototype.getImageData;
    const origOffPut = OffscreenCanvasRenderingContext2D.prototype.putImageData;
    const perturbRegion = (img, rx, ry, cw, ch, rightCol, putPixel) => {{
      if (!img || !img.data || !img.width || !img.height) return img;
      const w = img.width | 0;
      const h = img.height | 0;
      if (w <= 0 || h <= 0) return img;
      const d = img.data;
      const rc = rightCol && rightCol.data && rightCol.height === h ? rightCol.data : null;
      const seed = (cfg.seed >>> 0) || 0x9e3779b9;
      const ox = rx | 0;
      const oy = ry | 0;
      for (let y = 0; y < h; y++) {{
        const gy = oy + y;
        if (gy < 0 || gy >= ch) continue;
        const row = y * w * 4;
        for (let x = 0; x < w; x++) {{
          const gx = ox + x;
          if (gx < 0 || gx + 1 >= cw) continue;
          const i = row + x * 4;
          if (d[i + 3] !== 255) continue;
          let r2, g2, b2, a2;
          if (x + 1 < w) {{
            r2 = d[i + 4]; g2 = d[i + 5]; b2 = d[i + 6]; a2 = d[i + 7];
          }} else if (rc) {{
            const ri = y * 4;
            r2 = rc[ri]; g2 = rc[ri + 1]; b2 = rc[ri + 2]; a2 = rc[ri + 3];
          }} else {{
            continue;
          }}
          const r = d[i], g = d[i + 1], b = d[i + 2];
          const isEdge = (a2 === 255)
            ? (((r >> 1) !== (r2 >> 1)) || ((g >> 1) !== (g2 >> 1)) || ((b >> 1) !== (b2 >> 1)))
            : (a2 > 0 && a2 < 255);
          if (!isEdge) continue;
          let hsh = Math.imul((gx + 1), 0x85ebca6b) ^ Math.imul((gy + 1), 0xc2b2ae35) ^ seed;
          hsh = Math.imul(hsh ^ (hsh >>> 16), 0x7feb352d);
          if ((hsh & 0x1f) === 0) {{
            const nb = (b & 0xfe) | ((hsh >>> 5) & 1);
            if (nb !== b) {{
              d[i + 2] = nb;
              if (putPixel) putPixel(x, y);
            }}
          }}
        }}
      }}
      return img;
    }};
    wrapMethod(OffscreenCanvasRenderingContext2D.prototype, 'getImageData', (target, thisArg, args) => {{
      const img = Reflect.apply(target, thisArg, args);
      if (!img || !thisArg || !thisArg.canvas) return img;
      const cw = thisArg.canvas.width | 0;
      const ch = thisArg.canvas.height | 0;
      if (cw < 2 || ch < 1) return img;
      const sx = Math.trunc(Number(args[0]) || 0);
      const sy = Math.trunc(Number(args[1]) || 0);
      const sw = Math.trunc(Number(args[2]) || 0);
      const sh = Math.trunc(Number(args[3]) || 0);
      const rx = sw < 0 ? sx + sw : sx;
      const ry = sh < 0 ? sy + sh : sy;
      let rightCol = null;
      const rightX = rx + img.width;
      if (rightX >= 0 && rightX < cw && img.height > 0 && img.height <= 4096) {{
        try {{ rightCol = Reflect.apply(target, thisArg, [rightX, ry, 1, img.height]); }} catch (_) {{}}
      }}
      return perturbRegion(img, rx, ry, cw, ch, rightCol, null);
    }});
    if (typeof OffscreenCanvas !== 'undefined' && OffscreenCanvas.prototype && typeof OffscreenCanvas.prototype.convertToBlob === 'function') {{
      wrapMethod(OffscreenCanvas.prototype, 'getContext', (target, thisArg, args) => {{
        const res = Reflect.apply(target, thisArg, args);
        const t = args[0];
        if (res && typeof t === 'string' && t.toLowerCase().indexOf('webgl') !== -1) {{
          webglOffscreen.add(thisArg);
        }}
        return res;
      }});
      wrapMethod(OffscreenCanvas.prototype, 'convertToBlob', (target, thisArg, args) => {{
        if (!webglOffscreen.has(thisArg) && thisArg && thisArg.width >= 2 && thisArg.height >= 1 && thisArg.width <= 4096 && thisArg.height <= 4096) {{
          try {{
            const cw = thisArg.width | 0;
            const ch = thisArg.height | 0;
            const clone = new OffscreenCanvas(cw, ch);
            const cctx = clone.getContext('2d');
            if (cctx) {{
              cctx.drawImage(thisArg, 0, 0);
              const img = origOffGet.call(cctx, 0, 0, cw, ch);
              perturbRegion(img, 0, 0, cw, ch, null, (px, py) => {{
                origOffPut.call(cctx, img, 0, 0, px, py, 1, 1);
              }});
              return Reflect.apply(target, clone, args);
            }}
          }} catch (_) {{}}
        }}
        return Reflect.apply(target, thisArg, args);
      }});
    }}
  }}
}})();"#
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_language_is_the_locale() {
        assert_eq!(primary_locale("de-DE,de;q=0.9,en;q=0.8"), "de-DE");
        assert_eq!(primary_locale("fr"), "fr");
    }

    /// Awkward input must not produce a tag with a `;q=` glued to it, which CDP
    /// would reject and which would otherwise fail at the point of use rather
    /// than here.
    #[test]
    fn quality_values_are_stripped() {
        assert_eq!(primary_locale("de;q=0.9"), "de");
        assert_eq!(primary_locale("  fr ; q=1.0 , en "), "fr");
        assert_eq!(
            strip_quality_values("de-DE,de;q=0.9,en-US;q=0.8,en;q=0.7"),
            "de-DE,de,en-US,en"
        );
    }

    #[test]
    fn an_empty_header_does_not_panic() {
        assert_eq!(primary_locale(""), "");
        assert_eq!(primary_locale(","), "");
    }

    /// An override with nothing set must be a no-op, so an unconfigured profile
    /// pays no round trips and cannot fail at attach. Asserted on the values
    /// rather than by counting commands: counting would need a live browser,
    /// and the real proof is the e2e launch of a default profile.
    #[test]
    fn defaults_describe_no_work() {
        let o = PostLaunchOverrides::default();
        assert!(o.user_agent.is_none() && o.accept_languages.is_none());
        assert!(o.timezone.is_none());
        assert!(o.geolocation.is_none());
        assert!(!has_any(&o));
    }

    #[test]
    fn any_field_alone_counts_as_work() {
        let ua = PostLaunchOverrides {
            user_agent: Some("x".into()),
            ..Default::default()
        };
        assert!(has_any(&ua));

        let tz = PostLaunchOverrides {
            timezone: Some("Europe/Berlin".into()),
            ..Default::default()
        };
        assert!(has_any(&tz));

        let langs = PostLaunchOverrides {
            accept_languages: Some("de-DE".into()),
            ..Default::default()
        };
        assert!(has_any(&langs));

        let geo = PostLaunchOverrides {
            geolocation: Some(hollow_core::GeolocationOverride {
                latitude: -37.8,
                longitude: 144.9,
                accuracy_metres: 50.0,
            }),
            ..Default::default()
        };
        assert!(has_any(&geo));

        let hw = PostLaunchOverrides {
            hardware_concurrency: Some(8),
            webgl_renderer: Some(
                "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)".into(),
            ),
            ..Default::default()
        };
        assert!(has_any(&hw));
        let script = build_footprint_script(&hw).expect("footprint script generated");
        assert!(script.contains("hardwareConcurrency"));
        assert!(script.contains("RTX 3060"));
        assert!(build_footprint_script(&PostLaunchOverrides::default()).is_none());
    }

    #[test]
    fn platforms_derive_correctly_for_amiunique_coherence() {
        let win_ua = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
        assert_eq!(derive_platform(win_ua), "Win32");

        let mac_ua = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
        assert_eq!(derive_platform(mac_ua), "MacIntel");

        let linux_ua = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
        assert_eq!(derive_platform(linux_ua), "Linux x86_64");

        let iphone_ua = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1";
        assert_eq!(derive_platform(iphone_ua), "iPhone");

        let android_ua = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.6778.86 Mobile Safari/537.36";
        assert_eq!(derive_platform(android_ua), "Linux armv8l");
    }

    #[test]
    fn user_agent_metadata_derives_matching_client_hints() {
        let win_ua = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.6778.86 Safari/537.36";
        let meta = derive_user_agent_metadata(win_ua).expect("metadata present");
        assert_eq!(meta["platform"], "Windows");
        assert_eq!(meta["mobile"], false);
        assert_eq!(meta["architecture"], "x86");
        assert_eq!(meta["bitness"], "64");

        let brands = meta["brands"].as_array().expect("brands array");
        assert!(brands.iter().any(|b| b["brand"] == "Google Chrome"));

        let android_ua = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.6778.86 Mobile Safari/537.36";
        let android_meta = derive_user_agent_metadata(android_ua).expect("metadata present");
        assert_eq!(android_meta["platform"], "Android");
        assert_eq!(android_meta["mobile"], true);
    }

    /// The platform version is the claim a fingerprinter cross-checks against
    /// the string. Each OS's parser must read it out of the UA rather than
    /// assume a current release, because a mismatch here is the same class of
    /// leak as no metadata at all.
    #[test]
    fn platform_versions_are_parsed_from_the_user_agent() {
        // Windows: NT 6.1 is Windows 7 and must not claim 10.0.0.
        let win7 = "Mozilla/5.0 (Windows NT 6.1; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.6778.86 Safari/537.36";
        let meta = derive_user_agent_metadata(win7).expect("metadata");
        assert_eq!(meta["platformVersion"], "6.1.0");

        let win10 = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.6778.86 Safari/537.36";
        let meta = derive_user_agent_metadata(win10).expect("metadata");
        assert_eq!(meta["platformVersion"], "10.0.0");

        // macOS: Chrome's frozen `10_15_7` token maps to `15.3.0`, while explicit
        // non-frozen versions (`14_5`, `10_14_6`) parse directly from the UA.
        let mac_frozen = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.6778.86 Safari/537.36";
        let meta = derive_user_agent_metadata(mac_frozen).expect("metadata");
        assert_eq!(meta["platformVersion"], "15.3.0");

        let mac_explicit = "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_5) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.6778.86 Safari/537.36";
        let meta = derive_user_agent_metadata(mac_explicit).expect("metadata");
        assert_eq!(meta["platformVersion"], "14.5.0");

        let mac_mojave = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_14_6) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.6778.86 Safari/537.36";
        let meta = derive_user_agent_metadata(mac_mojave).expect("metadata");
        assert_eq!(meta["platformVersion"], "10.14.6");

        // iOS/iPadOS: WebKit never exposes `navigator.userAgentData` or `Sec-CH-UA*`,
        // while `ios_platform_version` parses both `iPhone OS` and `CPU OS`.
        let iphone = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Mobile/15E148 Safari/604.1";
        assert!(derive_user_agent_metadata(iphone).is_none());
        assert_eq!(ios_platform_version(iphone).as_deref(), Some("18.3.0"));

        let ipad = "Mozilla/5.0 (iPad; CPU OS 18_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Mobile/15E148 Safari/604.1";
        assert!(derive_user_agent_metadata(ipad).is_none());
        assert_eq!(ios_platform_version(ipad).as_deref(), Some("18.3.0"));

        // Android: the release integer is padded to three components.
        let android = "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.6778.86 Mobile Safari/537.36";
        let meta = derive_user_agent_metadata(android).expect("metadata");
        assert_eq!(meta["platformVersion"], "15.0.0");
    }

    /// `userAgentData.model` is the one field a page can compare directly to
    /// the UA string, so it must repeat the device the UA named.
    #[test]
    fn the_android_model_comes_from_the_user_agent() {
        let named = "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.6778.86 Mobile Safari/537.36";
        let meta = derive_user_agent_metadata(named).expect("metadata");
        assert_eq!(meta["model"], "Pixel 9");

        let old_style = "Mozilla/5.0 (Linux; U; Android 4.4.2; klte) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Mobile Safari/537.36";
        let meta = derive_user_agent_metadata(old_style).expect("metadata");
        assert_eq!(meta["model"], "klte");

        let unnamed = "Mozilla/5.0 (Linux; Android 15) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.6778.86 Mobile Safari/537.36";
        let meta = derive_user_agent_metadata(unnamed).expect("metadata");
        assert_eq!(meta["model"], "");
    }

    /// A UA too terse to parse must still produce the three-component shape a
    /// page expects, and must not report a version it cannot justify.
    #[test]
    fn unparseable_versions_fall_back_rather_than_guess() {
        // No NT token at all.
        let terse = "Mozilla/5.0 (Windows) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36";
        let meta = derive_user_agent_metadata(terse).expect("metadata");
        assert_eq!(meta["platformVersion"], "10.0.0");

        // A version with one component is padded, not rejected.
        let one = "Mozilla/5.0 (Linux; Android 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Mobile Safari/537.36";
        let meta = derive_user_agent_metadata(one).expect("metadata");
        assert_eq!(meta["platformVersion"], "9.0.0");
    }

    /// The brand versions must come from the UA, so a Chrome 133 string claims
    /// 133 in its client hints and not the parser's fallback.
    #[test]
    fn brand_versions_come_from_the_user_agent() {
        let chrome = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.6778.86 Safari/537.36";
        let meta = derive_user_agent_metadata(chrome).expect("metadata");
        assert_eq!(meta["fullVersion"], "133.0.6778.86");
        let brands = meta["brands"].as_array().expect("brands");
        assert!(brands
            .iter()
            .any(|b| b["brand"] == "Chromium" && b["version"] == "133"));
        let full = meta["fullVersionList"].as_array().expect("full versions");
        assert!(full
            .iter()
            .any(|b| b["brand"] == "Chromium" && b["version"] == "133.0.6778.86"));

        let edge = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.6778.86 Safari/537.36 Edg/133.0.2839.75";
        let meta = derive_user_agent_metadata(edge).expect("metadata");
        assert_eq!(meta["fullVersion"], "133.0.2839.75");
        let brands = meta["brands"].as_array().expect("brands");
        assert!(brands
            .iter()
            .any(|b| b["brand"] == "Microsoft Edge" && b["version"] == "133"));
    }

    /// The watch stops cleanly; there is no background task to leak when the
    /// browser it supervised goes away. The signal is enough: the task's
    /// remaining lifecycle is exercised by the e2e tab test.
    #[test]
    fn a_dropped_watch_signals_its_task() {
        let (stop, mut rx) = tokio::sync::watch::channel(false);
        let watch = OverrideWatch { stop, done: None };
        drop(watch);
        // The sender signalled before closing, so the last seen value is the
        // stop signal rather than the initial `false`.
        assert!(*rx.borrow_and_update());
    }

    /// The tolerant path accepts refusals Chrome delivers for our own earlier
    /// work — not just renderer collisions, but also dangerous-operation
    /// refusals for metadata Chrome considers unsafe on a given build.
    #[test]
    fn harmless_refusals_cover_already_in_effect_and_dangerous_operation() {
        for message in [
            "Another locale override is already in effect",
            "Another timezone override is already in effect",
            "dangerous operation", // Chrome's wording for a rejected
            // userAgentMetadata it considers unsafe for this build
            "UserAgentMetadata was rejected as a dangerous operation",
        ] {
            let e = hollow_cdp::CdpError::Protocol {
                method: "X.y".into(),
                message: message.into(),
                code: hollow_cdp::Code(None),
                data: None,
            };
            assert!(is_harmless_refusal(&e), "should be harmless: {message:?}");
        }

        for (code, message) in [
            (-32601, "'Emulation.setTimezoneOverride' wasn't found"),
            (-32001, "Session with given id not found."),
            (-32001, "No target with given id found"),
        ] {
            let e = hollow_cdp::CdpError::Protocol {
                method: "Emulation.setTimezoneOverride".into(),
                message: message.into(),
                code: hollow_cdp::Code(Some(code)),
                data: None,
            };
            assert!(
                is_harmless_refusal(&e),
                "should be harmless: code={code} {message:?}"
            );
        }

        // A genuine protocol error — malformed params, not a structural
        // refusal — is NOT harmless.
        let real = hollow_cdp::CdpError::Protocol {
            method: "X.y".into(),
            message: "Invalid parameters (code -32602)".into(),
            code: hollow_cdp::Code(Some(-32602)),
            data: None,
        };
        assert!(!is_harmless_refusal(&real));
    }

    #[test]
    fn footprint_script_folds_64bit_noise_seed_and_patches_client_rects() {
        let o = PostLaunchOverrides {
            client_rects_noise: true,
            // Upper 32 bits non-zero, lower 32 bits zero: folding keeps the upper bits.
            noise_seed: Some(0x1234_5678_0000_0000),
            ..Default::default()
        };
        let script = build_footprint_script(&o).expect("footprint script");
        assert!(script.contains("305419896")); // 0x1234_5678
        assert!(script.contains("getBoundingClientRect"));
        assert!(script.contains("getClientRects"));
        assert!(script.contains("Range.prototype"));
    }

    #[test]
    fn footprint_script_has_no_global_leaks_and_hardens_canvas_audio_and_workers() {
        let o = PostLaunchOverrides {
            hardware_concurrency: Some(8),
            canvas_noise: true,
            audio_noise: true,
            client_rects_noise: true,
            media_devices_spoof: true,
            webgl_vendor: Some("Google Inc. (NVIDIA)".into()),
            webgl_renderer: Some(
                "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)".into(),
            ),
            ..Default::default()
        };
        let script = build_footprint_script(&o).expect("footprint script");
        assert!(!script.contains("__hollowFootprintState"));
        assert!(!script.contains("__hollowNoisedSeed"));
        assert!(script.contains("toBlob"));
        assert!(script.contains("copyFromChannel"));
        assert!(script.contains("document.createElement('canvas')"));

        let worker_script = build_worker_footprint_script(&o).expect("worker footprint script");
        assert!(worker_script.contains("WorkerNavigator"));
        assert!(worker_script.contains("WebGLRenderingContext"));
        assert!(build_worker_footprint_script(&PostLaunchOverrides::default()).is_none());
    }

    #[test]
    fn footprint_script_normalizes_keyboard_fonts_navigator_and_protects_webgl_canvas() {
        let o = PostLaunchOverrides {
            user_agent: Some(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36"
                    .into(),
            ),
            canvas_noise: true,
            ..Default::default()
        };
        let script = build_footprint_script(&o).expect("UA alone triggers footprint alignment");
        assert!(script.contains("\"targetOs\":\"windows\""));
        assert!(script.contains("\"chromeMajor\":134"));
        assert!(script.contains("US_QWERTY_ENTRIES"));
        assert!(script.contains("KeyboardLayoutMap"));
        assert!(script.contains("delete Navigator.prototype.cpuPerformance"));
        assert!(script.contains("webglCanvases"));
        assert!(script.contains("OS_FONTS"));
        assert!(script.contains("offsetWidth"));
        assert!(script.contains("measureText"));
        assert!(script.contains("scrollWidth"));
        assert!(script.contains("perturbImageDataRegion"));
        assert!(script.contains("convertToBlob"));

        let worker_script = build_worker_footprint_script(&o).expect("worker script");
        assert!(worker_script.contains("delete WorkerNavigator.prototype.cpuPerformance"));
        assert!(worker_script.contains("convertToBlob"));
    }

    #[test]
    fn canvas_noise_is_idempotent_and_font_probes_align_with_target_os() {
        let Ok(node_check) = std::process::Command::new("node").arg("--version").output() else {
            return;
        };
        if !node_check.status.success() {
            return;
        }
        let o = PostLaunchOverrides {
            user_agent: Some(
                "Mozilla/5.0 (Linux; Android 14; SM-S911B) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.7680.178 Mobile Safari/537.36"
                    .into(),
            ),
            canvas_noise: true,
            client_rects_noise: true,
            noise_seed: Some(0xdead_beef_cafe_1234),
            ..Default::default()
        };
        let page_script = build_footprint_script(&o).expect("page script");
        let worker_script = build_worker_footprint_script(&o).expect("worker script");

        let harness = format!(
            r#"
const assert = require('node:assert/strict');
const vm = require('node:vm');

// Syntax-check both scripts first
new vm.Script({page_json});
new vm.Script({worker_json});

class FakeDOMRect {{
  constructor(x = 0, y = 0, width = 0, height = 0) {{
    this.x = x; this.y = y; this.width = width; this.height = height;
  }}
}}
class FakeTextMetrics {{}}
class FakeCanvasRenderingContext2D {{
  constructor(canvas) {{
    this.canvas = canvas;
    this.font = '10px sans-serif';
  }}
  drawImage(src) {{
    this.canvas._buf = new Uint8ClampedArray(src._buf);
  }}
  getImageData(sx, sy, sw, sh) {{
    const out = new Uint8ClampedArray(sw * sh * 4);
    for (let y = 0; y < sh; y++) {{
      for (let x = 0; x < sw; x++) {{
        const si = ((sy + y) * this.canvas.width + (sx + x)) * 4;
        const di = (y * sw + x) * 4;
        out[di] = this.canvas._buf[si];
        out[di + 1] = this.canvas._buf[si + 1];
        out[di + 2] = this.canvas._buf[si + 2];
        out[di + 3] = this.canvas._buf[si + 3];
      }}
    }}
    return {{ data: out, width: sw, height: sh }};
  }}
  putImageData(img, dx, dy, dirtyX = 0, dirtyY = 0, dirtyW = img.width, dirtyH = img.height) {{
    for (let y = dirtyY; y < dirtyY + dirtyH; y++) {{
      for (let x = dirtyX; x < dirtyX + dirtyW; x++) {{
        const si = (y * img.width + x) * 4;
        const ti = ((dy + y) * this.canvas.width + (dx + x)) * 4;
        this.canvas._buf[ti] = img.data[si];
        this.canvas._buf[ti + 1] = img.data[si + 1];
        this.canvas._buf[ti + 2] = img.data[si + 2];
        this.canvas._buf[ti + 3] = img.data[si + 3];
      }}
    }}
  }}
  measureText(txt) {{
    // Simulate macOS host where Monaco/Helvetica Neue exist natively (width 118)
    // and Roboto does NOT exist natively (falls back to monospace = 100).
    const f = this.font.toLowerCase();
    const w = (f.includes('monaco') || f.includes('helvetica neue')) ? 118 : 100;
    const m = Object.create(FakeTextMetrics.prototype);
    m.width = w;
    m.actualBoundingBoxRight = w;
    return m;
  }}
}}
class FakeHTMLCanvasElement {{
  constructor(w = 64, h = 16) {{
    this.width = w;
    this.height = h;
    this._buf = new Uint8ClampedArray(w * h * 4);
    this._ctx = null;
  }}
  getContext(t) {{
    if (t === '2d') {{
      if (!this._ctx) this._ctx = new FakeCanvasRenderingContext2D(this);
      return this._ctx;
    }}
    return null;
  }}
  toDataURL() {{
    return Buffer.from(this._buf).toString('base64');
  }}
}}
class FakeFontFaceSet {{
  check(q) {{
    return q.toLowerCase().includes('monaco') || q.toLowerCase().includes('courier');
  }}
  *[Symbol.iterator]() {{}}
}}
class FakeElement {{
  constructor() {{
    this.style = {{ fontFamily: '' }};
    this.childElementCount = 0;
  }}
  getBoundingClientRect() {{
    const ff = this.style.fontFamily.toLowerCase();
    const w = ff.includes('monaco') ? 118 : 100;
    return new FakeDOMRect(0, 0, w, 20);
  }}
  getClientRects() {{ return [this.getBoundingClientRect()]; }}
}}
class FakeHTMLElement extends FakeElement {{
  get offsetWidth() {{ return this.style.fontFamily.toLowerCase().includes('monaco') ? 118 : 100; }}
  get offsetHeight() {{ return 20; }}
}}
class FakeNavigator {{}}

const win = {{
  Object, Array, Promise, Map, WeakMap, WeakSet, Set, Proxy, Reflect, Number, String, Boolean, Math, Function,
  DOMRect: FakeDOMRect,
  TextMetrics: FakeTextMetrics,
  CanvasRenderingContext2D: FakeCanvasRenderingContext2D,
  HTMLCanvasElement: FakeHTMLCanvasElement,
  FontFaceSet: FakeFontFaceSet,
  Element: FakeElement,
  HTMLElement: FakeHTMLElement,
  Navigator: FakeNavigator,
  navigator: Object.create(FakeNavigator.prototype),
  document: {{
    fonts: new FakeFontFaceSet(),
    createElement(tag) {{
      if (tag === 'canvas') return new FakeHTMLCanvasElement(64, 16);
      return new FakeHTMLElement();
    }}
  }}
}};
win.window = win;
win.globalThis = win;
vm.runInNewContext({page_json}, win);

// 1. Blank transparent canvas must remain 100% zeroed on both getImageData and toDataURL
const blank = new FakeHTMLCanvasElement(64, 16);
const bctx = blank.getContext('2d');
const blankImg = bctx.getImageData(0, 0, 64, 16);
assert.equal(blankImg.data.every((v) => v === 0), true, 'blank canvas must not be dirtied');
assert.equal(blank.toDataURL(), Buffer.alloc(64 * 16 * 4, 0).toString('base64'));

// 2. Solid opaque fillRect must remain 100% untouched
const solid = new FakeHTMLCanvasElement(64, 16);
for (let i = 0; i < solid._buf.length; i += 4) {{
  solid._buf[i] = 120; solid._buf[i + 1] = 180; solid._buf[i + 2] = 60; solid._buf[i + 3] = 255;
}}
const sctx = solid.getContext('2d');
assert.equal(Buffer.from(sctx.getImageData(0, 0, 64, 16).data).toString('base64'), solid.toDataURL());

// 3. Anti-aliased scene: toDataURL, full getImageData, 1x1 sub-getImageData, and 2nd-canvas re-read must ALL match 100%!
const scene = new FakeHTMLCanvasElement(64, 16);
const rawCopy = new Uint8ClampedArray(64 * 16 * 4);
for (let y = 0; y < 16; y++) {{
  for (let x = 0; x < 64; x++) {{
    const i = (y * 64 + x) * 4;
    // Create opaque gradient + semi-transparent glyph borders
    const a = (x % 7 === 6) ? 140 : 255;
    const r = (x * 11 + y * 5) & 0xff;
    const g = (x * 7 + y * 13) & 0xff;
    const b = (x * 3 + y * 17) & 0xff;
    scene._buf[i] = rawCopy[i] = r;
    scene._buf[i + 1] = rawCopy[i + 1] = g;
    scene._buf[i + 2] = rawCopy[i + 2] = b;
    scene._buf[i + 3] = rawCopy[i + 3] = a;
  }}
}}
const ctx = scene.getContext('2d');
const fullImg = ctx.getImageData(0, 0, 64, 16);
assert.notEqual(Buffer.from(fullImg.data).toString('base64'), Buffer.from(rawCopy).toString('base64'), 'edges must be perturbed');
assert.equal(Buffer.from(fullImg.data).toString('base64'), scene.toDataURL(), 'getImageData and toDataURL must match byte-for-byte');

// Check 1x1 sub-region reads across all pixels
for (let y = 0; y < 16; y++) {{
  for (let x = 0; x < 64; x++) {{
    const px = ctx.getImageData(x, y, 1, 1).data;
    const fi = (y * 64 + x) * 4;
    assert.equal(px[0], fullImg.data[fi]);
    assert.equal(px[1], fullImg.data[fi + 1]);
    assert.equal(px[2], fullImg.data[fi + 2]);
    assert.equal(px[3], fullImg.data[fi + 3]);
  }}
}}

// Check idempotency when toDataURL() is decoded onto a 2nd canvas and read again via getImageData / toDataURL
const canvas2 = new FakeHTMLCanvasElement(64, 16);
canvas2._buf = new Uint8ClampedArray(Buffer.from(scene.toDataURL(), 'base64'));
const ctx2 = canvas2.getContext('2d');
assert.equal(Buffer.from(ctx2.getImageData(0, 0, 64, 16).data).toString('base64'), scene.toDataURL(), 're-reading decoded PNG must be 100% idempotent');
assert.equal(canvas2.toDataURL(), scene.toDataURL(), '2nd toDataURL must be 100% idempotent');

// 4. Font probing: macOS Monaco/Helvetica Neue must collapse to fallback (100), Android Roboto must diverge (> 100)
ctx.font = '72px "Monaco", monospace';
assert.equal(ctx.measureText('mmmmmmmmmmlli').width, 100, 'Monaco hidden in measureText');
assert.equal(ctx.font, '72px "Monaco", monospace', 'ctx.font restored');

ctx.font = '72px "Roboto", monospace';
assert.equal(ctx.measureText('mmmmmmmmmmlli').width > 100, true, 'Roboto synthesized on Android');

assert.equal(win.document.fonts.check('12px "Monaco", monospace'), false, 'Monaco hidden in FontFaceSet.check');
assert.equal(win.document.fonts.check('12px "Roboto", monospace'), true, 'Roboto present in FontFaceSet.check');

const probeEl = new FakeHTMLElement();
probeEl.style.fontFamily = '"Monaco", monospace';
assert.equal(probeEl.offsetWidth, 100, 'Monaco hidden in offsetWidth');
probeEl.style.fontFamily = '"Roboto", monospace';
assert.equal(probeEl.offsetWidth > 100, true, 'Roboto synthesized in offsetWidth');
"#,
            page_json = serde_json::to_string(&page_script).unwrap(),
            worker_json = serde_json::to_string(&worker_script).unwrap(),
        );

        let out = std::process::Command::new("node")
            .arg("-e")
            .arg(&harness)
            .output()
            .expect("run node");
        assert!(
            out.status.success(),
            "node VM verification failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn webgpu_profiles_webui_filter_and_js_footprint_hardening_invariants() {
        assert!(is_internal_webui_url("chrome://newtab/"));
        assert!(is_internal_webui_url("chrome-untrusted://ntp-microsoft/"));
        assert!(is_internal_webui_url(
            "devtools://devtools/bundled/inspector.html"
        ));
        assert!(is_internal_webui_url(
            "chrome-extension://abcdef/sidepanel.html"
        ));
        assert!(!is_internal_webui_url("https://example.com/"));
        assert!(!is_internal_webui_url("about:blank"));

        assert_eq!(
            derive_webgpu_profile(Some("NVIDIA"), Some("GeForce GTX 1660 Ti"), Some("windows")),
            ("nvidia", "turing")
        );
        assert_eq!(
            derive_webgpu_profile(Some("NVIDIA"), Some("GeForce RTX 2080"), Some("windows")),
            ("nvidia", "turing")
        );
        assert_eq!(
            derive_webgpu_profile(Some("NVIDIA"), Some("GeForce RTX 4080"), Some("windows")),
            ("nvidia", "ada")
        );
        assert_eq!(
            derive_webgpu_profile(Some("AMD"), Some("AMD Radeon RX 6700 XT"), Some("linux")),
            ("amd", "rdna-2")
        );
        assert_eq!(
            derive_webgpu_profile(Some("AMD"), Some("AMD Radeon RX Vega 64"), Some("windows")),
            ("amd", "gcn-5")
        );
        assert_eq!(
            derive_webgpu_profile(
                Some("Intel"),
                Some("Intel(R) UHD Graphics 630"),
                Some("windows")
            ),
            ("intel", "gen-9")
        );
        assert_eq!(
            derive_webgpu_profile(
                Some("Intel"),
                Some("Intel(R) Arc(TM) A770 Graphics"),
                Some("windows")
            ),
            ("intel", "xe-lpg")
        );

        let Ok(node_check) = std::process::Command::new("node").arg("--version").output() else {
            return;
        };
        if !node_check.status.success() {
            return;
        }

        let android_ua = "Mozilla/5.0 (Linux; Android 14; SM-S911B) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.7680.178 Mobile Safari/537.36";
        let o_android = PostLaunchOverrides {
            user_agent: Some(android_ua.into()),
            accept_languages: Some("de-DE,de;q=0.9,en-US;q=0.8".into()),
            hardware_concurrency: Some(8),
            screen_width: Some(412),
            screen_height: Some(915),
            audio_noise: true,
            media_devices_spoof: true,
            noise_seed: Some(0x1357_2468_ace0_bdf1),
            ..Default::default()
        };
        let page_android = build_footprint_script(&o_android).expect("android page script");
        let worker_android =
            build_worker_footprint_script(&o_android).expect("android worker script");

        let ios_ua = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Mobile/15E148 Safari/604.1";
        let o_ios = PostLaunchOverrides {
            user_agent: Some(ios_ua.into()),
            screen_width: Some(390),
            screen_height: Some(844),
            ..Default::default()
        };
        let page_ios = build_footprint_script(&o_ios).expect("ios page script");
        let worker_ios = build_worker_footprint_script(&o_ios).expect("ios worker script");

        let harness = format!(
            r#"
const assert = require('node:assert/strict');
const vm = require('node:vm');

(async () => {{
  // 1. Receiver brand check, native UA getter preservation, KeyboardLayoutMap iterator/forEach,
  //    AudioBuffer.copyFromChannel single-perturbation, MediaDevices InputDeviceInfo, and mobile outerWidth.
  class FakeNavigator {{}}
  const nativeUaGetter = function userAgent() {{
    if (!(this instanceof FakeNavigator)) throw new TypeError('Illegal invocation');
    return {android_ua_json};
  }};
  const nativePlatformGetter = function platform() {{
    if (!(this instanceof FakeNavigator)) throw new TypeError('Illegal invocation');
    return 'Linux armv8l';
  }};
  const nativeCoresGetter = function hardwareConcurrency() {{
    if (!(this instanceof FakeNavigator)) throw new TypeError('Illegal invocation');
    return 4;
  }};
  Object.defineProperty(FakeNavigator.prototype, 'userAgent', {{ get: nativeUaGetter, enumerable: true, configurable: true }});
  Object.defineProperty(FakeNavigator.prototype, 'platform', {{ get: nativePlatformGetter, enumerable: true, configurable: true }});
  Object.defineProperty(FakeNavigator.prototype, 'hardwareConcurrency', {{ get: nativeCoresGetter, enumerable: true, configurable: true }});

  class FakeScreen {{
    get width() {{
      if (!(this instanceof FakeScreen)) throw new TypeError('Illegal invocation');
      return 1512;
    }}
    get height() {{
      if (!(this instanceof FakeScreen)) throw new TypeError('Illegal invocation');
      return 982;
    }}
  }}

  class FakeKeyboardLayoutMap {{}}
  class FakeKeyboard {{
    getLayoutMap() {{ return Promise.resolve(new FakeKeyboardLayoutMap()); }}
  }}

  class FakeMediaDeviceInfo {{}}
  class FakeInputDeviceInfo extends FakeMediaDeviceInfo {{}}
  class FakeMediaDevices {{
    enumerateDevices() {{ return Promise.resolve([]); }}
  }}

  class FakeAudioBuffer {{
    constructor(len) {{
      this.length = len;
      this._ch0 = new Float32Array(len);
      for (let i = 0; i < len; i++) this._ch0[i] = 0.25;
    }}
    getChannelData(ch) {{
      if (ch !== 0) throw new RangeError('bad channel');
      return this._ch0;
    }}
    copyFromChannel(dest, ch, startInChannel = 0) {{
      dest.set(this._ch0.subarray(startInChannel, startInChannel + dest.length));
    }}
  }}

  const win = {{
    Object, Array, Promise, Map, WeakMap, WeakSet, Set, Proxy, Reflect, Number, String, Boolean, Math, Function, Symbol, TypeError, Float32Array,
    Navigator: FakeNavigator,
    navigator: new FakeNavigator(),
    Screen: FakeScreen,
    screen: new FakeScreen(),
    Keyboard: FakeKeyboard,
    KeyboardLayoutMap: FakeKeyboardLayoutMap,
    MediaDeviceInfo: FakeMediaDeviceInfo,
    InputDeviceInfo: FakeInputDeviceInfo,
    MediaDevices: FakeMediaDevices,
    AudioBuffer: FakeAudioBuffer,
    outerWidth: 500,
    outerHeight: 982,
    devicePixelRatio: 2,
  }};
  win.window = win;
  win.globalThis = win;
  vm.runInNewContext({page_android_json}, win);

  // Navigator userAgent & platform getters are pinned unconditionally in Injected mode
  // (preventing secondary DevTools socket disconnects from reverting platform) while
  // preserving native `toString()` and receiver brand checks (`Illegal invocation`).
  assert.equal(win.navigator.userAgent, {android_ua_json});
  assert.equal(win.navigator.platform, 'Linux armv8l');
  assert.throws(() => FakeNavigator.prototype.userAgent, TypeError);
  assert.throws(() => FakeNavigator.prototype.platform, TypeError);
  assert.equal(win.Function.prototype.toString.call(Object.getOwnPropertyDescriptor(FakeNavigator.prototype, 'userAgent').get), 'function get userAgent() {{ [native code] }}');
  assert.equal(win.Function.prototype.toString.call(Object.getOwnPropertyDescriptor(FakeNavigator.prototype, 'platform').get), 'function get platform() {{ [native code] }}');

  // Overridden hardwareConcurrency returns 8 on instance and throws Illegal invocation on prototype!
  assert.equal(win.navigator.hardwareConcurrency, 8);
  assert.throws(() => FakeNavigator.prototype.hardwareConcurrency, TypeError);
  assert.equal(win.screen.width, 412);
  assert.throws(() => FakeScreen.prototype.width, TypeError);

  // Mobile outerWidth / outerHeight clamped from 500 -> 412x915
  assert.equal(win.outerWidth, 412);
  assert.equal(win.outerHeight, 915);

  // High-entropy uaFullVersion comes from meta.fullVersion
  const he = await win.navigator.userAgentData.getHighEntropyValues(['uaFullVersion', 'platformVersion']);
  assert.equal(he.uaFullVersion, '146.0.7680.178');
  assert.equal(he.platformVersion, '14.0.0');

  // KeyboardLayoutMap supports spread `[...map]` and `forEach`
  const kmap = await (new FakeKeyboard()).getLayoutMap();
  const spreadEntries = [...kmap];
  assert.equal(spreadEntries.length, kmap.size);
  assert.deepEqual(spreadEntries[0], ['Backquote', '`']);
  let seenCount = 0;
  kmap.forEach((v, k, m) => {{
    seenCount++;
    assert.equal(m, kmap);
    assert.equal(kmap.get(k), v);
  }});
  assert.equal(seenCount, kmap.size);

  // AudioBuffer.copyFromChannel matches getChannelData exactly (no double perturbation!)
  const ab = new FakeAudioBuffer(64);
  const copied1 = new Float32Array(64);
  ab.copyFromChannel(copied1, 0);
  const direct = ab.getChannelData(0);
  const copied2 = new Float32Array(64);
  ab.copyFromChannel(copied2, 0);
  assert.deepEqual(Array.from(copied1), Array.from(direct));
  assert.deepEqual(Array.from(copied2), Array.from(direct));

  // MediaDevices.enumerateDevices uses InputDeviceInfo + getCapabilities for inputs, MediaDeviceInfo for output
  const devs = await (new FakeMediaDevices()).enumerateDevices();
  assert.equal(devs.length, 3);
  assert.equal(devs[0] instanceof FakeInputDeviceInfo, true);
  assert.equal(devs[1] instanceof FakeInputDeviceInfo, true);
  assert.equal(devs[2] instanceof FakeInputDeviceInfo, false);
  assert.equal(devs[2] instanceof FakeMediaDeviceInfo, true);
  const caps = devs[0].getCapabilities();
  assert.equal(Object.getPrototypeOf(caps), win.Object.prototype);
  assert.equal(Object.keys(caps).length, 0);
  assert.equal(win.Function.prototype.toString.call(devs[0].getCapabilities), 'function getCapabilities() {{ [native code] }}');
  assert.equal(typeof devs[2].getCapabilities, 'undefined');

  // 2. Worker script sets WorkerNavigator.(userAgentData, language, languages)
  class FakeWorkerNavigator {{}}
  const workerCtx = {{
    Object, Array, Promise, WeakMap, WeakSet, Proxy, Reflect, Number, String, Boolean, Math, Function,
    WorkerNavigator: FakeWorkerNavigator,
    navigator: new FakeWorkerNavigator(),
  }};
  workerCtx.self = workerCtx;
  workerCtx.globalThis = workerCtx;
  vm.runInNewContext({worker_android_json}, workerCtx);
  assert.equal(workerCtx.navigator.language, 'de-DE');
  assert.deepEqual(Array.from(workerCtx.navigator.languages), ['de-DE', 'de', 'en-US', 'en']);
  assert.equal(workerCtx.navigator.userAgentData.platform, 'Android');
  const workerHe = await workerCtx.navigator.userAgentData.getHighEntropyValues(['uaFullVersion']);
  assert.equal(workerHe.uaFullVersion, '146.0.7680.178');

  // 3. iOS page + worker scripts delete userAgentData
  class FakeIosNavigator {{}}
  FakeIosNavigator.prototype.userAgentData = {{ platform: 'macOS' }};
  const iosWin = {{
    Object, Array, Promise, Map, WeakMap, WeakSet, Set, Proxy, Reflect, Number, String, Boolean, Math, Function,
    Navigator: FakeIosNavigator,
    navigator: new FakeIosNavigator(),
    outerWidth: 500,
    outerHeight: 900,
  }};
  iosWin.window = iosWin;
  iosWin.globalThis = iosWin;
  vm.runInNewContext({page_ios_json}, iosWin);
  assert.equal('userAgentData' in FakeIosNavigator.prototype, false);
  assert.equal(iosWin.navigator.userAgentData, undefined);
  assert.equal(iosWin.outerWidth, 390);
  assert.equal(iosWin.outerHeight, 844);

  class FakeIosWorkerNav {{}}
  FakeIosWorkerNav.prototype.userAgentData = {{ platform: 'macOS' }};
  const iosWorker = {{
    Object, Array, Promise, WeakMap, WeakSet, Proxy, Reflect, Number, String, Boolean, Math, Function,
    WorkerNavigator: FakeIosWorkerNav,
    navigator: new FakeIosWorkerNav(),
  }};
  iosWorker.self = iosWorker;
  iosWorker.globalThis = iosWorker;
  vm.runInNewContext({worker_ios_json}, iosWorker);
  assert.equal('userAgentData' in FakeIosWorkerNav.prototype, false);
}})().catch((err) => {{
  console.error(err);
  process.exit(1);
}});
"#,
            android_ua_json = serde_json::to_string(android_ua).unwrap(),
            page_android_json = serde_json::to_string(&page_android).unwrap(),
            worker_android_json = serde_json::to_string(&worker_android).unwrap(),
            page_ios_json = serde_json::to_string(&page_ios).unwrap(),
            worker_ios_json = serde_json::to_string(&worker_ios).unwrap(),
        );

        let out = std::process::Command::new("node")
            .arg("-e")
            .arg(&harness)
            .output()
            .expect("run node");
        assert!(
            out.status.success(),
            "node VM hardening check failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn native_mode_disables_footprint_script_and_maps_engine_kinds() {
        let ov = PostLaunchOverrides {
            user_agent: Some(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36"
                    .into(),
            ),
            webgl_renderer: Some("ANGLE (NVIDIA, RTX 3060, D3D11)".into()),
            canvas_noise: true,
            ..Default::default()
        };
        assert!(needs_footprint_script(&ov, OverrideMode::Injected));
        assert!(!needs_footprint_script(&ov, OverrideMode::Native));
        assert_eq!(
            OverrideMode::from_engine_kind(hollow_profile::EngineKind::Hollow),
            OverrideMode::Native
        );
        assert_eq!(
            OverrideMode::from_engine_kind(hollow_profile::EngineKind::Vendored),
            OverrideMode::Injected
        );
        assert_eq!(
            OverrideMode::from_engine_kind(hollow_profile::EngineKind::System),
            OverrideMode::Injected
        );
        assert_eq!(
            OverrideMode::Native.applied_by(&ov),
            hollow_core::FingerprintAppliedBy::Engine
        );
        assert_eq!(
            OverrideMode::Injected.applied_by(&ov),
            hollow_core::FingerprintAppliedBy::Cdp
        );
        assert_eq!(
            OverrideMode::Native.applied_by(&PostLaunchOverrides::default()),
            hollow_core::FingerprintAppliedBy::None
        );
    }

    async fn spawn_stub_cdp(
        readback_value: serde_json::Value,
    ) -> (
        String,
        std::sync::Arc<std::sync::Mutex<Vec<String>>>,
        tokio::task::JoinHandle<()>,
    ) {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let methods = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let recorded = methods.clone();
        let handle = tokio::spawn(async move {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
                return;
            };
            while let Some(Ok(msg)) = ws.next().await {
                let Message::Text(text) = msg else {
                    continue;
                };
                let req: serde_json::Value = match serde_json::from_str(&text) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                let id = req.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
                let method = req
                    .get("method")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                recorded.lock().unwrap().push(method.clone());

                let result = if method == "Runtime.evaluate" {
                    json!({ "result": { "type": "object", "value": readback_value } })
                } else {
                    json!({})
                };
                let resp = json!({ "id": id, "result": result });
                if ws.send(Message::Text(resp.to_string())).await.is_err() {
                    break;
                }
            }
        });
        (format!("ws://{addr}/devtools/page/stub"), methods, handle)
    }

    #[tokio::test]
    async fn native_mode_skips_all_cdp_overrides_and_verifies_stub_engine() {
        let ua = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                  (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36";
        let renderer = "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)";
        let ov = PostLaunchOverrides {
            user_agent: Some(ua.into()),
            accept_languages: Some("de-DE,de;q=0.9".into()),
            timezone: Some("Europe/Berlin".into()),
            geolocation: Some(hollow_core::GeolocationOverride {
                latitude: 52.52,
                longitude: 13.405,
                accuracy_metres: 30.0,
            }),
            webgl_renderer: Some(renderer.into()),
            canvas_noise: true,
            ..Default::default()
        };
        let good_readback = json!({
            "user_agent": ua,
            "ua_data_platform": "Windows",
            "ua_data_mobile": false,
            "ua_data_brands": [
                { "brand": "Not-A.Brand", "version": "99" },
                { "brand": "Chromium", "version": "146" },
                { "brand": "Google Chrome", "version": "146" }
            ],
            "webgl_renderer": renderer,
            "canvas_sample_a": "data:image/png;base64,iVBORw0KGgo=",
            "canvas_sample_b": "data:image/png;base64,iVBORw0KGgo="
        });

        let (url, methods, handle) = spawn_stub_cdp(good_readback).await;
        let client = CdpClient::connect(&url).await.unwrap();

        // 1. Native apply_overrides_with_mode sends ZERO CDP override or script commands.
        apply_overrides_with_mode(&client, &ov, OverrideMode::Native)
            .await
            .expect("native apply succeeds");
        assert!(
            methods.lock().unwrap().is_empty(),
            "native mode must send zero CDP override commands, sent {:?}",
            *methods.lock().unwrap()
        );

        // 2. verify_native reads back UA hints, WebGL renderer, and seeded canvas.
        verify_native(&client, &ov)
            .await
            .expect("matching native stub passes verification");
        assert_eq!(*methods.lock().unwrap(), vec!["Runtime.evaluate"]);

        // 3. Injected mode DOES send the full CDP override + document-start script sequence.
        apply_overrides_with_mode(&client, &ov, OverrideMode::Injected)
            .await
            .expect("injected apply succeeds");
        let sent = methods.lock().unwrap().clone();
        assert!(sent.contains(&"Emulation.setTimezoneOverride".to_string()));
        assert!(sent.contains(&"Emulation.setLocaleOverride".to_string()));
        assert!(sent.contains(&"Network.setUserAgentOverride".to_string()));
        assert!(sent.contains(&"Emulation.setGeolocationOverride".to_string()));
        assert!(sent.contains(&"Page.addScriptToEvaluateOnNewDocument".to_string()));

        client.close().await;
        let _ = handle.await;
    }

    #[tokio::test]
    async fn verify_native_fails_loudly_on_ua_webgl_or_canvas_mismatch() {
        let ua = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                  (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36";
        let renderer = "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)";
        let ov = PostLaunchOverrides {
            user_agent: Some(ua.into()),
            webgl_renderer: Some(renderer.into()),
            canvas_noise: true,
            ..Default::default()
        };

        // WebGL mismatch (e.g., host Apple M3 leaked instead of RTX 3060).
        let bad_webgl = json!({
            "user_agent": ua,
            "ua_data_platform": "Windows",
            "ua_data_mobile": false,
            "ua_data_brands": [
                { "brand": "Chromium", "version": "146" },
                { "brand": "Google Chrome", "version": "146" }
            ],
            "webgl_renderer": "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)",
            "canvas_sample_a": "data:image/png;base64,iVBORw0KGgo=",
            "canvas_sample_b": "data:image/png;base64,iVBORw0KGgo="
        });
        let (url, _, handle) = spawn_stub_cdp(bad_webgl).await;
        let client = CdpClient::connect(&url).await.unwrap();
        let err = verify_native(&client, &ov).await.unwrap_err();
        assert_eq!(err.field, "webgl_renderer");
        client.close().await;
        let _ = handle.await;

        // userAgentData platform mismatch (host macOS leaked).
        let bad_uad = NativeReadback {
            user_agent: Some(ua.into()),
            ua_data_platform: Some("macOS".into()),
            ua_data_mobile: Some(false),
            ua_data_brands: Some(vec![
                NativeUaBrand {
                    brand: "Chromium".into(),
                    version: "146".into(),
                },
                NativeUaBrand {
                    brand: "Google Chrome".into(),
                    version: "146".into(),
                },
            ]),
            webgl_renderer: Some(renderer.into()),
            canvas_sample_a: Some("data:image/png;base64,iVBORw0KGgo=".into()),
            canvas_sample_b: Some("data:image/png;base64,iVBORw0KGgo=".into()),
            ..Default::default()
        };
        assert_eq!(
            check_native_readback(&ov, &bad_uad).unwrap_err().field,
            "user_agent_data"
        );

        // Non-secure startup context (`about:blank` where `window.isSecureContext == false`):
        // Blink omits `[SecureContext] navigator.userAgentData`, so `verify_native` validates
        // `user_agent` + `navigator.platform` + `webgl_renderer` + `canvas_noise` and still
        // catches a leaked host `navigator.platform` (e.g. `"MacIntel"` on Windows profile).
        let about_blank_ok = NativeReadback {
            user_agent: Some(ua.into()),
            navigator_platform: Some("Win32".into()),
            is_secure_context: false,
            ua_data_platform: None,
            ua_data_mobile: None,
            ua_data_brands: None,
            webgl_renderer: Some(renderer.into()),
            canvas_sample_a: Some("data:image/png;base64,iVBORw0KGgo=".into()),
            canvas_sample_b: Some("data:image/png;base64,iVBORw0KGgo=".into()),
        };
        check_native_readback(&ov, &about_blank_ok)
            .expect("about:blank non-secure context with matching Win32 platform passes");

        let about_blank_leaked_mac = NativeReadback {
            navigator_platform: Some("MacIntel".into()),
            ..about_blank_ok
        };
        assert_eq!(
            check_native_readback(&ov, &about_blank_leaked_mac)
                .unwrap_err()
                .field,
            "platform"
        );

        // Non-deterministic canvas sample mismatch.
        let bad_canvas = NativeReadback {
            user_agent: Some(ua.into()),
            ua_data_platform: Some("Windows".into()),
            ua_data_mobile: Some(false),
            ua_data_brands: Some(vec![
                NativeUaBrand {
                    brand: "Chromium".into(),
                    version: "146".into(),
                },
                NativeUaBrand {
                    brand: "Google Chrome".into(),
                    version: "146".into(),
                },
            ]),
            webgl_renderer: Some(renderer.into()),
            canvas_sample_a: Some("data:image/png;base64,AAA=".into()),
            canvas_sample_b: Some("data:image/png;base64,BBB=".into()),
            ..Default::default()
        };
        assert_eq!(
            check_native_readback(&ov, &bad_canvas).unwrap_err().field,
            "canvas_noise"
        );
    }

    #[tokio::test]
    async fn iframe_skips_top_level_emulation_and_does_not_pause_nested_children() {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let calls = std::sync::Arc::new(std::sync::Mutex::new(
            Vec::<(String, serde_json::Value)>::new(),
        ));
        let recorded = calls.clone();
        let handle = tokio::spawn(async move {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
                return;
            };
            while let Some(Ok(msg)) = ws.next().await {
                let Message::Text(text) = msg else { continue };
                let Ok(req) = serde_json::from_str::<serde_json::Value>(&text) else {
                    continue;
                };
                let id = req.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
                let method = req
                    .get("method")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
                recorded.lock().unwrap().push((method, params));
                let resp = json!({ "id": id, "result": {} });
                if ws.send(Message::Text(resp.to_string())).await.is_err() {
                    break;
                }
            }
        });

        let client = CdpClient::connect(&format!("ws://{addr}/devtools/browser/stub"))
            .await
            .unwrap();
        let mobile_ov = PostLaunchOverrides {
            user_agent: Some(
                "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 \
                 (KHTML, like Gecko) Chrome/146.0.7680.31 Mobile Safari/537.36"
                    .into(),
            ),
            accept_languages: Some("en-US,en;q=0.9".into()),
            timezone: Some("America/New_York".into()),
            screen_width: Some(412),
            screen_height: Some(915),
            hardware_concurrency: Some(8),
            ..Default::default()
        };

        // 1. Cross-origin OOPIF target must NOT receive top-level-only emulation commands
        //    and must set `waitForDebuggerOnStart: false` for nested targets.
        let iframe_attach = json!({
            "sessionId": "sess-oopif",
            "targetInfo": {
                "targetId": "tgt-oopif",
                "type": "iframe",
                "url": "https://widget.example.test/challenge"
            },
            "waitingForDebugger": true
        });
        apply_to_attached(
            &client,
            &mobile_ov,
            OverrideMode::Injected,
            None,
            None,
            iframe_attach,
            None,
        )
        .await;

        let iframe_calls = calls.lock().unwrap().clone();
        let iframe_methods: Vec<&str> = iframe_calls.iter().map(|(m, _)| m.as_str()).collect();
        assert!(
            !iframe_methods.contains(&"Emulation.setDeviceMetricsOverride"),
            "OOPIF iframe must never receive Emulation.setDeviceMetricsOverride: {iframe_methods:?}"
        );
        assert!(
            !iframe_methods.contains(&"Emulation.setTouchEmulationEnabled"),
            "OOPIF iframe must never receive Emulation.setTouchEmulationEnabled: {iframe_methods:?}"
        );
        assert!(
            !iframe_methods.contains(&"Runtime.enable"),
            "OOPIF iframe must never receive Runtime.enable: {iframe_methods:?}"
        );
        let auto_attach_params = iframe_calls
            .iter()
            .find(|(m, _)| m == "Target.setAutoAttach")
            .map(|(_, p)| p)
            .expect("iframe registers Target.setAutoAttach");
        assert_eq!(
            auto_attach_params.get("waitForDebuggerOnStart"),
            Some(&json!(false)),
            "nested iframe Target.setAutoAttach must not pause nested targets"
        );
        assert!(iframe_methods.contains(&"Runtime.runIfWaitingForDebugger"));

        // 2. Top-level mobile page DOES still receive device metrics & touch emulation.
        calls.lock().unwrap().clear();
        let page_attach = json!({
            "sessionId": "sess-page",
            "targetInfo": {
                "targetId": "tgt-page",
                "type": "page",
                "url": "https://site.example.test/"
            },
            "waitingForDebugger": true
        });
        apply_to_attached(
            &client,
            &mobile_ov,
            OverrideMode::Injected,
            None,
            None,
            page_attach,
            None,
        )
        .await;
        let page_methods: Vec<String> = calls
            .lock()
            .unwrap()
            .iter()
            .map(|(m, _)| m.clone())
            .collect();
        assert!(page_methods.contains(&"Emulation.setDeviceMetricsOverride".to_string()));
        assert!(page_methods.contains(&"Emulation.setTouchEmulationEnabled".to_string()));
        assert!(!page_methods.contains(&"Runtime.enable".to_string()));

        // 3. SharedWorker & ServiceWorker release `Runtime.runIfWaitingForDebugger` FIRST
        //    so paused workers never deadlock on CDP commands sent before release.
        for worker_kind in ["shared_worker", "service_worker"] {
            calls.lock().unwrap().clear();
            let worker_attach = json!({
                "sessionId": format!("sess-{worker_kind}"),
                "targetInfo": {
                    "targetId": format!("tgt-{worker_kind}"),
                    "type": worker_kind,
                    "url": "https://widget.example.test/sw.js"
                },
                "waitingForDebugger": true
            });
            apply_to_attached(
                &client,
                &mobile_ov,
                OverrideMode::Injected,
                None,
                None,
                worker_attach,
                None,
            )
            .await;
            let worker_methods: Vec<String> = calls
                .lock()
                .unwrap()
                .iter()
                .map(|(m, _)| m.clone())
                .collect();
            assert_eq!(
                worker_methods.first().map(String::as_str),
                Some("Runtime.runIfWaitingForDebugger"),
                "{worker_kind} must release debugger before any override command: {worker_methods:?}"
            );
            assert!(!worker_methods.contains(&"Emulation.setTimezoneOverride".to_string()));
            assert!(!worker_methods.contains(&"Emulation.setDeviceMetricsOverride".to_string()));
            assert!(!worker_methods.contains(&"Runtime.enable".to_string()));
        }

        client.close().await;
        let _ = handle.await;
    }

    #[test]
    fn footprint_script_guards_cross_origin_iframes_and_shadow_dom_widgets() {
        let win_ua = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                      (KHTML, like Gecko) Chrome/146.0.7680.31 Safari/537.36";
        let ov = PostLaunchOverrides {
            user_agent: Some(win_ua.into()),
            hardware_concurrency: Some(8),
            device_memory: Some(8),
            screen_width: Some(1920),
            screen_height: Some(1080),
            ..Default::default()
        };
        let script = build_footprint_script(&ov).expect("footprint script");
        let harness = format!(
            r#"
const vm = require('vm');
const assert = require('assert');

(() => {{
  class FakeNavigator {{
    get hardwareConcurrency() {{ return 4; }}
  }}
  class FakeDOMRect {{
    constructor(x, y, w, h) {{ this.x = x; this.y = y; this.width = w; this.height = h; }}
  }}
  class FakeElement {{
    constructor(tag, root, ff) {{
      this.tagName = tag;
      this._root = root;
      this.childElementCount = 0;
      this.styleMutations = 0;
      let _ff = ff;
      const self = this;
      this.style = {{
        get fontFamily() {{ return _ff; }},
        set fontFamily(v) {{ self.styleMutations++; _ff = v; }}
      }};
    }}
    getRootNode() {{ return this._root; }}
    getBoundingClientRect() {{ return new FakeDOMRect(0, 0, 120, 24); }}
  }}
  class FakeHTMLElement extends FakeElement {{
    get offsetWidth() {{ return 120; }}
    get offsetHeight() {{ return 24; }}
  }}
  class FakeHTMLIFrameElement {{
    constructor(doc, win) {{ this._doc = doc; this._win = win; }}
    get contentDocument() {{ return this._doc; }}
    get contentWindow() {{ return this._win; }}
  }}

  const doc = {{ fonts: [] }};
  const win = {{
    Object, Array, Promise, Map, WeakMap, WeakSet, Set, Proxy, Reflect, Number, String, Boolean, Math, Function, Symbol, TypeError,
    document: doc,
    Navigator: FakeNavigator,
    navigator: new FakeNavigator(),
    Element: FakeElement,
    HTMLElement: FakeHTMLElement,
    HTMLIFrameElement: FakeHTMLIFrameElement,
    DOMRect: FakeDOMRect,
  }};
  win.window = win;
  win.globalThis = win;
  vm.runInNewContext({script_json}, win);

  // 1. Cross-origin iframe: contentDocument === null and contentWindow throws SecurityError
  //    on ANY property read. Reading iframe.contentWindow must never touch properties on cw.
  let crossOriginTouches = 0;
  const xoriginWindow = new Proxy({{}}, {{
    get(_t, prop) {{
      crossOriginTouches++;
      throw new Error(`SecurityError: blocked cross-origin property ${{String(prop)}}`);
    }}
  }});
  const xoriginIframe = new FakeHTMLIFrameElement(null, xoriginWindow);
  assert.strictEqual(xoriginIframe.contentWindow, xoriginWindow);
  assert.strictEqual(crossOriginTouches, 0, 'cross-origin contentWindow must never be probed');

  // 2. Same-origin iframe: contentDocument.defaultView === cw -> realm IS patched!
  class ChildNav {{
    get hardwareConcurrency() {{ return 4; }}
  }}
  const childWin = {{
    Object, Array, Promise, Map, WeakMap, WeakSet, Set, Proxy, Reflect, Number, String, Boolean, Math, Function, Symbol, TypeError,
    Navigator: ChildNav,
    navigator: new ChildNav(),
  }};
  const sameOriginIframe = new FakeHTMLIFrameElement({{ defaultView: childWin }}, childWin);
  assert.strictEqual(sameOriginIframe.contentWindow, childWin);
  assert.strictEqual(childWin.navigator.hardwareConcurrency, 8);

  // 3. Shadow DOM element and interactive widget tags must NEVER have style.fontFamily mutated
  //    when offsetWidth or getBoundingClientRect() is queried.
  const shadowRoot = {{ host: {{}} }};
  const shadowSpan = new FakeHTMLElement('SPAN', shadowRoot, '"CustomWidgetFont", sans-serif');
  assert.strictEqual(shadowSpan.offsetWidth, 120);
  shadowSpan.getBoundingClientRect();
  assert.strictEqual(shadowSpan.styleMutations, 0, 'Shadow DOM element style must not be mutated');

  const inputEl = new FakeHTMLElement('INPUT', doc, '"CustomWidgetFont", sans-serif');
  assert.strictEqual(inputEl.offsetWidth, 120);
  inputEl.getBoundingClientRect();
  assert.strictEqual(inputEl.styleMutations, 0, 'Interactive INPUT style must not be mutated');

  // 4. Plain light-DOM font probe span STILL gets font-allowlist measurement.
  const probeSpan = new FakeHTMLElement('SPAN', doc, '"NotAWindowsFont", sans-serif');
  assert.strictEqual(probeSpan.offsetWidth, 120);
  assert.ok(probeSpan.styleMutations >= 2, 'Light-DOM font probe should measure fallback');
}})();
"#,
            script_json = serde_json::to_string(&script).unwrap(),
        );
        let out = std::process::Command::new("node")
            .arg("-e")
            .arg(&harness)
            .output()
            .expect("run node");
        assert!(
            out.status.success(),
            "node VM cross-origin/shadow-dom guard check failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
