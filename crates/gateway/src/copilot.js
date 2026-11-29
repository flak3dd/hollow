/*
 * Hollow Browser — Calm Isolated-World Co-Pilot (`worldName: "hollow_agent_ui"`).
 *
 * Enforces the 6 Hard Calm-Browser Ceilings:
 * 1. Pixel Budget ("Zero at Rest, Two at Peak"): Surface Arbiter caps viewport
 *    chrome to at most 1 Capsule Slot + 1 Focal Anchor, and evicts the in-page
 *    capsule whenever the `⌘⇧A` Side Panel is open (`sidepanelOpen`).
 * 2. Mode Mutex: 4 mutually exclusive states (`passive | summoned | driving | staged`).
 *    During `driving`, selection pills, `"✦ fill"` badges, and ambient sentinels mute.
 * 3. Diff-Density Ceiling: `1..=3` staged fields render inline translucent ghost
 *    overlays; `4+` fields collapse into one summary bar; Hide-on-Scroll drops
 *    floating anchors to `opacity: 0` during scroll and re-anchors `120 ms` later.
 * 4. Input Sovereignty: Zero `tabindex` injected into page DOM; `⌘K` yields to
 *    editable/code-editor focus (`⌘⇧K` always summons); `⌃Space` triggers `"✦ fill"`;
 *    `⌘Z` undoes applied field batches via native setters; LIFO `Escape` stack.
 * 5. Calm Ambient Sentinels: Event-driven (`invalid` / dirty form), 15-min per-origin
 *    cooldown, fixed system-authored copy only, auto-muted after 2 dismissals.
 * 6. Presence Dial (`whisper | co_pilot | cockpit`): `whisper` default has `0 px`
 *    at rest and no unsolicited hover icons or ambient chips.
 */
