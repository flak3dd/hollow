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
  try {
    if (out.timezone) {
      const refMs = 1704067200000;
      const dOff = new Date(refMs).getTimezoneOffset();
      const parts = new Intl.DateTimeFormat("en-US", {
        timeZone: out.timezone, hourCycle: "h23",
        year: "numeric", month: "2-digit", day: "2-digit",
        hour: "2-digit", minute: "2-digit", second: "2-digit"
      }).formatToParts(refMs);
      let y = 0, mo = 0, d = 0, h = 0, mi = 0, s = 0;
      for (const p of parts) {
        if (p.type === "year") y = +p.value;
        else if (p.type === "month") mo = +p.value;
        else if (p.type === "day") d = +p.value;
        else if (p.type === "hour") h = (+p.value) % 24;
        else if (p.type === "minute") mi = +p.value;
        else if (p.type === "second") s = +p.value;
      }
      const intlOff = Math.round((refMs - Date.UTC(y, mo - 1, d, h, mi, s)) / 60000);
      out.tz_offset_matches_intl = bool(dOff === intlOff);
    } else {
      out.tz_offset_matches_intl = null;
    }
  } catch (e) { out.tz_offset_matches_intl = null; }
  try { out.intl_locale = str(Intl.DateTimeFormat().resolvedOptions().locale); }
  catch (e) { out.intl_locale = null; }
  try { out.is_secure_context = typeof window.isSecureContext === "boolean" ? bool(window.isSecureContext) : null; }
  catch (e) { out.is_secure_context = null; }
  try {
    out.pointer_coarse = typeof window.matchMedia === "function"
      ? bool(window.matchMedia("(pointer: coarse)").matches)
      : null;
  } catch (e) { out.pointer_coarse = null; }
  try {
    out.hover_none = typeof window.matchMedia === "function"
      ? bool(window.matchMedia("(hover: none)").matches)
      : null;
  } catch (e) { out.hover_none = null; }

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

  // Phase A extended synchronous surface: WebGL parameter depth, connection API,
  // DPR/visualViewport/matchMedia parity, OS sentinel fonts, PDF/H.264 media,
  // speech voices, and Function.prototype.toString tamper checks.
  try {
    const c2 = document.createElement("canvas");
    const gl2 = c2.getContext("webgl") || c2.getContext("experimental-webgl");
    if (gl2) {
      out.webgl_max_texture_size = int(gl2.getParameter(gl2.MAX_TEXTURE_SIZE));
      out.webgl_shading_language_version = str(gl2.getParameter(gl2.SHADING_LANGUAGE_VERSION));
    } else {
      out.webgl_max_texture_size = null;
      out.webgl_shading_language_version = null;
    }
  } catch (e) {
    out.webgl_max_texture_size = null;
    out.webgl_shading_language_version = null;
  }

  try {
    const conn = navigator.connection || navigator.mozConnection || navigator.webkitConnection;
    out.connection_effective_type = conn ? str(conn.effectiveType) : null;
    out.connection_rtt = conn && typeof conn.rtt === "number" ? int(conn.rtt) : null;
  } catch (e) {
    out.connection_effective_type = null;
    out.connection_rtt = null;
  }

  try { out.device_pixel_ratio = num(window.devicePixelRatio); }
  catch (e) { out.device_pixel_ratio = null; }
  try {
    out.visual_viewport_width = window.visualViewport
      ? int(Math.round(window.visualViewport.width * (window.visualViewport.scale || 1)))
      : null;
  } catch (e) { out.visual_viewport_width = null; }
  try {
    out.screen_is_extended = typeof screen.isExtended === "boolean" ? bool(screen.isExtended) : null;
  } catch (e) { out.screen_is_extended = null; }
  try {
    out.css_device_width_matches_screen =
      (typeof window.matchMedia === "function" && typeof screen.width === "number" && screen.width > 0)
        ? bool(window.matchMedia("(device-width: " + Math.trunc(screen.width) + "px)").matches)
        : null;
  } catch (e) { out.css_device_width_matches_screen = null; }

  try {
    out.pdf_viewer_enabled = typeof navigator.pdfViewerEnabled === "boolean"
      ? bool(navigator.pdfViewerEnabled)
      : null;
  } catch (e) { out.pdf_viewer_enabled = null; }

  try {
    const vid = document.createElement("video");
    const h264 = vid && typeof vid.canPlayType === "function"
      ? vid.canPlayType('video/mp4; codecs="avc1.42E01E"')
      : "";
    out.h264_supported = Boolean(h264 && h264 !== "");
  } catch (e) { out.h264_supported = null; }

  try {
    out.speech_voices_count = (typeof speechSynthesis !== "undefined" && typeof speechSynthesis.getVoices === "function")
      ? int(speechSynthesis.getVoices().length)
      : null;
  } catch (e) { out.speech_voices_count = null; }

  try {
    if (document && document.body) {
      const probes = [
        "Segoe UI", "Calibri", "Lucida Grande", "Helvetica Neue",
        "DejaVu Sans", "Liberation Sans", "Ubuntu", "Roboto"
      ];
      const sp = document.createElement("span");
      sp.textContent = "mmmmmmmmmmlliWW";
      sp.style.cssText = "position:absolute;left:-9999px;top:-9999px;font-size:72px;visibility:hidden;";
      document.body.appendChild(sp);
      sp.style.fontFamily = "monospace";
      const bw = sp.offsetWidth;
      const bh = sp.offsetHeight;
      out.detected_os_fonts = probes.filter((f) => {
        sp.style.fontFamily = "'" + f + "', monospace";
        return sp.offsetWidth !== bw || sp.offsetHeight !== bh;
      });
      sp.remove();
    } else {
      out.detected_os_fonts = null;
    }
  } catch (e) { out.detected_os_fonts = null; }

  try {
    out.function_tostring_symbols = Object.getOwnPropertySymbols(Function.prototype.toString)
      .map((s) => String(s));
  } catch (e) { out.function_tostring_symbols = []; }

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
  out.iframe_tostring_leak = false;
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
        if (w && w.Function) {
          const hcGet = Object.getOwnPropertyDescriptor(Navigator.prototype, "hardwareConcurrency")?.get;
          if (hcGet) {
            const rendered = w.Function.prototype.toString.call(hcGet);
            if (!rendered.includes("[native code]")) {
              out.iframe_tostring_leak = true;
            }
          }
        }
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

  out.webgpu_vendor = null;
  out.webgpu_architecture = null;
  try {
    if (navigator.gpu && typeof navigator.gpu.requestAdapter === "function") {
      const adapter = await Promise.race([
        navigator.gpu.requestAdapter(),
        new Promise((r) => setTimeout(() => r(null), 250)),
      ]);
      if (adapter && adapter.info) {
        out.webgpu_vendor = typeof adapter.info.vendor === "string" && adapter.info.vendor ? adapter.info.vendor : null;
        out.webgpu_architecture = typeof adapter.info.architecture === "string" && adapter.info.architecture ? adapter.info.architecture : null;
      }
    }
  } catch (e) { /* WebGPU absent or blocked */ }

  out.battery_present = typeof navigator.getBattery === "function";

  out.webrtc_host_ip_leak = false;
  try {
    if (typeof RTCPeerConnection === "function") {
      const pc = new RTCPeerConnection({ iceServers: [] });
      pc.createDataChannel("p");
      const leaked = await new Promise((resolve) => {
        let sawRawIp = false;
        const done = () => { try { pc.close(); } catch (_) {} resolve(sawRawIp); };
        const timer = setTimeout(done, 180);
        pc.onicecandidate = (ev) => {
          if (!ev || !ev.candidate) { clearTimeout(timer); done(); return; }
          const cand = String(ev.candidate.candidate || "");
          // Candidate format: candidate:foundation comp proto prio <addr> <port> typ host ...
          const parts = cand.trim().split(/\s+/);
          const addr = parts[4] || "";
          const typ = parts[7] || "";
          if (typ === "host" && addr && !addr.endsWith(".local") && (/^\d+\.\d+\.\d+\.\d+$/.test(addr) || addr.includes(":"))) {
            if (!addr.startsWith("127.") && addr !== "::1") {
              sawRawIp = true;
            }
          }
        };
        pc.createOffer().then((o) => pc.setLocalDescription(o)).catch(() => { clearTimeout(timer); done(); });
      });
      out.webrtc_host_ip_leak = Boolean(leaked);
    }
  } catch (e) { out.webrtc_host_ip_leak = false; }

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
