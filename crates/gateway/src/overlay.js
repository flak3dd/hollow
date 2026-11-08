/*
 * The in-page Hollow bar.
 *
 * Injected into every page of a launched profile (see `overlay.rs` for the CDP
 * side), so a task can be started from the page the user is already looking at
 * rather than by going back to the app. Two moving parts, both one-way:
 *
 *   in   `__hollowRun(JSON.stringify({task, url}))` - a CDP binding the Rust
 *        side registers. It is a function on `window`, put there by the
 *        browser, and it carries the text out of the page without a network
 *        call: no fetch, no origin, no token in the page.
 *   out  `window.__hollowOverlayStatus({ok, message})` - called by the Rust
 *        side once the task is accepted or refused, so the bar can say which.
 *
 * # Two rules this file follows because a page is hostile ground
 *
 * 1. **No `innerHTML`, no interpolated text.** Everything is `textContent`,
 *    and every value that came from outside is a string.
 * 2. **Styles are set through CSSOM, not markup.** A page with
 *    `style-src 'self'` blocks inline `style` attributes and `<style>`
 *    elements; `element.style.setProperty()` is not subject to that check, so
 *    the bar looks the same on a CSP-strict site as on any other.
 *
 * The host element is a shadow root, so a page's `div { display: none }` or
 * `input { width: 100% }` cannot reach inside. `all: initial` on the host
 * keeps the page's inheritance from reaching the wrapper either.
 */