(function () {
  "use strict";

  try {
    if (window !== window.top) return;
  } catch (_) {
    return;
  }

  var CONFIG = /*__HOLLOW_COPILOT_CONFIG__*/ {
    profileId: "",
    label: "Profile",
    presence: "whisper",
    vaultAliases: [],
    recentPrompts: [],
  };

  if (window.__hollowCopilotInstalled) return;
  window.__hollowCopilotInstalled = true;

  var AMBIENT_COOLDOWN_MS = 15 * 60 * 1000;

  var state = {
    presence: String(CONFIG.presence || "whisper"),
    sidepanelOpen: false,
    paletteOpen: false,
    pickingElement: false,
    snippingRegion: false,
    recording: false,
    recordedSteps: [],
    pinnedElement: null, // { locator, scopeSelector, summary }
    snippedClip: null, // { x, y, width, height }
    selectedText: "",
    selectionScope: null,
    selectionRect: null,
    focusedInput: null, // Element
    haloSpec: null, // { x, y, width, height, label }
    liveTask: null, // { taskId, state, label, stepIndex, maxSteps, gateKind, gateReason }
    workspace: null, // { goal, doneCount, totalCount }
    stagedDiffs: [], // [{ locator, label, old_value, proposed_value }]
    stagedTaskId: null,
    undoStack: [], // [[{ el, locator, oldValue, appliedValue }]]
    undoToastUntil: 0,
    undoToastCount: 0,
    ambientChip: null, // { kind, text, taskPrompt }
    ambientLastTs: 0,
    ambientDismissCounts: {},
    dirtyInputCount: 0,
    leaseUntil: 0,
    scrolling: false,
    scrollTimer: null,
  };

  function computeMode() {
    if (state.snippingRegion || state.pickingElement || state.paletteOpen) {
      return "summoned";
    }
    if (
      state.stagedDiffs.length > 0 ||
      (state.liveTask && state.liveTask.state === "awaiting_human")
    ) {
      return "staged";
    }
    if (
      state.liveTask &&
      (state.liveTask.state === "running" ||
        state.liveTask.state === "launching" ||
        state.liveTask.state === "verifying")
    ) {
      return "driving";
    }
    return "passive";
  }

  function sendEvent(kind, payload) {
    if (typeof window.__hollowCopilot !== "function") return;
    try {
      window.__hollowCopilot(
        JSON.stringify({
          kind: kind,
          url: String(location.href || ""),
          title: String(document.title || ""),
          payload: payload || {},
        })
      );
    } catch (_) {}
  }

  function css(el, rules) {
    for (var k in rules) {
      if (Object.prototype.hasOwnProperty.call(rules, k)) {
        el.style.setProperty(k, rules[k]);
      }
    }
    return el;
  }

  function mk(tag, rules, text) {
    var e = document.createElement(tag);
    if (rules) css(e, rules);
    if (text !== undefined && text !== null) e.textContent = String(text);
    return e;
  }

  function isEditableOrCodeEditor(el) {
    if (!el || el.nodeType !== 1) return false;
    var tag = (el.tagName || "").toLowerCase();
    if (tag === "input" || tag === "textarea" || tag === "select") return true;
    if (el.isContentEditable) return true;
    if (
      el.closest &&
      el.closest('[contenteditable="true"], .monaco-editor, .cm-editor, .ProseMirror')
    ) {
      return true;
    }
    return false;
  }

  function isFillableInput(el) {
    if (!el || el.nodeType !== 1 || el.disabled || el.readOnly) return false;
    var tag = (el.tagName || "").toLowerCase();
    if (tag === "textarea") return true;
    if (tag !== "input") return false;
    var t = (el.getAttribute("type") || "text").toLowerCase();
    return (
      t !== "hidden" &&
      t !== "submit" &&
      t !== "button" &&
      t !== "checkbox" &&
      t !== "radio" &&
      t !== "file" &&
      t !== "range"
    );
  }

  function computeSelector(el) {
    if (!el || el.nodeType !== 1) return null;
    if (el.id && /^[A-Za-z][A-Za-z0-9_-]*$/.test(el.id)) {
      return "#" + el.id;
    }
    var tag = (el.tagName || "").toLowerCase();
    var aria = el.getAttribute("aria-label") || "";
    if (aria && aria.length <= 64) {
      return tag + '[aria-label="' + aria.replace(/"/g, '\\"') + '"]';
    }
    var name = el.getAttribute("name") || "";
    if (name && name.length <= 64) {
      return tag + '[name="' + name.replace(/"/g, '\\"') + '"]';
    }
    var role = el.getAttribute("role") || "";
    if (role) return tag + '[role="' + role.replace(/"/g, '\\"') + '"]';
    return tag || null;
  }

  function computeSemanticLocator(el) {
    if (!el || el.nodeType !== 1) return "body";
    if (el.id && /^[A-Za-z][A-Za-z0-9_-]*$/.test(el.id)) {
      return "#" + el.id;
    }
    var tag = (el.tagName || "").toLowerCase();
    var name = el.getAttribute("name");
    if (name) return tag + '[name="' + name.replace(/"/g, "") + '"]';
    var text = String(el.innerText || el.value || el.getAttribute("aria-label") || "")
      .trim()
      .replace(/\s+/g, " ")
      .slice(0, 48);
    if ((tag === "button" || tag === "a") && text) {
      return "text=" + text;
    }
    return computeSelector(el) || tag || "body";
  }

  function nearestScopeSelector(node) {
    var cur = node && node.nodeType === 1 ? node : node ? node.parentElement : null;
    while (cur && cur !== document.body) {
      var tag = (cur.tagName || "").toLowerCase();
      if (
        tag === "table" ||
        tag === "form" ||
        tag === "main" ||
        tag === "article" ||
        tag === "section"
      ) {
        return computeSelector(cur) || tag;
      }
      cur = cur.parentElement;
    }
    return null;
  }

  function resolveFieldElement(locator) {
    if (!locator) return null;
    try {
      if (locator.indexOf("text=") === 0) return null;
      return document.querySelector(locator);
    } catch (_) {
      return null;
    }
  }

  function setNativeFieldValue(el, nextValue) {
    if (!el) return false;
    var tag = (el.tagName || "").toLowerCase();
    var proto =
      tag === "textarea"
        ? window.HTMLTextAreaElement && window.HTMLTextAreaElement.prototype
        : window.HTMLInputElement && window.HTMLInputElement.prototype;
    var desc = proto ? Object.getOwnPropertyDescriptor(proto, "value") : null;
    if (desc && typeof desc.set === "function") {
      desc.set.call(el, nextValue);
    } else {
      el.value = nextValue;
    }
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
    return true;
  }

  var host = null;
  var shadow = null;
  var ui = {};

  function ensureMounted() {
    var parent = document.documentElement || document.body;
    if (!parent) return false;
    if (shadow && host) {
      if (!host.isConnected) parent.appendChild(host);
      return true;
    }

    host = document.createElement("div");
    css(host, {
      all: "initial",
      position: "fixed",
      inset: "0",
      "pointer-events": "none",
      "z-index": "2147483646",
      font: "13px/1.4 -apple-system, BlinkMacSystemFont, 'SF Pro Text', system-ui, sans-serif",
      color: "#edf0ff",
    });
    shadow = host.attachShadow({ mode: "closed" });

    // Focal Anchor A: Target Halo / Picker Box
    ui.halo = mk("div", {
      display: "none",
      position: "fixed",
      border: "2px solid #7ef2d4",
      "border-radius": "8px",
      background: "rgba(126, 242, 212, 0.08)",
      "box-shadow": "0 0 0 3px rgba(91, 121, 242, 0.25), 0 8px 24px rgba(6, 9, 19, 0.4)",
      "pointer-events": "none",
      transition: "opacity 90ms ease-out, left 80ms ease-out, top 80ms ease-out",
    });
    ui.haloBadge = mk("div", {
      position: "absolute",
      left: "0",
      top: "-24px",
      padding: "2px 8px",
      background: "#0c1224",
      border: "1px solid #7ef2d4",
      "border-radius": "999px",
      color: "#7ef2d4",
      "font-size": "11px",
      "font-family": "ui-monospace, SFMono-Regular, Menlo, monospace",
      "white-space": "nowrap",
    });
    ui.halo.appendChild(ui.haloBadge);

    // Focal Anchor B: Focused-Input `"✦ fill"` Affordance (zero tabindex!)
    ui.fieldBadge = mk(
      "div",
      {
        display: "none",
        position: "fixed",
        padding: "2px 7px",
        background: "rgba(12, 18, 36, 0.92)",
        border: "1px solid rgba(126, 242, 212, 0.45)",
        "border-radius": "999px",
        color: "#7ef2d4",
        "font-size": "10.5px",
        "font-weight": "600",
        cursor: "pointer",
        "pointer-events": "auto",
        "user-select": "none",
      },
      "✦ fill"
    );
    ui.fieldBadge.addEventListener("mousedown", function (ev) {
      // Prevent stealing focus/blur from the underlying <input>!
      ev.preventDefault();
      ev.stopPropagation();
      if (state.focusedInput) {
        var loc = computeSemanticLocator(state.focusedInput);
        state.pinnedElement = {
          locator: loc,
          scopeSelector: nearestScopeSelector(state.focusedInput),
          summary: loc.slice(0, 32),
        };
        openPalette("Fill " + loc + " with ");
      }
    });

    // Focal Anchor C: Selection Micro-Pill
    ui.selectionPill = mk("div", {
      display: "none",
      position: "fixed",
      gap: "5px",
      padding: "5px 7px",
      background: "#0c1224",
      border: "1px solid #283868",
      "border-radius": "999px",
      "box-shadow": "0 10px 28px rgba(0, 0, 0, 0.55)",
      "pointer-events": "auto",
      "align-items": "center",
    });
    [
      ["Summarize", "Summarize the selected text concisely:"],
      ["Extract JSON", "Extract structured JSON data from this selection:"],
      ["Act on this…", null],
    ].forEach(function (pair) {
      var btn = mk(
        "button",
        {
          background: pair[1] ? "#141d38" : "#5b79f2",
          color: "#f4f7ff",
          border: "1px solid #2e4178",
          "border-radius": "999px",
          padding: "3px 9px",
          "font-size": "11px",
          cursor: "pointer",
        },
        pair[0]
      );
      btn.addEventListener("mousedown", function (ev) {
        ev.preventDefault();
        ev.stopPropagation();
        if (pair[1]) {
          sendEvent("start_task", {
            task: pair[1],
            selected_text: state.selectedText,
            scope_selector: state.selectionScope,
          });
          state.selectedText = "";
          state.selectionRect = null;
          arbitrateSurface();
        } else {
          openPalette("Using selected text: ");
        }
      });
      ui.selectionPill.appendChild(btn);
    });

    // Ghost-Diff Layer (`<= 3` fields inline; `4+` container outline only)
    ui.ghostContainer = mk("div", {
      display: "none",
      position: "fixed",
      inset: "0",
      "pointer-events": "none",
    });

    // Snip Veil (`⌘⇧E`)
    ui.snipVeil = mk("div", {
      display: "none",
      position: "fixed",
      inset: "0",
      background: "rgba(6, 9, 19, 0.28)",
      cursor: "crosshair",
      "pointer-events": "auto",
    });
    ui.snipRect = mk("div", {
      display: "none",
      position: "fixed",
      border: "2px dashed #7ef2d4",
      background: "rgba(126, 242, 212, 0.12)",
      "border-radius": "6px",
      "pointer-events": "none",
    });
    ui.snipVeil.appendChild(ui.snipRect);

    // Summoned Spotlight Bar (`⌘K` / `⌘⇧K`)
    ui.paletteWrap = mk("div", {
      display: "none",
      position: "fixed",
      top: "14vh",
      left: "50%",
      transform: "translateX(-50%)",
      width: "min(620px, calc(100vw - 32px))",
      background: "rgba(12, 18, 36, 0.97)",
      border: "1px solid #2d3e72",
      "border-radius": "14px",
      padding: "12px 14px",
      "box-shadow": "0 24px 60px rgba(0, 0, 0, 0.65)",
      "pointer-events": "auto",
      "flex-direction": "column",
      gap: "9px",
    });

    var headerRow = mk("div", {
      display: "flex",
      "align-items": "center",
      "justify-content": "space-between",
      gap: "8px",
    });
    ui.paletteTitle = mk(
      "span",
      {
        "font-size": "11px",
        "font-family": "ui-monospace, SFMono-Regular, Menlo, monospace",
        "letter-spacing": "0.06em",
        color: "#7ef2d4",
      },
      "HOLLOW CO-PILOT · " + String(CONFIG.label || "PROFILE").toUpperCase()
    );
    var hintLabel = mk(
      "span",
      { "font-size": "11px", color: "#8a95b4" },
      "⌥Click pick · ⌘⇧E snip · ⌃Space fill · Esc"
    );
    headerRow.append(ui.paletteTitle, hintLabel);

    ui.contextChips = mk("div", { display: "none", "flex-wrap": "wrap", gap: "6px" });

    var inputRow = mk("div", { display: "flex", gap: "8px", "align-items": "center" });
    ui.promptInput = mk("input", {
      flex: "1 1 auto",
      background: "#070b16",
      color: "#f4f7ff",
      border: "1px solid #263560",
      "border-radius": "9px",
      padding: "9px 11px",
      "font-size": "13px",
      outline: "none",
    });
    ui.promptInput.type = "text";
    ui.promptInput.placeholder = "Ask Hollow… (> compare prices, @Tab1, @vault:alias)";

    var runBtn = mk(
      "button",
      {
        background: "#5b79f2",
        color: "#ffffff",
        border: "none",
        "border-radius": "9px",
        padding: "9px 14px",
        "font-weight": "600",
        cursor: "pointer",
      },
      "Run ↵"
    );
    runBtn.addEventListener("click", submitPaletteTask);
    inputRow.append(ui.promptInput, runBtn);

    var toolRow = mk("div", {
      display: "flex",
      "flex-wrap": "wrap",
      gap: "6px",
      "align-items": "center",
    });
    toolRow.append(
      mkToolbarBtn("⊕ Pick Element", function () {
        state.pickingElement = true;
        closePalette();
      }),
      mkToolbarBtn("⬚ Snip Region", function () {
        closePalette();
        beginRegionSnip();
      }),
      (ui.recBtn = mkToolbarBtn("● Record Playbook", toggleRecording)),
      mkToolbarBtn("+ @Tab1", function () {
        insertToken("@Tab1 ");
      })
    );
    (CONFIG.vaultAliases || []).slice(0, 3).forEach(function (alias) {
      toolRow.appendChild(
        mkToolbarBtn("@vault:" + alias, function () {
          insertToken("@vault:" + alias + " ");
        })
      );
    });

    ui.recallRow = mk("div", {
      display: "none",
      "flex-wrap": "wrap",
      gap: "5px",
    });

    ui.paletteWrap.append(headerRow, ui.contextChips, inputRow, toolRow, ui.recallRow);

    // Slot 1: The SINGLE Unified 36px Capsule (Surface Arbiter)
    ui.capsule = mk("div", {
      display: "none",
      position: "fixed",
      right: "18px",
      bottom: "18px",
      "min-height": "36px",
      "max-width": "min(500px, calc(100vw - 36px))",
      background: "rgba(12, 18, 36, 0.96)",
      border: "1px solid #2b3c6e",
      "border-radius": "999px",
      padding: "6px 12px",
      "box-shadow": "0 12px 32px rgba(0, 0, 0, 0.52)",
      "pointer-events": "auto",
      "align-items": "center",
      gap: "9px",
    });
    ui.capsuleDot = mk("span", {
      width: "8px",
      height: "8px",
      "border-radius": "50%",
      background: "#7ef2d4",
      flex: "0 0 auto",
    });
    ui.capsuleText = mk(
      "span",
      {
        "font-size": "12px",
        color: "#edf0ff",
        overflow: "hidden",
        "text-overflow": "ellipsis",
        "white-space": "nowrap",
        "max-width": "280px",
      },
      ""
    );
    ui.capsuleActions = mk("div", { display: "flex", gap: "6px", "align-items": "center" });
    ui.capsule.append(ui.capsuleDot, ui.capsuleText, ui.capsuleActions);

    shadow.append(
      ui.ghostContainer,
      ui.halo,
      ui.fieldBadge,
      ui.snipVeil,
      ui.selectionPill,
      ui.paletteWrap,
      ui.capsule
    );
    parent.appendChild(host);
    bindSnipEvents();
    ui.promptInput.addEventListener("input", renderFuzzyRecall);
    return true;
  }

  function mkToolbarBtn(label, onClick) {
    var b = mk(
      "button",
      {
        background: "#131c36",
        color: "#c5d2ff",
        border: "1px solid #263664",
        "border-radius": "7px",
        padding: "4px 9px",
        "font-size": "11px",
        cursor: "pointer",
      },
      label
    );
    b.addEventListener("click", function (e) {
      e.preventDefault();
      e.stopPropagation();
      onClick();
    });
    return b;
  }

  function renderFuzzyRecall() {
    if (!ensureMounted()) return;
    while (ui.recallRow.firstChild) ui.recallRow.removeChild(ui.recallRow.firstChild);
    var recents = CONFIG.recentPrompts || [];
    if (!recents.length) {
      ui.recallRow.style.setProperty("display", "none");
      return;
    }
    var q = String(ui.promptInput.value || "").trim().toLowerCase();
    var matches = recents
      .filter(function (item) {
        return !q || String(item).toLowerCase().indexOf(q) !== -1;
      })
      .slice(0, 3);
    if (!matches.length) {
      ui.recallRow.style.setProperty("display", "none");
      return;
    }
    matches.forEach(function (item) {
      var chip = mk(
        "span",
        {
          padding: "2px 8px",
          background: "rgba(91, 121, 242, 0.12)",
          border: "1px solid rgba(91, 121, 242, 0.3)",
          "border-radius": "999px",
          color: "#b7c6ff",
          "font-size": "11px",
          cursor: "pointer",
        },
        "↺ " + String(item).slice(0, 48)
      );
      chip.addEventListener("click", function () {
        ui.promptInput.value = String(item);
        ui.promptInput.focus();
      });
      ui.recallRow.appendChild(chip);
    });
    ui.recallRow.style.setProperty("display", "flex");
  }

  // ---------------------------------------------------------------------------
  // Surface Arbiter ("Zero at Rest, Two at Peak" + Side Panel Deduplication)
  // ---------------------------------------------------------------------------
  function arbitrateSurface() {
    var mode = computeMode();
    var cap = state.sidepanelOpen ? null : chooseWinningCapsule();
    var wantsFocal =
      !state.paletteOpen &&
      !state.snippingRegion &&
      (((mode === "driving" || mode === "staged" || state.pickingElement) && Boolean(state.haloSpec)) ||
        (mode === "passive" && Boolean(state.selectedText && state.selectionRect)) ||
        (mode === "passive" &&
          state.presence !== "whisper" &&
          Boolean(state.focusedInput && state.focusedInput.isConnected)));
    var needsDom =
      state.paletteOpen ||
      state.snippingRegion ||
      state.stagedDiffs.length > 0 ||
      wantsFocal ||
      Boolean(cap);
    if (!needsDom) {
      if (host && host.isConnected) {
        try {
          host.remove();
        } catch (_) {}
      }
      return;
    }
    if (!ensureMounted()) return;
    var scrollOpacity = state.scrolling ? "0" : "1";

    // 1. Ghost-Diff Layer (`STAGED` mode only, capped at <= 3 inline badges)
    renderGhostDiffs(scrollOpacity);

    // 2. Focal Anchor Slot (at most ONE of: Halo | Selection Pill | Focused `"✦ fill"`)
    ui.halo.style.setProperty("display", "none");
    ui.selectionPill.style.setProperty("display", "none");
    ui.fieldBadge.style.setProperty("display", "none");

    if (!state.paletteOpen && !state.snippingRegion) {
      if ((mode === "driving" || mode === "staged" || state.pickingElement) && state.haloSpec) {
        css(ui.halo, {
          display: "block",
          opacity: scrollOpacity,
          left: Math.max(0, state.haloSpec.x - 4) + "px",
          top: Math.max(0, state.haloSpec.y - 4) + "px",
          width: Math.max(14, state.haloSpec.width + 8) + "px",
          height: Math.max(14, state.haloSpec.height + 8) + "px",
        });
        ui.haloBadge.textContent = String(state.haloSpec.label || "Target");
      } else if (mode === "passive" && state.selectedText && state.selectionRect) {
        css(ui.selectionPill, {
          display: "flex",
          opacity: scrollOpacity,
          left: Math.min(window.innerWidth - 290, Math.max(12, state.selectionRect.left)) + "px",
          top: Math.max(12, state.selectionRect.top - 42) + "px",
        });
      } else if (
        mode === "passive" &&
        state.presence !== "whisper" &&
        state.focusedInput &&
        state.focusedInput.isConnected
      ) {
        var r = state.focusedInput.getBoundingClientRect();
        if (r.width >= 110 && r.height >= 20) {
          css(ui.fieldBadge, {
            display: "block",
            opacity: scrollOpacity,
            // Inset 36px from right edge so password-manager / clear icons win!
            left: Math.max(8, r.right - 76) + "px",
            top: Math.max(8, r.top + (r.height - 20) / 2) + "px",
          });
        }
      }
    }

    // 3. Single Capsule Slot (evicted completely when Side Panel `⌘⇧A` is open!)
    if (state.sidepanelOpen || !cap) {
      ui.capsule.style.setProperty("display", "none");
      return;
    }
    ui.capsuleDot.style.setProperty("background", cap.dotColor);
    ui.capsuleText.textContent = cap.text;
    while (ui.capsuleActions.firstChild) ui.capsuleActions.removeChild(ui.capsuleActions.firstChild);
    (cap.buttons || []).forEach(function (spec) {
      var b = mk(
        "button",
        {
          background: spec[1],
          color: spec[1] === "#7ef2d4" ? "#061018" : "#f4f7ff",
          border: "none",
          "border-radius": "999px",
          padding: "3px 10px",
          "font-size": "11px",
          "font-weight": "600",
          cursor: "pointer",
        },
        spec[0]
      );
      b.addEventListener("click", function (ev) {
        ev.preventDefault();
        ev.stopPropagation();
        spec[2]();
      });
      ui.capsuleActions.appendChild(b);
    });
    ui.capsule.style.setProperty("display", "flex");
  }

  function chooseWinningCapsule() {
    // Priority 1: Staged Ghost-Diffs (`#7` & `#10`)
    if (state.stagedDiffs.length > 0) {
      var n = state.stagedDiffs.length;
      var txt =
        n <= 3
          ? n + " field" + (n === 1 ? "" : "s") + " staged · Tab to apply"
          : n + " fields staged (summary) · Tab to apply all";
      return {
        dotColor: "#7ef2d4",
        text: txt,
        buttons: [
          ["Apply (" + n + ")", "#7ef2d4", commitStagedDiffs],
          ["Dismiss", "#2a3555", clearStagedDiffs],
        ],
      };
    }

    // Priority 2: Human Gate / Inline Diff Approval / Shared-Control Yield
    if (state.liveTask && state.liveTask.state === "awaiting_human") {
      var gk = String(state.liveTask.gateKind || "");
      var isApprove = gk.indexOf("approval") !== -1 || gk.indexOf("commit") !== -1;
      var tid = state.liveTask.taskId;
      return {
        dotColor: "#f5b971",
        text: state.liveTask.gateReason || state.liveTask.label || "Operator review needed",
        buttons: [
          [
            isApprove ? "Approve" : "Continue from here",
            "#7ef2d4",
            function () {
              sendEvent("resume_task", {
                task_id: tid,
                operator_note: isApprove ? "Approved inline" : "Resumed from browser",
              });
            },
          ],
          [
            "Stop",
            "#5a2230",
            function () {
              sendEvent("cancel_task", { task_id: tid });
            },
          ],
        ],
      };
    }

    // Priority 3: Active Driving Task (merged with Workspace milestone count!)
    if (
      state.liveTask &&
      (state.liveTask.state === "running" ||
        state.liveTask.state === "launching" ||
        state.liveTask.state === "verifying")
    ) {
      var runTid = state.liveTask.taskId;
      var prefix = state.workspace
        ? state.workspace.doneCount + "/" + state.workspace.totalCount + " · "
        : state.liveTask.stepIndex
          ? "Step " + state.liveTask.stepIndex + " · "
          : "";
      return {
        dotColor: "#7ef2d4",
        text: prefix + String(state.liveTask.label || "Working…"),
        buttons: [
          [
            "Take Over",
            "#22305a",
            function () {
              sendEvent("yield_task", {
                task_id: runTid,
                reason: "Operator clicked Take Over",
              });
            },
          ],
          [
            "Stop",
            "#5a2230",
            function () {
              sendEvent("cancel_task", { task_id: runTid });
            },
          ],
        ],
      };
    }

    // Priority 4: Active Demonstration Recorder
    if (state.recording) {
      return {
        dotColor: "#f27474",
        text: "Recording · " + state.recordedSteps.length + " step(s)",
        buttons: [
          ["Save Playbook", "#7ef2d4", finishRecording],
          ["Discard", "#2a3555", cancelRecording],
        ],
      };
    }

    // Priority 5: Reversible Write Undo Toast (`⌘Z`)
    if (state.undoStack.length > 0 && Date.now() < state.undoToastUntil) {
      return {
        dotColor: "#7ef2d4",
        text: "Applied " + state.undoToastCount + " field(s) · ⌘Z Undo",
        buttons: [["Undo", "#22305a", undoLastBatch]],
      };
    }

    // Priority 6: Pinned Workspace Ribbon (`co_pilot` / `cockpit` when incomplete milestones exist)
    if (
      state.workspace &&
      state.presence !== "whisper" &&
      state.workspace.totalCount > 0 &&
      state.workspace.doneCount < state.workspace.totalCount
    ) {
      return {
        dotColor: "#5b79f2",
        text:
          state.workspace.goal.slice(0, 28) +
          " — " +
          state.workspace.doneCount +
          "/" +
          state.workspace.totalCount +
          " steps",
        buttons: [
          [
            "Dismiss",
            "#2a3555",
            function () {
              state.workspace = null;
              arbitrateSurface();
            },
          ],
        ],
      };
    }

    // Priority 7: Calm Ambient Sentinel Chip (`co_pilot` / `cockpit` only)
    if (state.ambientChip && state.presence !== "whisper") {
      var amb = state.ambientChip;
      return {
        dotColor: "#a3b8ff",
        text: amb.text,
        buttons: [
          [
            "Ask Hollow",
            "#5b79f2",
            function () {
              state.ambientChip = null;
              openPalette(amb.taskPrompt);
              arbitrateSurface();
            },
          ],
          [
            "×",
            "#2a3555",
            function () {
              var k = amb.kind;
              state.ambientChip = null;
              state.ambientDismissCounts[k] = (state.ambientDismissCounts[k] || 0) + 1;
              if (state.ambientDismissCounts[k] >= 2) {
                sendEvent("mute_ambient_trigger", { trigger_kind: k });
              }
              arbitrateSurface();
            },
          ],
        ],
      };
    }

    return null;
  }

  // ---------------------------------------------------------------------------
  // Ghost-Diff Wave Protocol & Local Undo Journal (`#7` & `#10`)
  // ---------------------------------------------------------------------------
  function renderGhostDiffs(scrollOpacity) {
    while (ui.ghostContainer.firstChild) ui.ghostContainer.removeChild(ui.ghostContainer.firstChild);
    if (!state.stagedDiffs.length) {
      ui.ghostContainer.style.setProperty("display", "none");
      return;
    }
    ui.ghostContainer.style.setProperty("display", "block");
    ui.ghostContainer.style.setProperty("opacity", scrollOpacity);

    // Diff-Density Ceiling: inline pills only for <= 3 fields!
    if (state.stagedDiffs.length <= 3) {
      state.stagedDiffs.forEach(function (diff) {
        var el = resolveFieldElement(diff.locator);
        if (!el || !el.getBoundingClientRect) return;
        var r = el.getBoundingClientRect();
        if (r.width <= 0 || r.height <= 0) return;
        var ghost = mk(
          "div",
          {
            position: "fixed",
            left: Math.max(4, r.left) + "px",
            top: Math.max(4, r.top) + "px",
            width: Math.max(60, r.width) + "px",
            height: Math.max(22, r.height) + "px",
            border: "1.5px dashed #7ef2d4",
            background: "rgba(12, 18, 36, 0.84)",
            "border-radius": "6px",
            padding: "2px 8px",
            display: "flex",
            "align-items": "center",
            color: "#7ef2d4",
            "font-size": "12px",
            overflow: "hidden",
            "white-space": "nowrap",
            "text-overflow": "ellipsis",
          },
          "→ " + String(diff.proposed_value || "")
        );
        ui.ghostContainer.appendChild(ghost);
      });
    } else {
      // 4+ fields: outline only the enclosing form / first field's container!
      var firstEl = resolveFieldElement(state.stagedDiffs[0].locator);
      var container = (firstEl && firstEl.closest && firstEl.closest("form")) || firstEl;
      if (container && container.getBoundingClientRect) {
        var cr = container.getBoundingClientRect();
        ui.ghostContainer.appendChild(
          mk("div", {
            position: "fixed",
            left: Math.max(4, cr.left - 4) + "px",
            top: Math.max(4, cr.top - 4) + "px",
            width: Math.max(40, cr.width + 8) + "px",
            height: Math.max(40, cr.height + 8) + "px",
            border: "1.5px dashed rgba(126, 242, 212, 0.65)",
            "border-radius": "10px",
          })
        );
      }
    }
  }

  function commitStagedDiffs() {
    if (!state.stagedDiffs.length) return;
    var batch = [];
    state.stagedDiffs.forEach(function (diff) {
      var el = resolveFieldElement(diff.locator);
      if (!el) return;
      var prior = String(el.value || "");
      if (setNativeFieldValue(el, String(diff.proposed_value || ""))) {
        batch.push({
          el: el,
          locator: diff.locator,
          oldValue: prior,
          appliedValue: String(diff.proposed_value || ""),
        });
      }
    });
    var tid = state.stagedTaskId;
    state.stagedDiffs = [];
    state.stagedTaskId = null;
    if (batch.length > 0) {
      state.undoStack.push(batch);
      if (state.undoStack.length > 10) state.undoStack.shift();
      state.undoToastCount = batch.length;
      state.undoToastUntil = Date.now() + 6000;
    }
    if (tid) {
      sendEvent("resume_task", {
        task_id: tid,
        operator_note: "Applied " + batch.length + " staged field(s)",
      });
    }
    arbitrateSurface();
  }

  function clearStagedDiffs() {
    var tid = state.stagedTaskId;
    state.stagedDiffs = [];
    state.stagedTaskId = null;
    if (tid) {
      sendEvent("yield_task", {
        task_id: tid,
        reason: "Operator dismissed staged form fills",
      });
    }
    arbitrateSurface();
  }

  function undoLastBatch() {
    var batch = state.undoStack.pop();
    if (!batch || !batch.length) return false;
    var restored = 0;
    batch.forEach(function (entry) {
      var el = entry.el && entry.el.isConnected ? entry.el : resolveFieldElement(entry.locator);
      if (el && setNativeFieldValue(el, entry.oldValue)) {
        restored += 1;
      }
    });
    state.undoToastUntil = 0;
    sendEvent("record_undo", { count: restored });
    arbitrateSurface();
    return restored > 0;
  }

  // ---------------------------------------------------------------------------
  // Palette, Picker, Snip & Playbook Recorder
  // ---------------------------------------------------------------------------
  function insertToken(tok) {
    if (!ensureMounted()) return;
    ui.promptInput.value = (ui.promptInput.value || "") + tok;
    ui.promptInput.focus();
  }

  function refreshContextChips() {
    if (!ensureMounted()) return;
    while (ui.contextChips.firstChild) ui.contextChips.removeChild(ui.contextChips.firstChild);
    var any = false;
    if (state.pinnedElement) {
      any = true;
      ui.contextChips.appendChild(
        mkChip("Pinned: " + state.pinnedElement.summary, function () {
          state.pinnedElement = null;
          refreshContextChips();
        })
      );
    }
    if (state.snippedClip) {
      any = true;
      ui.contextChips.appendChild(
        mkChip(
          "Snip: " + Math.round(state.snippedClip.width) + "×" + Math.round(state.snippedClip.height),
          function () {
            state.snippedClip = null;
            refreshContextChips();
          }
        )
      );
    }
    if (state.selectedText) {
      any = true;
      ui.contextChips.appendChild(
        mkChip("Selection (" + state.selectedText.length + " chars)", function () {
          state.selectedText = "";
          state.selectionScope = null;
          state.selectionRect = null;
          refreshContextChips();
        })
      );
    }
    ui.contextChips.style.setProperty("display", any ? "flex" : "none");
  }

  function mkChip(label, onClear) {
    var c = mk(
      "span",
      {
        display: "inline-flex",
        "align-items": "center",
        padding: "2px 8px",
        background: "#16263a",
        border: "1px solid #357a74",
        "border-radius": "999px",
        color: "#7ef2d4",
        "font-size": "11px",
        cursor: "pointer",
      },
      label + " ×"
    );
    c.addEventListener("click", onClear);
    return c;
  }

  function openPalette(prefill) {
    if (!ensureMounted()) return;
    state.paletteOpen = true;
    refreshContextChips();
    renderFuzzyRecall();
    ui.paletteWrap.style.setProperty("display", "flex");
    if (typeof prefill === "string" && prefill) {
      ui.promptInput.value = prefill;
    }
    arbitrateSurface();
    setTimeout(function () {
      ui.promptInput.focus();
    }, 10);
  }

  function closePalette() {
    if (!ensureMounted()) return;
    state.paletteOpen = false;
    ui.paletteWrap.style.setProperty("display", "none");
    arbitrateSurface();
  }

  function submitPaletteTask() {
    var raw = String(ui.promptInput.value || "").trim();
    if (!raw) return;
    var cleaned = raw.indexOf(">") === 0 ? raw.slice(1).trim() : raw;
    if (!cleaned) return;
    sendEvent("start_task", {
      task: cleaned,
      selected_text: state.selectedText || null,
      scope_selector:
        (state.pinnedElement && state.pinnedElement.scopeSelector) || state.selectionScope || null,
      pinned_locator: (state.pinnedElement && state.pinnedElement.locator) || null,
      vision_clip: state.snippedClip || null,
    });
    ui.promptInput.value = "";
    state.pinnedElement = null;
    state.snippedClip = null;
    state.selectedText = "";
    state.selectionRect = null;
    closePalette();
  }

  function toggleRecording() {
    if (!state.recording) {
      state.recording = true;
      state.recordedSteps = [{ step: "navigate", url: String(location.href || "") }];
      ui.recBtn.textContent = "■ Save Playbook (1)";
      closePalette();
      arbitrateSurface();
    } else {
      finishRecording();
    }
  }

  function finishRecording() {
    var steps = state.recordedSteps.slice();
    state.recording = false;
    state.recordedSteps = [];
    if (ensureMounted()) ui.recBtn.textContent = "● Record Playbook";
    sendEvent("save_recorded_playbook", {
      name: "Recorded · " + String(document.title || location.hostname || "Flow").slice(0, 40),
      steps: steps,
    });
    arbitrateSurface();
  }

  function cancelRecording() {
    state.recording = false;
    state.recordedSteps = [];
    if (ensureMounted()) ui.recBtn.textContent = "● Record Playbook";
    arbitrateSurface();
  }

  function beginRegionSnip() {
    if (!ensureMounted()) return;
    state.snippingRegion = true;
    ui.snipVeil.style.setProperty("display", "block");
    ui.snipRect.style.setProperty("display", "none");
    arbitrateSurface();
  }

  function bindSnipEvents() {
    var startX = 0;
    var startY = 0;
    var dragging = false;
    ui.snipVeil.addEventListener("mousedown", function (e) {
      dragging = true;
      startX = e.clientX;
      startY = e.clientY;
      css(ui.snipRect, {
        display: "block",
        left: startX + "px",
        top: startY + "px",
        width: "0px",
        height: "0px",
      });
    });
    ui.snipVeil.addEventListener("mousemove", function (e) {
      if (!dragging) return;
      css(ui.snipRect, {
        left: Math.min(startX, e.clientX) + "px",
        top: Math.min(startY, e.clientY) + "px",
        width: Math.abs(e.clientX - startX) + "px",
        height: Math.abs(e.clientY - startY) + "px",
      });
    });
    ui.snipVeil.addEventListener("mouseup", function (e) {
      if (!dragging) return;
      dragging = false;
      state.snippingRegion = false;
      ui.snipVeil.style.setProperty("display", "none");
      var w = Math.abs(e.clientX - startX);
      var h = Math.abs(e.clientY - startY);
      if (w >= 16 && h >= 16) {
        state.snippedClip = {
          x: Math.min(startX, e.clientX),
          y: Math.min(startY, e.clientY),
          width: w,
          height: h,
        };
        openPalette("Inspect this snipped region and ");
      } else {
        arbitrateSurface();
      }
    });
  }

  // ---------------------------------------------------------------------------
  // Input Sovereignty, LIFO Escape Stack, Hide-on-Scroll & Calm Sentinels
  // ---------------------------------------------------------------------------
  window.addEventListener(
    "scroll",
    function () {
      state.scrolling = true;
      if (shadow) {
        ui.halo.style.setProperty("opacity", "0");
        ui.fieldBadge.style.setProperty("opacity", "0");
        ui.selectionPill.style.setProperty("opacity", "0");
        ui.ghostContainer.style.setProperty("opacity", "0");
      }
      if (state.scrollTimer) clearTimeout(state.scrollTimer);
      state.scrollTimer = setTimeout(function () {
        state.scrolling = false;
        arbitrateSurface();
      }, 120);
    },
    { capture: true, passive: true }
  );

  document.addEventListener(
    "focusin",
    function (e) {
      if (e.target === host) return;
      state.focusedInput = isFillableInput(e.target) ? e.target : null;
      arbitrateSurface();
    },
    true
  );

  document.addEventListener(
    "focusout",
    function () {
      setTimeout(function () {
        var a = document.activeElement;
        state.focusedInput = isFillableInput(a) ? a : null;
        arbitrateSurface();
      }, 60);
    },
    true
  );

  window.addEventListener(
    "keydown",
    function (e) {
      var mod = e.metaKey || e.ctrlKey;

      // 1. Unconditional `⌘⇧K` Spotlight chord; `⌘K` yields when inside an editor!
      if (mod && !e.altKey && (e.key === "k" || e.key === "K")) {
        if (e.shiftKey || (!isEditableOrCodeEditor(document.activeElement) && !e.defaultPrevented)) {
          e.preventDefault();
          e.stopPropagation();
          if (state.paletteOpen) closePalette();
          else openPalette();
          return;
        }
      }

      // 2. `⌃Space` inline `"✦ fill"` chord inside any fillable input (even in Whisper mode!)
      if (e.ctrlKey && !e.metaKey && !e.altKey && e.code === "Space" && isFillableInput(document.activeElement)) {
        e.preventDefault();
        e.stopPropagation();
        var loc = computeSemanticLocator(document.activeElement);
        state.pinnedElement = {
          locator: loc,
          scopeSelector: nearestScopeSelector(document.activeElement),
          summary: loc.slice(0, 32),
        };
        openPalette("Fill " + loc + " with ");
        return;
      }

      // 3. `⌘⇧E` Drag-to-Snip
      if (mod && e.shiftKey && (e.key === "e" || e.key === "E")) {
        e.preventDefault();
        e.stopPropagation();
        beginRegionSnip();
        return;
      }

      // 4. `Tab` applies staged Ghost-Diffs when in `STAGED` diff review
      if (e.key === "Tab" && !mod && !e.altKey && !state.paletteOpen && state.stagedDiffs.length > 0) {
        e.preventDefault();
        e.stopPropagation();
        commitStagedDiffs();
        return;
      }

      // 5. `⌘Z` Undo last applied field batch (when Undo toast is active)
      if (
        mod &&
        !e.shiftKey &&
        !e.altKey &&
        (e.key === "z" || e.key === "Z") &&
        state.undoStack.length > 0 &&
        Date.now() < state.undoToastUntil
      ) {
        e.preventDefault();
        e.stopPropagation();
        undoLastBatch();
        return;
      }

      // 6. Strict LIFO `Escape` Stack (peels one Hollow layer, else passes through to page!)
      if (e.key === "Escape") {
        if (state.snippingRegion) {
          e.preventDefault();
          e.stopPropagation();
          state.snippingRegion = false;
          if (ensureMounted()) ui.snipVeil.style.setProperty("display", "none");
          arbitrateSurface();
          return;
        }
        if (state.pickingElement) {
          e.preventDefault();
          e.stopPropagation();
          state.pickingElement = false;
          state.haloSpec = null;
          arbitrateSurface();
          return;
        }
        if (state.stagedDiffs.length > 0) {
          e.preventDefault();
          e.stopPropagation();
          clearStagedDiffs();
          return;
        }
        if (state.paletteOpen) {
          e.preventDefault();
          e.stopPropagation();
          closePalette();
          return;
        }
        if (state.liveTask && state.liveTask.state === "running") {
          e.preventDefault();
          e.stopPropagation();
          sendEvent("yield_task", {
            task_id: state.liveTask.taskId,
            reason: "Operator pressed Escape — yielded control",
          });
          return;
        }
        if (state.selectedText || state.ambientChip) {
          state.selectedText = "";
          state.selectionRect = null;
          state.ambientChip = null;
          arbitrateSurface();
          // Intentionally allow Escape to ALSO reach the web page!
        }
        return;
      }

      if (
        state.paletteOpen &&
        e.key === "Enter" &&
        e.composedPath &&
        e.composedPath()[0] === ui.promptInput
      ) {
        e.preventDefault();
        submitPaletteTask();
      }
    },
    true
  );

  window.addEventListener(
    "mousemove",
    function (e) {
      if (!state.pickingElement || !ensureMounted()) return;
      var el = e.target;
      if (!el || el === host || !el.getBoundingClientRect) return;
      var r = el.getBoundingClientRect();
      state.haloSpec = {
        x: r.left,
        y: r.top,
        width: r.width,
        height: r.height,
        label: computeSemanticLocator(el),
      };
      arbitrateSurface();
    },
    true
  );

  window.addEventListener(
    "click",
    function (e) {
      if (e.target === host) return;

      // 1. Element Picker (`⌥Click` or active picker mode)
      if (state.pickingElement || (e.altKey && !e.metaKey && !e.ctrlKey && !e.shiftKey)) {
        var target = e.target;
        if (target && target.nodeType === 1) {
          e.preventDefault();
          e.stopPropagation();
          state.pickingElement = false;
          state.haloSpec = null;
          var loc = computeSemanticLocator(target);
          state.pinnedElement = {
            locator: loc,
            scopeSelector: nearestScopeSelector(target),
            summary: loc.slice(0, 36),
          };
          openPalette();
          return;
        }
      }

      // 2. Playbook Recorder
      if (state.recording && e.isTrusted && e.target && e.target.nodeType === 1) {
        state.recordedSteps.push({
          step: "click",
          locator: computeSemanticLocator(e.target),
        });
        arbitrateSurface();
      }

      // 3. Dispatch-Lease-Guarded Shared-Control Yield (#5)
      if (
        e.isTrusted &&
        computeMode() === "driving" &&
        Date.now() > state.leaseUntil
      ) {
        sendEvent("yield_task", {
          task_id: state.liveTask.taskId,
          reason: "Operator clicked on page outside dispatch lease",
        });
      }
    },
    true
  );

  // Record fills & calm ambient dirty-draft sentinel
  window.addEventListener(
    "change",
    function (e) {
      if (!e.isTrusted) return;
      var el = e.target;
      if (!el || el.nodeType !== 1) return;
      var tag = (el.tagName || "").toLowerCase();
      if (tag !== "input" && tag !== "textarea" && tag !== "select") return;

      if (state.recording) {
        var type = (el.getAttribute("type") || "").toLowerCase();
        var val =
          type === "password"
            ? "{{secret:site.password}}"
            : String(el.value || "").slice(0, 256);
        state.recordedSteps.push({
          step: tag === "select" ? "select" : "fill",
          locator: computeSemanticLocator(el),
          value: val,
        });
        arbitrateSurface();
        return;
      }

      // Calm Ambient Sentinel: multi-field form draft (`co_pilot` / `cockpit` only, 15m cooldown)
      if (computeMode() === "passive" && state.presence !== "whisper") {
        state.dirtyInputCount += 1;
        if (
          state.dirtyInputCount >= 3 &&
          Date.now() - state.ambientLastTs > AMBIENT_COOLDOWN_MS &&
          (state.ambientDismissCounts["unsaved_draft"] || 0) < 2
        ) {
          state.ambientLastTs = Date.now();
          state.ambientChip = {
            kind: "unsaved_draft",
            text: "Form in progress · Complete or save as Playbook?",
            taskPrompt: "Review and complete the remaining fields on this form",
          };
          arbitrateSurface();
        }
      }
    },
    true
  );

  // Calm Ambient Sentinel: form validation error (`invalid` event, system-authored copy only)
  window.addEventListener(
    "invalid",
    function () {
      if (
        computeMode() !== "passive" ||
        state.presence === "whisper" ||
        Date.now() - state.ambientLastTs <= AMBIENT_COOLDOWN_MS ||
        (state.ambientDismissCounts["form_error"] || 0) >= 2
      ) {
        return;
      }
      state.ambientLastTs = Date.now();
      state.ambientChip = {
        kind: "form_error",
        text: "Form validation issue · Ask Hollow to inspect?",
        taskPrompt: "Inspect the form validation error on this page and suggest valid inputs",
      };
      arbitrateSurface();
    },
    true
  );

  // Selection Micro-Pill (`PASSIVE` mode only!)
  document.addEventListener("mouseup", function (e) {
    if (e.target === host || computeMode() !== "passive") return;
    setTimeout(function () {
      if (computeMode() !== "passive") return;
      var sel = window.getSelection ? window.getSelection() : null;
      var txt = sel ? String(sel.toString() || "").trim() : "";
      if (txt.length >= 12 && txt.length <= 2400 && sel.rangeCount > 0) {
        if (isEditableOrCodeEditor(document.activeElement)) return;
        state.selectedText = txt;
        state.selectionScope = nearestScopeSelector(sel.anchorNode);
        state.selectionRect = sel.getRangeAt(0).getBoundingClientRect();
      } else {
        state.selectedText = "";
        state.selectionRect = null;
      }
      arbitrateSurface();
    }, 30);
  });

  // ---------------------------------------------------------------------------
  // Inbound Push Channel from Rust (`hollow-gateway` / `hollow-api`)
  // ---------------------------------------------------------------------------
  window.__hollowCopilotPush = function (msg) {
    if (!msg || typeof msg !== "object") return;
    if (!ensureMounted()) return;

    if (msg.type === "presence") {
      if (msg.presence) state.presence = String(msg.presence);
      if (typeof msg.sidepanel_open === "boolean") state.sidepanelOpen = msg.sidepanel_open;
      arbitrateSurface();
      return;
    }

    if (msg.type === "lease_window") {
      state.leaseUntil = Date.now() + Number(msg.duration_ms || 850);
      return;
    }

    if (msg.type === "open_palette") {
      openPalette(msg.prefill || "");
      return;
    }

    if (msg.type === "halo") {
      state.leaseUntil = Date.now() + 900;
      var rect = msg.rect || msg;
      if (typeof rect.width === "number" && rect.width > 0) {
        state.haloSpec = {
          x: rect.x || 0,
          y: rect.y || 0,
          width: rect.width,
          height: rect.height || 20,
          label: msg.label || "Target",
        };
      } else {
        state.haloSpec = null;
      }
      arbitrateSurface();
      return;
    }

    if (msg.type === "clear_halo") {
      state.haloSpec = null;
      arbitrateSurface();
      return;
    }

    if (msg.type === "workspace") {
      state.workspace = msg.workspace || null;
      arbitrateSurface();
      return;
    }

    if (msg.type === "stage_diffs") {
      state.stagedDiffs = Array.isArray(msg.fields) ? msg.fields : [];
      state.stagedTaskId = msg.task_id || null;
      arbitrateSurface();
      return;
    }

    if (msg.type === "undoable_batch") {
      state.undoToastCount = Number(msg.count || 1);
      state.undoToastUntil = Date.now() + 6000;
      arbitrateSurface();
      return;
    }

    if (msg.type === "task_status") {
      var tid = msg.task_id || msg.taskId || "";
      var st = msg.state || "";
      var isLive =
        st === "queued" ||
        st === "launching" ||
        st === "running" ||
        st === "awaiting_human" ||
        st === "verifying";
      if (!isLive) {
        state.haloSpec = null;
        state.liveTask = null;
      } else {
        state.liveTask = {
          taskId: tid,
          state: st,
          label: msg.label || msg.detail || st,
          stepIndex: msg.step_index || 0,
          maxSteps: msg.max_steps || 0,
          gateKind: msg.gate_kind || msg.gateKind || "",
          gateReason: msg.gate_reason || msg.gateReason || "",
        };
      }
      arbitrateSurface();
    }
  };
})();
