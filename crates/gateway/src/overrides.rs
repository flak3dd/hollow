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

/// Whether the document-start JS footprint script should be injected.
///
/// Injects whenever a custom User-Agent or any hardware/WebGL/noise override is
/// configured so keyboard layout, OS font allowlists, and Navigator property
/// version alignment stay coherent with the profile's claimed OS and browser.
fn needs_footprint_script(overrides: &PostLaunchOverrides) -> bool {
    has_hardware_footprint(overrides) || overrides.user_agent.is_some()
}

/// Applies every override to the client's own target, reporting the first that
/// fails.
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
    apply_via(client, None, overrides, false, false).await
}

/// Applies the profile's overrides on an auxiliary CDP connection (such as the
/// agent runner or fingerprint inspector attaching to an already-supervised tab),
/// tolerating renderer-singleton refusals (`"already in effect"`).
pub async fn apply_overrides_tolerant(
    client: &CdpClient,
    overrides: &PostLaunchOverrides,
) -> Result<(), OverrideError> {
    apply_via(client, None, overrides, true, false).await
}

/// Queries Chrome's native `User-Agent` when `accept_languages` must be applied
/// without a custom UA override, since CDP `Network.setUserAgentOverride`
/// requires a non-absent `userAgent` string.
async fn native_user_agent(client: &CdpClient, session: Option<&str>) -> Option<String> {
    if let Ok(v) = send_via(client, None, "Browser.getVersion", json!({})).await {
        if let Some(ua) = v.get("userAgent").and_then(|u| u.as_str()) {
            if !ua.is_empty() {
                return Some(ua.to_string());
            }
        }
    }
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
    is_worker: bool,
) -> Result<(), OverrideError> {
    if let Some(tz) = &overrides.timezone {
        send_override(
            client,
            session,
            "Emulation.setTimezoneOverride",
            json!({ "timezoneId": tz }),
            "timezone",
            tolerant,
        )
        .await?;
    }

    let needs_user_agent = overrides.user_agent.is_some();
    let needs_languages = overrides.accept_languages.is_some();

    if needs_languages {
        send_override(
            client,
            session,
            "Emulation.setLocaleOverride",
            json!({
                "locale": primary_locale(overrides.accept_languages.as_deref().unwrap_or_default()),
            }),
            "accept_languages",
            tolerant,
        )
        .await?;
    }

    if needs_user_agent || needs_languages {
        let resolved_ua = match &overrides.user_agent {
            Some(ua) => Some(ua.clone()),
            None => native_user_agent(client, session).await,
        };
        if let Some(ua) = resolved_ua {
            let mut params = json!({ "userAgent": ua });
            if needs_user_agent {
                let platform = derive_platform(&ua);
                if !platform.is_empty() {
                    params["platform"] = json!(platform);
                }
                if let Some(metadata) = derive_user_agent_metadata(&ua) {
                    params["userAgentMetadata"] = metadata;
                }
            }
            if let Some(langs) = &overrides.accept_languages {
                params["acceptLanguage"] = json!(strip_quality_values(langs));
            }
            send_override(
                client,
                session,
                "Network.setUserAgentOverride",
                params.clone(),
                "user_agent",
                tolerant,
            )
            .await?;
            // The Emulation alias of the same override reaches the renderer's
            // `navigator` on some Chrome builds where the Network form alone does
            // not. It is the same setting, so a failure is not fatal to the
            // identity: the Network form is the one the headers depend on.
            if let Err(e) =
                send_via(client, session, "Emulation.setUserAgentOverride", params).await
            {
                tracing::debug!(error = %e, "the renderer-side user agent alias did not land");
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
            )
            .await?;
        }

        if let Some(ua) = &overrides.user_agent {
            if is_mobile_user_agent(ua) {
                let _ = send_via(
                    client,
                    session,
                    "Emulation.setTouchEmulationEnabled",
                    json!({ "enabled": true, "maxTouchPoints": 5 }),
                )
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

    if is_worker {
        if let Some(source) = build_worker_footprint_script(overrides) {
            let _ = send_via(
                client,
                session,
                "Runtime.evaluate",
                json!({ "expression": source, "returnByValue": false }),
            )
            .await;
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
) -> Result<(), OverrideError> {
    match send_via(client, session, method, params).await {
        Ok(_) => Ok(()),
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
        hollow_cdp::CdpError::Protocol { message, .. }
            if message.contains("is already in effect")
                || message.contains("dangerous operation")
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
    supervise(port, overrides, None).await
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
    let mut bindings = match tap.is_some() {
        true => Some(client.subscribe("Runtime.bindingCalled").await),
        false => None,
    };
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
    let task_client = client.clone();
    tokio::spawn(async move {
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
                    tokio::spawn(async move {
                        apply_to_attached(&c, &ov, t.as_ref(), ev.params).await;
                    });
                }
                WatchEvent::Binding(ev) => {
                    if let Some(tap) = supervised_tap.as_ref() {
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

    Ok(OverrideWatch { stop })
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
    tap: Option<&OverlayTap>,
    params: serde_json::Value,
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

    // Pages, out-of-process iframes, and workers all carry a navigator /
    // WebGL context that fingerprinting scripts inspect. Tolerant mode: a
    // target that shares a renderer with one already overridden may refuse
    // a duplicate override, and that refusal is the state we wanted.
    let is_worker = matches!(kind, "worker" | "shared_worker" | "service_worker");
    if kind == "page" || kind == "iframe" || is_worker {
        if let Err(e) = apply_via(client, Some(session), overrides, true, is_worker).await {
            tracing::warn!(
                session,
                kind,
                error = %e,
                "could not apply the profile's overrides to a new target"
            );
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
    }

    // A target attached with `waitForDebuggerOnStart` is paused until this
    // lands. It goes to every attached target, not only pages: a service
    // worker left waiting would stall the page that asked for it, and any
    // `Runtime.evaluate` sent before this would deadlock waiting for the
    // debugger release.
    if let Err(e) = client
        .send_in_session(session, "Runtime.runIfWaitingForDebugger", json!({}))
        .await
    {
        tracing::debug!(session, error = %e, "could not release a waiting target");
    }

    // Targets attached with `waitingForDebugger == true` have not started their
    // document yet, so `Page.addScriptToEvaluateOnNewDocument` registered above
    // will run automatically as soon as the document is created. Only targets
    // that were already running before `supervise` attached (`!waiting_for_debugger`)
    // need their existing document updated or reloaded.
    if !waiting_for_debugger {
        if kind == "page" || kind == "iframe" {
            if let Some(source) = build_footprint_script(overrides) {
                let _ = client
                    .send_in_session(
                        session,
                        "Runtime.evaluate",
                        json!({ "expression": source, "returnByValue": false }),
                    )
                    .await;
            }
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
        }
        let should_reload_http = kind == "page"
            && has_any(overrides)
            && (url.starts_with("http://") || url.starts_with("https://"));
        if should_reload_http {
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
            // with the newly applied HTTP overrides and no `Cache-Control` header.
            let _ = client
                .send_in_session(session, "Page.navigate", json!({ "url": url }))
                .await;
        }
    }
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
    let (platform_name, mobile, architecture, bitness) =
        if lower.contains("iphone") || lower.contains("ipad") || lower.contains("ipod") {
            ("iOS", true, "arm", "64")
        } else if lower.contains("android") {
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
        "macOS" => macos_platform_version(ua).unwrap_or_else(|| "15.0.0".into()),
        "iOS" => ios_platform_version(ua).unwrap_or_else(|| "18.1.0".into()),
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
    } else if let Some(pos) = ua.find("Chrome/") {
        let ver_str = ua[pos + 7..]
            .split_whitespace()
            .next()
            .unwrap_or("131.0.0.0");
        let major = ver_str.split('.').next().unwrap_or("131");
        let (b, fv) = greased_brand_lists("Google Chrome", major, ver_str);
        brands = b;
        full_versions = fv;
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

/// `Mac OS X 10_15_7` → `10.15.7`.
fn macos_platform_version(ua: &str) -> Option<String> {
    let rest = ua.split("Mac OS X ").nth(1)?;
    let ver = rest.split([' ', ';', ')']).next()?;
    let dotted = ver.replace('_', ".");
    if dotted.contains('.') {
        Some(pad_version(&dotted))
    } else {
        None
    }
}

/// `iPhone OS 18_3` → `18.3.0`.
fn ios_platform_version(ua: &str) -> Option<String> {
    let rest = ua.split("iPhone OS ").nth(1)?;
    let ver = rest.split([' ', ';', ')']).next()?;
    let dotted = ver.replace('_', ".");
    if dotted.contains('.') {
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
    json!({
        "userAgent": overrides.user_agent,
        "platform": platform,
        "targetOs": target_os,
        "chromeMajor": chrome_major,
        "cores": overrides.hardware_concurrency,
        "memory": overrides.device_memory,
        "touchPoints": touch_points,
        "webglVendor": overrides.webgl_vendor,
        "webglRenderer": overrides.webgl_renderer,
        "screenWidth": overrides.screen_width,
        "screenHeight": overrides.screen_height,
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
/// Returns `None` when no hardware, WebGL, noise, or User-Agent overrides are
/// enabled so an unconfigured profile injects nothing into pages.
///
/// Stores state inside the IIFE closure (and a non-enumerable symbol on
/// `Function.prototype.toString` rather than any `window` global), uses
/// concise object-method wrappers so `.prototype` is `undefined` and
/// `.name`/`.length` match V8 built-ins, protects WebGL canvases from 2D canvas
/// noise, normalizes `Keyboard.getLayoutMap` to standard 48-key US-QWERTY,
/// normalizes JS font probes to the claimed OS's stock font set, and aligns
/// `Navigator.prototype` properties with the claimed Chrome major version.
pub fn build_footprint_script(overrides: &PostLaunchOverrides) -> Option<String> {
    if !needs_footprint_script(overrides) {
        return None;
    }

    let cfg = footprint_config_json(overrides);
    Some(format!(
        r#"(() => {{
  const nextCfg = {cfg};
  const STATE_SYM = Symbol.for('v8::fp::state');
  const existing = Function.prototype.toString && Function.prototype.toString[STATE_SYM];
  if (existing && typeof existing.apply === 'function') {{
    existing.apply(nextCfg);
    return;
  }}
  const nativeToString = Function.prototype.toString;
  const cloaked = new WeakMap();
  const markNative = (fn, name) => {{
    if (typeof fn === 'function') {{
      cloaked.set(fn, `function ${{name}}() {{ [native code] }}`);
    }}
    return fn;
  }};
  const patchedToString = markNative(({{
    toString() {{
      if (typeof this === 'function' && cloaked.has(this)) {{
        return cloaked.get(this);
      }}
      return nativeToString.apply(this, arguments);
    }}
  }}).toString, 'toString');
  Object.defineProperty(Function.prototype, 'toString', {{
    value: patchedToString,
    writable: true,
    configurable: true,
    enumerable: false
  }});
  const defineGetter = (proto, prop, val) => {{
    if (!proto) return;
    const rawGetter = Object.getOwnPropertyDescriptor({{ get [prop]() {{ return val; }} }}, prop).get;
    const getter = markNative(rawGetter, `get ${{prop}}`);
    Object.defineProperty(proto, prop, {{
      get: getter,
      enumerable: true,
      configurable: true
    }});
  }};
  const noisedAudio = new WeakMap();
  const webglCanvases = new WeakSet();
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
  const state = {{
    cfg: nextCfg,
    webglPatched: false,
    canvasPatched: false,
    audioPatched: false,
    rectsPatched: false,
    mediaPatched: false,
    keyboardPatched: false,
    fontsPatched: false,
    apply(cfg) {{
      this.cfg = cfg;
      if (typeof Navigator !== 'undefined' && Navigator.prototype) {{
        if (cfg.userAgent != null) {{
          defineGetter(Navigator.prototype, 'userAgent', cfg.userAgent);
          const appVer = cfg.userAgent.startsWith('Mozilla/') ? cfg.userAgent.slice(8) : cfg.userAgent;
          defineGetter(Navigator.prototype, 'appVersion', appVer);
        }}
        if (cfg.platform != null) defineGetter(Navigator.prototype, 'platform', cfg.platform);
        if (cfg.cores != null) defineGetter(Navigator.prototype, 'hardwareConcurrency', cfg.cores);
        if (cfg.memory != null) defineGetter(Navigator.prototype, 'deviceMemory', cfg.memory);
        if (cfg.touchPoints != null) defineGetter(Navigator.prototype, 'maxTouchPoints', cfg.touchPoints);
        if (cfg.chromeMajor != null && cfg.chromeMajor < 150) {{
          try {{ delete Navigator.prototype.cpuPerformance; }} catch (_) {{}}
        }}
        if (cfg.chromeMajor != null && cfg.chromeMajor < 132) {{
          try {{ delete Navigator.prototype.devicePosture; }} catch (_) {{}}
        }}
      }}
      if (!this.keyboardPatched && typeof Keyboard !== 'undefined' && Keyboard.prototype && typeof Keyboard.prototype.getLayoutMap === 'function') {{
        this.keyboardPatched = true;
        const wrappedGetLayoutMap = markNative(({{
          getLayoutMap() {{
            const backing = new Map(US_QWERTY_ENTRIES);
            const proto = (typeof KeyboardLayoutMap !== 'undefined' && KeyboardLayoutMap.prototype)
              ? KeyboardLayoutMap.prototype
              : Object.prototype;
            const view = Object.create(proto);
            Object.defineProperties(view, {{
              size: {{
                get: markNative(Object.getOwnPropertyDescriptor({{ get size() {{ return backing.size; }} }}, 'size').get, 'get size'),
                enumerable: true,
                configurable: true
              }},
              get: {{
                value: markNative(({{ get(k) {{ return backing.get(k); }} }}).get, 'get'),
                writable: true, enumerable: false, configurable: true
              }},
              has: {{
                value: markNative(({{ has(k) {{ return backing.has(k); }} }}).has, 'has'),
                writable: true, enumerable: false, configurable: true
              }},
              keys: {{
                value: markNative(({{ keys() {{ return backing.keys(); }} }}).keys, 'keys'),
                writable: true, enumerable: false, configurable: true
              }},
              values: {{
                value: markNative(({{ values() {{ return backing.values(); }} }}).values, 'values'),
                writable: true, enumerable: false, configurable: true
              }},
              entries: {{
                value: markNative(({{ entries() {{ return backing.entries(); }} }}).entries, 'entries'),
                writable: true, enumerable: false, configurable: true
              }},
              forEach: {{
                value: markNative(({{
                  forEach(cb, thisArg) {{
                    backing.forEach((v, k) => cb.call(thisArg, v, k, view));
                  }}
                }}).forEach, 'forEach'),
                writable: true, enumerable: false, configurable: true
              }},
              [Symbol.iterator]: {{
                value: markNative(({{ [Symbol.iterator]() {{ return backing.entries(); }} }})[Symbol.iterator], 'entries'),
                writable: true, enumerable: false, configurable: true
              }}
            }});
            return Promise.resolve(view);
          }}
        }}).getLayoutMap, 'getLayoutMap');
        Object.defineProperty(Keyboard.prototype, 'getLayoutMap', {{
          value: wrappedGetLayoutMap,
          writable: true,
          configurable: true
        }});
      }}
      if (!this.fontsPatched && (cfg.targetOs === 'windows' || cfg.targetOs === 'macos') && typeof HTMLElement !== 'undefined' && HTMLElement.prototype) {{
        this.fontsPatched = true;
        const wDesc = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'offsetWidth');
        const hDesc = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'offsetHeight');
        if (wDesc && typeof wDesc.get === 'function' && hDesc && typeof hDesc.get === 'function') {{
          const origW = wDesc.get;
          const origH = hDesc.get;
          let inMeasure = false;
          const parseProbe = (el) => {{
            if (!el || !el.style || el.childElementCount !== 0) return null;
            const ff = el.style.fontFamily;
            if (!ff || ff.indexOf(',') === -1) return null;
            const parts = ff.split(',');
            if (parts.length !== 2) return null;
            const fallback = parts[1].trim().toLowerCase();
            if (!GENERIC_FONTS.has(fallback)) return null;
            const candidate = parts[0].trim().replace(/^['"]|['"]$/g, '').trim().toLowerCase();
            if (!candidate || GENERIC_FONTS.has(candidate)) return null;
            return {{ ff, candidate, fallback }};
          }};
          const isLoadedWebFont = (candidate) => {{
            try {{
              if (typeof document !== 'undefined' && document.fonts) {{
                for (const face of document.fonts) {{
                  if (face && face.status === 'loaded') {{
                    const fam = String(face.family || '').replace(/^['"]|['"]$/g, '').trim().toLowerCase();
                    if (fam === candidate) return true;
                  }}
                }}
              }}
            }} catch (_) {{}}
            return false;
          }};
          const measureDim = (el, origGetter, isWidth) => {{
            if (inMeasure) return origGetter.call(el);
            const os = state.cfg.targetOs;
            const allow = os && OS_FONTS[os];
            if (!allow) return origGetter.call(el);
            const probe = parseProbe(el);
            if (!probe || isLoadedWebFont(probe.candidate)) return origGetter.call(el);
            inMeasure = true;
            try {{
              const allowed = allow.has(probe.candidate);
              if (!allowed) {{
                el.style.fontFamily = probe.fallback;
                const base = origGetter.call(el);
                el.style.fontFamily = probe.ff;
                return base;
              }}
              const actual = origGetter.call(el);
              if (os === 'windows' && isWidth) {{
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
              inMeasure = false;
            }}
          }};
          Object.defineProperty(HTMLElement.prototype, 'offsetWidth', {{
            get: markNative(Object.getOwnPropertyDescriptor({{
              get offsetWidth() {{ return measureDim(this, origW, true); }}
            }}, 'offsetWidth').get, 'get offsetWidth'),
            enumerable: true,
            configurable: true
          }});
          Object.defineProperty(HTMLElement.prototype, 'offsetHeight', {{
            get: markNative(Object.getOwnPropertyDescriptor({{
              get offsetHeight() {{ return measureDim(this, origH, false); }}
            }}, 'offsetHeight').get, 'get offsetHeight'),
            enumerable: true,
            configurable: true
          }});
        }}
        if (typeof FontFaceSet !== 'undefined' && FontFaceSet.prototype && typeof FontFaceSet.prototype.check === 'function') {{
          const origCheck = FontFaceSet.prototype.check;
          Object.defineProperty(FontFaceSet.prototype, 'check', {{
            value: markNative(({{
              check(font, text) {{
                const os = state.cfg.targetOs;
                const allow = os && OS_FONTS[os];
                if (allow && typeof font === 'string') {{
                  const m = font.match(/(?:^|\s)(?:"([^"]+)"|'([^']+)'|([A-Za-z][A-Za-z0-9 -]+))$/);
                  const fam = (m && (m[1] || m[2] || m[3]) || '').trim().toLowerCase();
                  if (fam && !GENERIC_FONTS.has(fam)) {{
                    return allow.has(fam);
                  }}
                }}
                return origCheck.apply(this, arguments);
              }}
            }}).check, 'check'),
            writable: true,
            configurable: true
          }});
        }}
      }}
      if (typeof NetworkInformation !== 'undefined' && NetworkInformation.prototype) {{
        defineGetter(NetworkInformation.prototype, 'downlink', 10);
        defineGetter(NetworkInformation.prototype, 'effectiveType', '4g');
        defineGetter(NetworkInformation.prototype, 'rtt', 50);
        defineGetter(NetworkInformation.prototype, 'saveData', false);
      }}
      if ((cfg.screenWidth != null || cfg.screenHeight != null) && typeof Screen !== 'undefined' && Screen.prototype) {{
        const sw = cfg.screenWidth != null ? cfg.screenWidth : window.screen.width;
        const sh = cfg.screenHeight != null ? cfg.screenHeight : window.screen.height;
        const ah = Math.max(100, sh - (cfg.taskbarInset || 0));
        defineGetter(Screen.prototype, 'width', sw);
        defineGetter(Screen.prototype, 'height', sh);
        defineGetter(Screen.prototype, 'availWidth', sw);
        defineGetter(Screen.prototype, 'availHeight', ah);
        defineGetter(Screen.prototype, 'availTop', 0);
        defineGetter(Screen.prototype, 'availLeft', 0);
        defineGetter(Screen.prototype, 'colorDepth', 24);
        defineGetter(Screen.prototype, 'pixelDepth', 24);
        defineGetter(window, 'screenX', 0);
        defineGetter(window, 'screenY', 0);
        defineGetter(window, 'screenLeft', 0);
        defineGetter(window, 'screenTop', 0);
      }}
      if (!this.webglPatched && (cfg.webglVendor != null || cfg.webglRenderer != null)) {{
        this.webglPatched = true;
        const patchWebGL = (proto) => {{
          if (!proto || typeof proto.getParameter !== 'function') return;
          const orig = proto.getParameter;
          const wrapped = markNative(({{
            getParameter(pname) {{
              const c = state.cfg;
              if (pname === 37445 && c.webglVendor != null) return c.webglVendor;
              if (pname === 37446 && c.webglRenderer != null) return c.webglRenderer;
              return orig.apply(this, arguments);
            }}
          }}).getParameter, 'getParameter');
          Object.defineProperty(proto, 'getParameter', {{
            value: wrapped,
            writable: true,
            configurable: true
          }});
        }};
        if (typeof WebGLRenderingContext !== 'undefined') patchWebGL(WebGLRenderingContext.prototype);
        if (typeof WebGL2RenderingContext !== 'undefined') patchWebGL(WebGL2RenderingContext.prototype);
      }}
      if (!this.canvasPatched && cfg.canvasNoise && typeof CanvasRenderingContext2D !== 'undefined') {{
        this.canvasPatched = true;
        if (typeof HTMLCanvasElement !== 'undefined' && typeof HTMLCanvasElement.prototype.getContext === 'function') {{
          const origGetContext = HTMLCanvasElement.prototype.getContext;
          Object.defineProperty(HTMLCanvasElement.prototype, 'getContext', {{
            value: markNative(({{
              getContext(type) {{
                const res = origGetContext.apply(this, arguments);
                if (res && typeof type === 'string' && type.toLowerCase().indexOf('webgl') !== -1) {{
                  webglCanvases.add(this);
                }}
                return res;
              }}
            }}).getContext, 'getContext'),
            writable: true,
            configurable: true
          }});
        }}
        const origGetImageData = CanvasRenderingContext2D.prototype.getImageData;
        const perturbImageData = (img) => {{
          const c = state.cfg;
          if (!c.canvasNoise || !img || !img.data || img.data.length < 4) return img;
          let s = (c.seed >>> 0) || 0x9e3779b9;
          const step = Math.max(4, ((s & 0x3f) + 8) * 4);
          for (let i = 0; i < img.data.length; i += step) {{
            s ^= s << 13; s ^= s >>> 17; s ^= s << 5;
            img.data[i] = (img.data[i] ^ (s & 1)) & 0xff;
          }}
          return img;
        }};
        const wrappedGetImageData = markNative(({{
          getImageData(sx, sy, sw, sh) {{
            return perturbImageData(origGetImageData.apply(this, arguments));
          }}
        }}).getImageData, 'getImageData');
        Object.defineProperty(CanvasRenderingContext2D.prototype, 'getImageData', {{
          value: wrappedGetImageData,
          writable: true,
          configurable: true
        }});
        const cloneNoisedCanvas = (sourceCanvas) => {{
          if (!sourceCanvas || webglCanvases.has(sourceCanvas) || sourceCanvas.width <= 0 || sourceCanvas.height <= 0 || typeof document === 'undefined') return null;
          try {{
            const clone = document.createElement('canvas');
            clone.width = sourceCanvas.width;
            clone.height = sourceCanvas.height;
            const cctx = clone.getContext('2d');
            if (!cctx) return null;
            cctx.drawImage(sourceCanvas, 0, 0);
            const w = Math.min(clone.width, 16);
            const h = Math.min(clone.height, 16);
            const img = origGetImageData.call(cctx, 0, 0, w, h);
            perturbImageData(img);
            cctx.putImageData(img, 0, 0);
            return clone;
          }} catch (_) {{
            return null;
          }}
        }};
        if (typeof HTMLCanvasElement !== 'undefined') {{
          const origToDataURL = HTMLCanvasElement.prototype.toDataURL;
          const wrappedToDataURL = markNative(({{
            toDataURL() {{
              if (state.cfg.canvasNoise && !webglCanvases.has(this)) {{
                const clone = cloneNoisedCanvas(this);
                if (clone) return origToDataURL.apply(clone, arguments);
              }}
              return origToDataURL.apply(this, arguments);
            }}
          }}).toDataURL, 'toDataURL');
          Object.defineProperty(HTMLCanvasElement.prototype, 'toDataURL', {{
            value: wrappedToDataURL,
            writable: true,
            configurable: true
          }});
          if (typeof HTMLCanvasElement.prototype.toBlob === 'function') {{
            const origToBlob = HTMLCanvasElement.prototype.toBlob;
            const wrappedToBlob = markNative(({{
              toBlob(callback) {{
                if (state.cfg.canvasNoise && !webglCanvases.has(this)) {{
                  const clone = cloneNoisedCanvas(this);
                  if (clone) return origToBlob.apply(clone, arguments);
                }}
                return origToBlob.apply(this, arguments);
              }}
            }}).toBlob, 'toBlob');
            Object.defineProperty(HTMLCanvasElement.prototype, 'toBlob', {{
              value: wrappedToBlob,
              writable: true,
              configurable: true
            }});
          }}
        }}
      }}
      if (!this.audioPatched && cfg.audioNoise && typeof AudioBuffer !== 'undefined' && AudioBuffer.prototype) {{
        this.audioPatched = true;
        const perturbAudio = (buf) => {{
          const c = state.cfg;
          if (!c.audioNoise || !buf || !buf.length || noisedAudio.get(buf) === c.seed) return buf;
          noisedAudio.set(buf, c.seed);
          let s = (c.seed >>> 0) || 0x9e3779b9;
          const step = Math.max(1, (s & 0x1f) + 7);
          for (let i = 0; i < buf.length; i += step) {{
            s ^= s << 13; s ^= s >>> 17; s ^= s << 5;
            buf[i] += ((s & 0x0f) - 8) * 1e-7;
          }}
          return buf;
        }};
        const origGetChannelData = AudioBuffer.prototype.getChannelData;
        const wrappedGetChannelData = markNative(({{
          getChannelData(channel) {{
            return perturbAudio(origGetChannelData.apply(this, arguments));
          }}
        }}).getChannelData, 'getChannelData');
        Object.defineProperty(AudioBuffer.prototype, 'getChannelData', {{
          value: wrappedGetChannelData,
          writable: true,
          configurable: true
        }});
        if (typeof AudioBuffer.prototype.copyFromChannel === 'function') {{
          const origCopyFrom = AudioBuffer.prototype.copyFromChannel;
          const wrappedCopyFrom = markNative(({{
            copyFromChannel(destination, channelNumber) {{
              origCopyFrom.apply(this, arguments);
              perturbAudio(destination);
            }}
          }}).copyFromChannel, 'copyFromChannel');
          Object.defineProperty(AudioBuffer.prototype, 'copyFromChannel', {{
            value: wrappedCopyFrom,
            writable: true,
            configurable: true
          }});
        }}
      }}
      if (!this.rectsPatched && cfg.clientRectsNoise && typeof Element !== 'undefined' && typeof DOMRect !== 'undefined') {{
        this.rectsPatched = true;
        const perturbRect = (r) => {{
          const c = state.cfg;
          if (!c.clientRectsNoise || !r || (r.width === 0 && r.height === 0)) return r;
          const delta = (((c.seed & 0xff) - 128) || 7) * 1e-6;
          return new DOMRect(r.x + delta, r.y + delta, r.width + delta, r.height + delta);
        }};
        const patchRects = (proto) => {{
          if (!proto) return;
          if (typeof proto.getBoundingClientRect === 'function') {{
            const origBCR = proto.getBoundingClientRect;
            const wrappedBCR = markNative(({{
              getBoundingClientRect() {{
                return perturbRect(origBCR.apply(this, arguments));
              }}
            }}).getBoundingClientRect, 'getBoundingClientRect');
            Object.defineProperty(proto, 'getBoundingClientRect', {{
              value: wrappedBCR,
              writable: true,
              configurable: true
            }});
          }}
          if (typeof proto.getClientRects === 'function') {{
            const origCR = proto.getClientRects;
            const wrappedCR = markNative(({{
              getClientRects() {{
                const list = origCR.apply(this, arguments);
                if (!state.cfg.clientRectsNoise || !list || !list.length) return list;
                const rects = [];
                for (let i = 0; i < list.length; i++) {{
                  rects.push(perturbRect(list[i]));
                }}
                const fakeProto = typeof DOMRectList !== 'undefined' ? DOMRectList.prototype : Array.prototype;
                const fakeList = Object.create(fakeProto);
                for (let i = 0; i < rects.length; i++) {{
                  Object.defineProperty(fakeList, i, {{ value: rects[i], enumerable: true, configurable: true }});
                }}
                const lenDesc = Object.getOwnPropertyDescriptor({{ get length() {{ return rects.length; }} }}, 'length');
                Object.defineProperty(fakeList, 'length', {{
                  get: markNative(lenDesc.get, 'get length'),
                  enumerable: true,
                  configurable: true
                }});
                Object.defineProperty(fakeList, 'item', {{
                  value: markNative(({{ item(index) {{ return rects[index >>> 0] || null; }} }}).item, 'item'),
                  enumerable: true,
                  configurable: true
                }});
                if (typeof Symbol !== 'undefined' && Symbol.iterator) {{
                  Object.defineProperty(fakeList, Symbol.iterator, {{
                    value: markNative(({{ [Symbol.iterator]() {{ return rects[Symbol.iterator](); }} }})[Symbol.iterator], 'values'),
                    enumerable: false,
                    configurable: true
                  }});
                }}
                return fakeList;
              }}
            }}).getClientRects, 'getClientRects');
            Object.defineProperty(proto, 'getClientRects', {{
              value: wrappedCR,
              writable: true,
              configurable: true
            }});
          }}
        }};
        patchRects(Element.prototype);
        if (typeof Range !== 'undefined') patchRects(Range.prototype);
      }}
      if (!this.mediaPatched && cfg.mediaDevicesSpoof && typeof MediaDevices !== 'undefined' && MediaDevices.prototype) {{
        this.mediaPatched = true;
        const origEnumerate = MediaDevices.prototype.enumerateDevices;
        const wrappedEnumerate = markNative(({{
          enumerateDevices() {{
            const c = state.cfg;
            if (!c.mediaDevicesSpoof) return origEnumerate.apply(this, arguments);
            const mkDevice = (kind) => {{
              const proto = (typeof MediaDeviceInfo !== 'undefined' && MediaDeviceInfo.prototype) ? MediaDeviceInfo.prototype : Object.prototype;
              const obj = Object.create(proto);
              Object.defineProperties(obj, {{
                deviceId: {{ value: '', enumerable: true }},
                kind: {{ value: kind, enumerable: true }},
                label: {{ value: '', enumerable: true }},
                groupId: {{ value: '', enumerable: true }},
                toJSON: {{
                  value: markNative(({{
                    toJSON() {{
                      return {{ deviceId: '', kind, label: '', groupId: '' }};
                    }}
                  }}).toJSON, 'toJSON'),
                  enumerable: false
                }}
              }});
              return obj;
            }};
            return Promise.resolve([
              mkDevice('audioinput'),
              mkDevice('videoinput'),
              mkDevice('audiooutput')
            ]);
          }}
        }}).enumerateDevices, 'enumerateDevices');
        Object.defineProperty(MediaDevices.prototype, 'enumerateDevices', {{
          value: wrappedEnumerate,
          writable: true,
          configurable: true
        }});
      }}
    }}
  }};
  Object.defineProperty(patchedToString, STATE_SYM, {{
    value: state,
    configurable: true,
    enumerable: false,
    writable: false
  }});
  state.apply(nextCfg);
}})();"#
    ))
}

/// Builds a worker-safe footprint script (`WorkerNavigator` and `OffscreenCanvas`
/// WebGL) evaluated in Dedicated, Shared, and Service Worker contexts.
pub fn build_worker_footprint_script(overrides: &PostLaunchOverrides) -> Option<String> {
    if !needs_footprint_script(overrides) {
        return None;
    }
    let cfg = footprint_config_json(overrides);
    Some(format!(
        r#"(() => {{
  const cfg = {cfg};
  const nativeToString = Function.prototype.toString;
  const cloaked = new WeakMap();
  const markNative = (fn, name) => {{
    if (typeof fn === 'function') cloaked.set(fn, `function ${{name}}() {{ [native code] }}`);
    return fn;
  }};
  const patchedToString = markNative(({{
    toString() {{
      if (typeof this === 'function' && cloaked.has(this)) return cloaked.get(this);
      return nativeToString.apply(this, arguments);
    }}
  }}).toString, 'toString');
  Object.defineProperty(Function.prototype, 'toString', {{
    value: patchedToString,
    writable: true,
    configurable: true,
    enumerable: false
  }});
  const defineGetter = (proto, prop, val) => {{
    if (!proto) return;
    const rawGetter = Object.getOwnPropertyDescriptor({{ get [prop]() {{ return val; }} }}, prop).get;
    Object.defineProperty(proto, prop, {{
      get: markNative(rawGetter, `get ${{prop}}`),
      enumerable: true,
      configurable: true
    }});
  }};
  if (typeof WorkerNavigator !== 'undefined' && WorkerNavigator.prototype) {{
    if (cfg.userAgent != null) {{
      defineGetter(WorkerNavigator.prototype, 'userAgent', cfg.userAgent);
      const appVer = cfg.userAgent.startsWith('Mozilla/') ? cfg.userAgent.slice(8) : cfg.userAgent;
      defineGetter(WorkerNavigator.prototype, 'appVersion', appVer);
    }}
    if (cfg.platform != null) defineGetter(WorkerNavigator.prototype, 'platform', cfg.platform);
    if (cfg.cores != null) defineGetter(WorkerNavigator.prototype, 'hardwareConcurrency', cfg.cores);
    if (cfg.memory != null) defineGetter(WorkerNavigator.prototype, 'deviceMemory', cfg.memory);
    if (cfg.chromeMajor != null && cfg.chromeMajor < 150) {{
      try {{ delete WorkerNavigator.prototype.cpuPerformance; }} catch (_) {{}}
    }}
  }}
  if (cfg.webglVendor != null || cfg.webglRenderer != null) {{
    const patchGL = (proto) => {{
      if (!proto || typeof proto.getParameter !== 'function') return;
      const orig = proto.getParameter;
      Object.defineProperty(proto, 'getParameter', {{
        value: markNative(({{
          getParameter(pname) {{
            if (pname === 37445 && cfg.webglVendor != null) return cfg.webglVendor;
            if (pname === 37446 && cfg.webglRenderer != null) return cfg.webglRenderer;
            return orig.apply(this, arguments);
          }}
        }}).getParameter, 'getParameter'),
        writable: true,
        configurable: true
      }});
    }};
    if (typeof WebGLRenderingContext !== 'undefined') patchGL(WebGLRenderingContext.prototype);
    if (typeof WebGL2RenderingContext !== 'undefined') patchGL(WebGL2RenderingContext.prototype);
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

        // macOS: the underscore form becomes dotted.
        let mac = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.6778.86 Safari/537.36";
        let meta = derive_user_agent_metadata(mac).expect("metadata");
        assert_eq!(meta["platformVersion"], "10.15.7");

        // iOS: "iPhone OS 18_3" becomes 18.3.0.
        let iphone = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.3 Mobile/15E148 Safari/604.1";
        let meta = derive_user_agent_metadata(iphone).expect("metadata");
        assert_eq!(meta["platformVersion"], "18.3.0");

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
        let watch = OverrideWatch { stop };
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

        let worker_script = build_worker_footprint_script(&o).expect("worker script");
        assert!(worker_script.contains("delete WorkerNavigator.prototype.cpuPerformance"));
    }
}
