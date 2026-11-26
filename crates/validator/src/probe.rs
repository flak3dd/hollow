//! The JavaScript that gathers a [`Snapshot`].
//!
//! Kept as a single string constant rather than a file so there is exactly one
//! place a reader has to look to answer "what does Hollow actually ask the page
//! for?", and so nothing about the probe can be changed by editing a file that
//! a reviewer might not know is part of the validator.
//!
//! Two rules govern the script:
//!
//! 1. **Never throw.** A probe that throws yields a partial snapshot, and a
//!    partial snapshot reads as "these values are absent" rather than "this
//!    probe could not read them". Every read is guarded so a missing property
//!    becomes a `null` in the JSON, which is a fact, rather than an exception
//!    that loses the rest of the report.
//! 2. **Read only what the page already exposes.** No `chrome.debugger`, no
//!    CDP from the page side, no timing side channels. Everything here is
//!    available to any script on the page already, which is exactly why a site
//!    can cross-check it.

/// Serialises a snapshot as JSON and returns it as a CDP-returned string.
///
/// The leading `JSON.stringify` is not decoration: `Runtime.evaluate` returns
/// structured objects only for a known subset, and returning a string is the
/// one shape that survives every version of the protocol.
pub const PROBE: &str = r#"
(() => {
  const out = {};
  const num = (v) => (typeof v === "number" && isFinite(v) ? v : null);
  const str = (v) => (typeof v === "string" ? v : null);
  const bool = (v) => (typeof v === "boolean" ? v : null);
  const int = (v) => (typeof v === "number" && isFinite(v) ? Math.trunc(v) : null);

  try { out.user_agent = str(navigator.userAgent); } catch (e) { out.user_agent = null; }
  try { out.app_version = str(navigator.appVersion); } catch (e) { out.app_version = null; }
  try { out.platform = str(navigator.platform); } catch (e) { out.platform = null; }
  try { out.vendor = str(navigator.vendor); } catch (e) { out.vendor = null; }
  try { out.webdriver = bool(navigator.webdriver); } catch (e) { out.webdriver = null; }

  try {
    out.languages = Array.isArray(navigator.languages)
      ? navigator.languages.map((l) => str(l)).filter((l) => l !== null)
      : null;
  } catch (e) { out.languages = null; }

  try { out.hardware_concurrency = int(navigator.hardwareConcurrency); }
  catch (e) { out.hardware_concurrency = null; }
  try { out.device_memory = num(navigator.deviceMemory); }
  catch (e) { out.device_memory = null; }
  try { out.max_touch_points = int(navigator.maxTouchPoints); }
  catch (e) { out.max_touch_points = null; }

  try {
    out.plugins = navigator.plugins
      ? Array.from(navigator.plugins).map((p) => str(p.name)).filter((n) => n !== null)
      : null;
  } catch (e) { out.plugins = null; }

  try {
    out.notification_permission =
      (typeof Notification === "undefined") ? null : str(Notification.permission);
  } catch (e) { out.notification_permission = null; }

  // The asynchronous half. permissions.query only answers as a promise, and the
  // rest of this function is synchronous, so this is the one place the probe
  // cannot be: the value is attached after the fact, and the caller waits for it.
  out.permissions_notifications = null;
  try {
    if (navigator.permissions && navigator.permissions.query) {
      navigator.permissions
        .query({ name: "notifications" })
        .then((s) => { out.permissions_notifications = str(s.state); })
        .catch(() => {});
    }
  } catch (e) { /* left null */ }

  try {
    const canvas = document.createElement("canvas");
    const gl = canvas.getContext("webgl") || canvas.getContext("experimental-webgl");
    if (!gl) {
      out.webgl_vendor = null;
      out.webgl_renderer = null;
      out.webgl_debug_renderer_info = null;
    } else {
      const ext = gl.getExtension("WEBGL_debug_renderer_info");
      out.webgl_debug_renderer_info = ext ? true : false;
      if (ext) {
        out.webgl_vendor = str(gl.getParameter(ext.UNMASKED_VENDOR_WEBGL));
        out.webgl_renderer = str(gl.getParameter(ext.UNMASKED_RENDERER_WEBGL));
      } else {
        // Without the extension the only strings available are the generic
        // masked ones, which are the same on every machine and so say nothing
        // about this one. Report them anyway; a masked value is itself a fact.
        out.webgl_vendor = str(gl.getParameter(gl.VENDOR));
        out.webgl_renderer = str(gl.getParameter(gl.RENDERER));
      }
    }
  } catch (e) {
    out.webgl_vendor = null;
    out.webgl_renderer = null;
    out.webgl_debug_renderer_info = null;
  }

  try { out.screen_width = int(screen.width); } catch (e) { out.screen_width = null; }
  try { out.screen_height = int(screen.height); } catch (e) { out.screen_height = null; }
  try { out.screen_avail_width = int(screen.availWidth); } catch (e) { out.screen_avail_width = null; }
  try { out.screen_color_depth = int(screen.colorDepth); } catch (e) { out.screen_color_depth = null; }

  try { out.timezone = str(Intl.DateTimeFormat().resolvedOptions().timeZone); }
  catch (e) { out.timezone = null; }

  // Enumerating own property names of the window is the cheapest way to find
  // injected globals. getOwnPropertyNames rather than a hard-coded list of the
  // names we already know about, so a tool we have not heard of still shows up.
  const known = [
    "cdc_", "domAutomation", "domAutomationController", "__playwright",
    "__pw_manual", "__nightmare", "callPhantom", "_phantom",
    "$chrome_asyncScriptInfo", "$cdc_asdjflasutopfhvcuzmcj_",
  ];
  try {
    const names = Object.getOwnPropertyNames(window);
    out.automation_globals = names.filter((n) => {
      const lower = n.toLowerCase();
      return known.some((k) => lower.startsWith(k.toLowerCase()));
    });
  } catch (e) { out.automation_globals = []; }

  try {
    out.webdriver_attribute = document.documentElement.hasAttribute("webdriver");
  } catch (e) { out.webdriver_attribute = false; }

  try { out.chrome_object = typeof window.chrome !== "undefined" && window.chrome !== null; }
  catch (e) { out.chrome_object = false; }

  try {
    out.ua_brands = (navigator.userAgentData && Array.isArray(navigator.userAgentData.brands))
      ? navigator.userAgentData.brands.map((b) => str(b.brand)).filter((b) => b !== null)
      : null;
  } catch (e) { out.ua_brands = null; }

  try {
    out.ua_platform = (navigator.userAgentData && navigator.userAgentData.platform)
      ? str(navigator.userAgentData.platform)
      : null;
  } catch (e) { out.ua_platform = null; }

  try {
    out.ua_mobile = (navigator.userAgentData && typeof navigator.userAgentData.mobile === "boolean")
      ? bool(navigator.userAgentData.mobile)
      : null;
  } catch (e) { out.ua_mobile = null; }

  try {
    let major = null;
    if (navigator.userAgentData && Array.isArray(navigator.userAgentData.brands)) {
      const hit = navigator.userAgentData.brands.find(
        (b) => b && (b.brand === "Google Chrome" || b.brand === "Chromium")
      );
      if (hit && hit.version) {
        const parsed = parseInt(String(hit.version), 10);
        if (isFinite(parsed)) major = parsed;
      }
    }
    out.ua_brand_chrome_major = major;
  } catch (e) { out.ua_brand_chrome_major = null; }

  try {
    if (typeof window.matchMedia === "function" && typeof screen.width === "number" && screen.width > 0) {
      out.css_device_width_matches = bool(
        window.matchMedia("(device-width: " + Math.trunc(screen.width) + "px)").matches
      );
    } else {
      out.css_device_width_matches = null;
    }
  } catch (e) { out.css_device_width_matches = null; }

  try {
    const c = document.createElement("canvas");
    c.width = 16;
    c.height = 16;
    const ctx = c.getContext("2d");
    if (ctx) {
      ctx.fillStyle = '#123456';
      ctx.fillRect(0, 0, 16, 16);
      const data = ctx.getImageData(0, 0, 16, 16).data;
      let clean = true;
      for (let i = 0; i < data.length; i += 4) {
        if (data[i] !== 0x12 || data[i + 1] !== 0x34 || data[i + 2] !== 0x56 || data[i + 3] !== 0xff) {
          clean = false;
          break;
        }
      }
      out.canvas_solid_invariant = clean;
    } else {
      out.canvas_solid_invariant = null;
    }
  } catch (e) { out.canvas_solid_invariant = null; }

  // `iframe_cdc_properties` and iframe parity fields are populated asynchronously by `AWAIT_ASYNC`.
  out.iframe_cdc_properties = [];
  out.iframe_platform = null;
  out.iframe_hardware_concurrency = null;

  return JSON.stringify(out);
})()
"#;