(function () {
  "use strict";

  // Replaced by `overlay::script`. `label` is the profile name, already
  // JSON-encoded by the Rust side.
  var CONFIG = /*__HOLLOW_OVERLAY_CONFIG__*/ { label: "Agent" };

  if (window.__hollowBarInstalled) return;
  window.__hollowBarInstalled = true;

  var HOST_ID = "__hollow_agent_bar";
  var TEXT = "#e8eaef";
  var DIM = "#9aa3b2";
  var ACCENT = "#6ea8fe";
  var BAD = "#e0736f";

  function style(el, props) {
    for (var k in props) {
      if (Object.prototype.hasOwnProperty.call(props, k)) el.style.setProperty(k, props[k]);
    }
    return el;
  }

  function button(text, props) {
    var b = style(document.createElement("button"), {
      font: "inherit",
      cursor: "pointer",
      border: "1px solid #2a2f3a",
      background: "#1c2029",
      color: TEXT,
      "border-radius": "7px",
      padding: "5px 10px",
    });
    for (var k in props) {
      if (Object.prototype.hasOwnProperty.call(props, k)) b.style.setProperty(k, props[k]);
    }
    b.type = "button";
    b.textContent = text;
    return b;
  }

  function build() {
    var host = document.createElement("div");
    host.id = HOST_ID;
    // Marks the whole subtree as Hollow's own chrome: page scripts are welcome
    // to look, and the observation script the agent reads a page with skips it
    // rather than offering the model its own Run button.
    host.setAttribute("data-hollow-ui", "agent-bar");
    style(host, {
      all: "initial",
      position: "fixed",
      right: "18px",
      bottom: "18px",
      "z-index": "2147483647",
      width: "min(430px, calc(100vw - 36px))",
      "text-align": "left",
      direction: "ltr",
      font: "13px/1.4 -apple-system, BlinkMacSystemFont, 'Segoe UI', system-ui, sans-serif",
      color: TEXT,
      "color-scheme": "dark",
    });

    var root = host.attachShadow({ mode: "open" });

    var panel = style(document.createElement("div"), {
      display: "flex",
      "flex-direction": "column",
      gap: "7px",
      padding: "9px 10px",
      background: "#14161c",
      border: "1px solid #2a2f3a",
      "border-radius": "11px",
      "box-shadow": "0 10px 30px rgba(0, 0, 0, .45)",
    });

    var head = style(document.createElement("div"), {
      display: "flex",
      "align-items": "center",
      gap: "7px",
      "font-size": "10px",
      "letter-spacing": ".06em",
      "text-transform": "uppercase",
      color: DIM,
    });
    var dot = style(document.createElement("span"), {
      width: "6px",
      height: "6px",
      "border-radius": "50%",
      background: ACCENT,
      flex: "0 0 auto",
    });
    var label = style(document.createElement("span"), {
      overflow: "hidden",
      "text-overflow": "ellipsis",
      "white-space": "nowrap",
    });
    label.textContent = "Hollow \u00b7 " + String(CONFIG && CONFIG.label ? CONFIG.label : "Agent");

    var spacer = style(document.createElement("span"), { flex: "1 1 auto" });
    var collapse = button("\u2013", {
      padding: "1px 7px",
      "font-size": "12px",
      "line-height": "1.2",
    });
    collapse.title = "Hide the task field";
    collapse.setAttribute("aria-label", "Hide the task field");

    head.append(dot, label, spacer, collapse);

    var row = style(document.createElement("div"), {
      display: "flex",
      gap: "6px",
      "align-items": "stretch",
    });

    var input = style(document.createElement("input"), {
      flex: "1 1 auto",
      "min-width": "0",
      font: "inherit",
      color: TEXT,
      background: "#0e1015",
      border: "1px solid #2a2f3a",
      "border-radius": "7px",
      padding: "6px 8px",
      outline: "none",
    });
    input.type = "text";
    input.id = "__hollow_task";
    input.autocomplete = "off";
    input.spellcheck = false;
    input.placeholder = "Ask the agent to do something here\u2026";
    input.setAttribute("aria-label", "Task for the agent");

    var runBtn = button("Run", {
      background: ACCENT,
      color: "#0b0d12",
      "border-color": ACCENT,
      "font-weight": "600",
    });
    runBtn.id = "__hollow_run";

    row.append(input, runBtn);

    var status = style(document.createElement("div"), {
      "font-size": "11px",
      color: DIM,
      "overflow-wrap": "anywhere",
    });
    status.id = "__hollow_status";

    panel.append(head, row, status);
    root.append(panel);

    function setStatus(message, bad) {
      status.textContent = message || "";
      status.style.setProperty("color", bad ? BAD : DIM);
    }

    function busy(on) {
      input.disabled = on;
      runBtn.disabled = on;
      runBtn.style.setProperty("opacity", on ? ".6" : "1");
      runBtn.style.setProperty("cursor", on ? "default" : "pointer");
    }

    function start() {
      var task = input.value.trim();
      if (!task) {
        setStatus("Type a task first.", true);
        input.focus();
        return;
      }
      if (typeof window.__hollowRun !== "function") {
        setStatus("Hollow is not attached to this browser.", true);
        return;
      }
      var payload = { task: task };
      try {
        var href = String(window.location.href || "");
        // A blank tab names no page worth starting on, so it is left out and
        // the agent works from wherever the browser really is.
        if (href && href.indexOf("about:") !== 0 && href.length <= 2048) payload.url = href;
      } catch (e) {
        /* a page without a usable location is not a reason to refuse a task */
      }
      busy(true);
      setStatus("Starting\u2026", false);
      try {
        window.__hollowRun(JSON.stringify(payload));
        input.value = "";
      } catch (e) {
        busy(false);
        setStatus("Hollow could not be reached: " + e, true);
      }
    }

    runBtn.addEventListener("click", start);
    input.addEventListener("keydown", function (ev) {
      if (ev.key === "Enter" && !ev.shiftKey) {
        ev.preventDefault();
        start();
      }
    });
    collapse.addEventListener("click", function () {
      var hidden = row.style.getPropertyValue("display") === "none";
      row.style.setProperty("display", hidden ? "flex" : "none");
      status.style.setProperty("display", hidden ? "block" : "none");
      collapse.textContent = hidden ? "\u2013" : "+";
      collapse.title = hidden ? "Hide the task field" : "Show the task field";
      if (hidden) input.focus();
    });

    // Called by the Rust side with the outcome of a start. Text only, so a
    // page cannot turn a message into markup.
    window.__hollowOverlayStatus = function (payload) {
      try {
        var message = payload && payload.message ? String(payload.message) : "";
        busy(false);
        setStatus(message, !!(payload && payload.ok === false));
      } catch (e) {
        /* the bar's own state is not worth throwing over */
      }
    };

    return host;
  }

  function mount() {
    if (!document.documentElement) return false;
    if (document.getElementById(HOST_ID)) return true;
    document.documentElement.append(build());
    return true;
  }

  if (!mount()) {
    document.addEventListener("DOMContentLoaded", mount, { once: true });
  }
})();

