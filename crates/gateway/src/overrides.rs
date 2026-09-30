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
//! what a fingerprinting page looks for, so [`supervise_overrides`] keeps a
//! browser-level watcher that applies the same set to each page and iframe as
//! it appears, and the [`OverrideWatch`] it returns is held by whatever owns
//! the browser, for exactly as long as the browser lives.
//!
//! New targets are attached with `waitForDebuggerOnStart`, so the overrides
//! land *before* the target's first navigation rather than racing it, and are
//! released (`Runtime.runIfWaitingForDebugger`) once they have.

use hollow_cdp::CdpClient;
use hollow_core::PostLaunchOverrides;
use serde_json::json;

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
    apply_via(client, None, overrides, false).await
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
        // `setUserAgentOverride` replaces the whole identity, so a field left
        // out of the params keeps Chrome's current value rather than becoming
        // empty. Both keys are always present when languages are set, because
        // omitting `acceptLanguage` here would undo the locale override above.
        let mut params = json!({});
        if let Some(ua) = &overrides.user_agent {
            params["userAgent"] = json!(ua);
            let platform = derive_platform(ua);
            if !platform.is_empty() {
                params["platform"] = json!(platform);
            }
            if let Some(metadata) = derive_user_agent_metadata(ua) {
                params["userAgentMetadata"] = metadata;
            }
        }
        if let Some(langs) = &overrides.accept_languages {
            params["acceptLanguage"] = json!(langs);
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
        if let Err(e) = send_via(client, session, "Emulation.setUserAgentOverride", params).await {
            tracing::debug!(error = %e, "the renderer-side user agent alias did not land");
        }
    }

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

/// Watches a browser for targets that appear later, and overrides each one.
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
pub async fn supervise_overrides(
    port: u16,
    overrides: &PostLaunchOverrides,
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
    let task_client = client.clone();
    tokio::spawn(async move {
        loop {
            let ev = tokio::select! {
                ev = events.recv() => match ev {
                    Some(e) => e,
                    // The connection is gone; nothing left to watch.
                    None => break,
                },
                _ = stop_rx.changed() => break,
            };
            apply_to_attached(&task_client, &supervised, ev.params).await;
        }
        // Closing rather than merely dropping: the reader task holds the socket
        // half open until the remote closes, and a browser that outlives the
        // watch (stop, then a late relaunch on the same port) would otherwise
        // keep this connection - and its auto-attach - quietly alive.
        task_client.close().await;
    });

    Ok(OverrideWatch { stop })
}

/// Overrides one newly attached target, then releases it.
async fn apply_to_attached(
    client: &CdpClient,
    overrides: &PostLaunchOverrides,
    params: serde_json::Value,
) {
    let Some(session) = params.get("sessionId").and_then(|s| s.as_str()) else {
        return;
    };
    let kind = params
        .pointer("/targetInfo/type")
        .and_then(|t| t.as_str())
        .unwrap_or_default();

    // Pages and out-of-process iframes carry a `navigator` a page can read;
    // workers and the browser's own plumbing do not, so only these two pay
    // the round trips. Tolerant mode: a target that shares a renderer with
    // one we already overridden may refuse a duplicate override, and that
    // refusal is the state we wanted.
    if kind == "page" || kind == "iframe" {
        if let Err(e) = apply_via(client, Some(session), overrides, true).await {
            tracing::warn!(
                session,
                error = %e,
                "could not apply the profile's overrides to a new target"
            );
        }
    }

    // A target attached with `waitForDebuggerOnStart` is paused until this
    // lands. It goes to every attached target, not only pages: a service
    // worker left waiting would stall the page that asked for it.
    if let Err(e) = client
        .send_in_session(session, "Runtime.runIfWaitingForDebugger", json!({}))
        .await
    {
        tracing::debug!(session, error = %e, "could not release a waiting target");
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

    // The GREASE brand is deliberately a fixed constant rather than derived:
    // its spelling rotates per Chrome major, and inventing a mapping would let
    // the brands list claim an exact build the rest of the string never named.
    // "Not_A Brand";v="24" is the current-era value and matches the shipped
    // presets; the brands *versions* below come from the UA itself.
    if let Some(pos) = ua.find("Edg/") {
        let ver_str = ua[pos + 4..]
            .split_whitespace()
            .next()
            .unwrap_or("131.0.0.0");
        let major = ver_str.split('.').next().unwrap_or("131");
        brands.push(json!({ "brand": "Microsoft Edge", "version": major }));
        brands.push(json!({ "brand": "Chromium", "version": major }));
        brands.push(json!({ "brand": "Not_A Brand", "version": "24" }));
        full_versions.push(json!({ "brand": "Microsoft Edge", "version": ver_str }));
        full_versions.push(json!({ "brand": "Chromium", "version": ver_str }));
        full_versions.push(json!({ "brand": "Not_A Brand", "version": "24.0.0.0" }));
    } else if let Some(pos) = ua.find("Chrome/") {
        let ver_str = ua[pos + 7..]
            .split_whitespace()
            .next()
            .unwrap_or("131.0.0.0");
        let major = ver_str.split('.').next().unwrap_or("131");
        brands.push(json!({ "brand": "Google Chrome", "version": major }));
        brands.push(json!({ "brand": "Chromium", "version": major }));
        brands.push(json!({ "brand": "Not_A Brand", "version": "24" }));
        full_versions.push(json!({ "brand": "Google Chrome", "version": ver_str }));
        full_versions.push(json!({ "brand": "Chromium", "version": ver_str }));
        full_versions.push(json!({ "brand": "Not_A Brand", "version": "24.0.0.0" }));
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
}