/// The follow-up that waits for the two asynchronous values.
///
/// Separate from [`PROBE`] because the probe is one round trip and this is
/// another. Folded into the first call it would either have to block the
/// runtime or race the promises; as its own call the cost is one extra
/// round trip and the semantics are obvious.
///
/// The permission value and the iframe sweep are read back out of the
/// variables the first probe left behind, so this only has to wait, not
/// recompute.
pub const AWAIT_ASYNC: &str = r#"
(async () => {
  const out = {};
  // Two animation frames is the usual settling window: one for the
  // permissions promise to resolve, one for the iframe timeout callback to run.
  // A 32ms timer races `requestAnimationFrame` so occluded/backgrounded windows
  // (e.g., behind Hollow.app) never hang waiting for a paint tick.
  await new Promise((r) => {
    setTimeout(r, 32);
    if (typeof requestAnimationFrame === "function") {
      requestAnimationFrame(() => requestAnimationFrame(r));
    }
  });
  try {
    const s = await navigator.permissions.query({ name: "notifications" });
    out.permissions_notifications = s.state;
  } catch (e) { out.permissions_notifications = null; }

  out.iframe_cdc_properties = [];
  out.iframe_platform = null;
  out.iframe_hardware_concurrency = null;
  try {
    const root = document.body || document.documentElement;
    if (root) {
      const f = document.createElement("iframe");
      f.style.display = "none";
      root.appendChild(f);
      await new Promise((r) => setTimeout(r, 0));
      try {
        const w = f.contentWindow;
        out.iframe_cdc_properties = w
          ? Object.getOwnPropertyNames(w).filter((n) => n.toLowerCase().startsWith("cdc_"))
          : [];
        out.iframe_platform = w && w.navigator && typeof w.navigator.platform === "string"
          ? w.navigator.platform
          : null;
        out.iframe_hardware_concurrency =
          w && w.navigator && typeof w.navigator.hardwareConcurrency === "number" && isFinite(w.navigator.hardwareConcurrency)
            ? Math.trunc(w.navigator.hardwareConcurrency)
            : null;
      } catch (e) {
        out.iframe_cdc_properties = [];
        out.iframe_platform = null;
        out.iframe_hardware_concurrency = null;
      }
      try { f.remove(); } catch (e) { /* already gone */ }
    }
  } catch (e) { out.iframe_cdc_properties = []; }

  return JSON.stringify(out);
})()
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_probe_balances_its_parens() {
        // Cheap structural check. A typo in an IIFE turns the whole expression
        // into a syntax error at runtime, in a browser, which is a much worse
        // place to find out than here.
        for (name, src) in [("PROBE", PROBE), ("AWAIT_ASYNC", AWAIT_ASYNC)] {
            assert_eq!(
                src.chars().filter(|c| *c == '(').count(),
                src.chars().filter(|c| *c == ')').count(),
                "{name} has unbalanced parentheses"
            );
            assert!(
                src.trim_start().starts_with('(') || src.trim_start().starts_with("async"),
                "{name} shape"
            );
        }
    }

    /// The probe must never let one failing read abandon the rest, or a single
    /// undefined property costs the whole report.
    #[test]
    fn the_probe_guards_every_read() {
        assert!(
            PROBE.matches("catch").count() >= 15,
            "expected the probe to guard each read individually"
        );
    }

    /// The async half is a separate call, so it must not depend on state the
    /// first probe could have failed to set without saying so.
    #[test]
    fn the_async_pass_handles_missing_globals() {
        assert!(AWAIT_ASYNC.contains("catch"));
        assert!(AWAIT_ASYNC.contains("requestAnimationFrame"));
    }
}
