//! Materialises Hollow's privileged Chrome Side Panel MV3 companion extension on disk.
//!
//! Runs strictly inside a `chrome-extension://` origin on vendored Chrome for
//! Testing launches (`--load-extension`), exposing:
//! - `⌘⇧A` (`Ctrl+Shift+A` on Windows/Linux) keyboard toggle via `chrome.sidePanel`
//! - Right-click context menu (*"Ask Hollow Agent about selection"*)
//! - Live task composer with `@Tab` and `@vault:<alias>` chips
//! - Real-time SSE step feed, inline action approval, and 1-click Yield / Resume
//!
//! Authentication uses a least-privilege scoped token (`hlw_tok_...`), never the
//! root `api.token`.

use hollow_core::ProfileId;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};

/// Directory under `<data_root>` holding the shared unpacked Side Panel extension.
pub const SIDEPANEL_DIR: &str = "agent-sidepanel";

const SIDEPANEL_VERSION: &str = "1.0.0";

/// Runtime connection details written into `config.json` inside the extension directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SidepanelRuntimeConfig {
    pub api_origin: String,
    pub bearer_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_profile_id: Option<ProfileId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_profile_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_presence: Option<String>,
}

pub fn sidepanel_dir(data_root: &Path) -> PathBuf {
    data_root.join(SIDEPANEL_DIR)
}

pub fn sidepanel_manifest_path(data_root: &Path) -> PathBuf {
    sidepanel_dir(data_root).join("manifest.json")
}

/// Per-profile unpacked extension directory so concurrent themed windows each
/// default to their own `ProfileId` in the Side Panel.
pub fn profile_sidepanel_dir(data_root: &Path, profile_id: &ProfileId) -> PathBuf {
    data_root
        .join("agent-sidepanel-profiles")
        .join(profile_id.to_string())
}

/// Writes the MV3 Side Panel extension into `target_dir` atomically when changed.
pub fn write_sidepanel_extension_at(
    target_dir: &Path,
    cfg: &SidepanelRuntimeConfig,
) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(target_dir)?;

    let manifest = serde_json::to_string_pretty(&json!({
        "manifest_version": 3,
        "name": "Hollow Co-Pilot",
        "version": SIDEPANEL_VERSION,
        "description": "Isolated Hollow AI Agent side panel, context-menu runner, and shared-control monitor.",
        "permissions": [
            "sidePanel",
            "contextMenus",
            "activeTab",
            "tabs",
            "storage"
        ],
        "host_permissions": [
            "http://127.0.0.1/*"
        ],
        "background": {
            "service_worker": "sw.js"
        },
        "side_panel": {
            "default_path": "sidepanel.html"
        },
        "action": {
            "default_title": "Toggle Hollow Co-Pilot (⌘⇧A)"
        },
        "commands": {
            "_execute_action": {
                "suggested_key": {
                    "default": "Ctrl+Shift+A",
                    "mac": "Command+Shift+A"
                },
                "description": "Toggle Hollow Co-Pilot Side Panel"
            }
        }
    }))
    .unwrap_or_else(|_| "{}".into());

    let runtime_json = serde_json::to_string_pretty(cfg).unwrap_or_else(|_| "{}".into());

    write_if_changed(&target_dir.join("manifest.json"), manifest.as_bytes())?;
    write_if_changed(&target_dir.join("config.json"), runtime_json.as_bytes())?;
    write_if_changed(&target_dir.join("sw.js"), SW_JS.as_bytes())?;
    write_if_changed(
        &target_dir.join("sidepanel.html"),
        SIDEPANEL_HTML.as_bytes(),
    )?;
    write_if_changed(&target_dir.join("sidepanel.js"), SIDEPANEL_JS.as_bytes())?;
    write_if_changed(&target_dir.join("README.txt"), NOTICE_TXT.as_bytes())?;

    Ok(target_dir.to_path_buf())
}

/// Writes the shared `<data_root>/agent-sidepanel` unpacked extension.
pub fn write_sidepanel_extension(
    data_root: &Path,
    cfg: &SidepanelRuntimeConfig,
) -> std::io::Result<PathBuf> {
    write_sidepanel_extension_at(&sidepanel_dir(data_root), cfg)
}

fn write_if_changed(path: &Path, want: &[u8]) -> std::io::Result<()> {
    if std::fs::read(path).is_ok_and(|got| got == want) {
        return Ok(());
    }
    let tmp = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4()));
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(want)?;
        f.sync_all()?;
        let mode = if path.file_name().and_then(|n| n.to_str()) == Some("config.json") {
            0o600
        } else {
            0o644
        };
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&tmp, want)?;
    }
    std::fs::rename(&tmp, path)
}

const NOTICE_TXT: &str = "\
Generated by Hollow (agent-sidepanel). Do not edit by hand.
Provides the privileged chrome.sidePanel companion (Command+Shift+A) and context-menu micro-prompts.
";

const SW_JS: &str = r#"
async function maybeAutoOpenCockpit(windowId) {
  try {
    const res = await fetch(chrome.runtime.getURL("config.json"));
    const cfg = await res.json();
    if (cfg && cfg.default_presence === "cockpit" && chrome.sidePanel && chrome.sidePanel.open) {
      chrome.sidePanel.open({ windowId }).catch(() => {});
    }
  } catch (_) {}
}

chrome.runtime.onInstalled.addListener(() => {
  if (chrome.sidePanel && chrome.sidePanel.setPanelBehavior) {
    chrome.sidePanel.setPanelBehavior({ openPanelOnActionClick: true }).catch(() => {});
  }
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({
      id: "hollow-ask-selection",
      title: "Ask Hollow Co-Pilot about selection",
      contexts: ["selection", "page"]
    });
  });
  chrome.windows.getCurrent((win) => {
    if (win && win.id) maybeAutoOpenCockpit(win.id);
  });
});

chrome.windows.onCreated.addListener((win) => {
  if (win && win.id) maybeAutoOpenCockpit(win.id);
});

chrome.contextMenus.onClicked.addListener((info, tab) => {
  if (info.menuItemId !== "hollow-ask-selection") return;
  const pending = {
    selectedText: (info.selectionText || "").slice(0, 2000),
    pageUrl: (info.pageUrl || (tab && tab.url) || ""),
    ts: Date.now()
  };
  chrome.storage.local.set({ hollowPendingContext: pending }, () => {
    if (tab && tab.windowId && chrome.sidePanel && chrome.sidePanel.open) {
      chrome.sidePanel.open({ windowId: tab.windowId }).catch(() => {});
    }
  });
});
"#;

const SIDEPANEL_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <title>Hollow Co-Pilot</title>
  <style>
    :root {
      color-scheme: dark;
      --bg: #0f1117;
      --card: #161923;
      --border: rgba(255,255,255,0.09);
      --accent: #7a8cff;
      --live: #3dd68c;
      --warn: #f5a623;
      --danger: #ff5c7c;
      --fg: #eef1f8;
      --muted: #8f96aa;
    }
    * { box-sizing: border-box; }
    body {
      margin: 0; padding: 12px;
      background: var(--bg); color: var(--fg);
      font: 12.5px/1.45 -apple-system, BlinkMacSystemFont, "SF Pro Text", sans-serif;
      display: flex; flex-direction: column; gap: 10px; height: 100vh;
    }
    header { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
    .brand { display: flex; align-items: center; gap: 7px; font-weight: 600; font-size: 13px; }
    .dot { width: 8px; height: 8px; border-radius: 99px; background: var(--live); box-shadow: 0 0 8px var(--live); }
    select, textarea, input[type="text"] {
      width: 100%; background: var(--card); color: var(--fg);
      border: 1px solid var(--border); border-radius: 8px; padding: 7px 9px; font: inherit;
    }
    textarea { min-height: 74px; resize: vertical; }
    textarea:focus, select:focus { outline: 1px solid var(--accent); border-color: var(--accent); }
    .chips { display: flex; flex-wrap: wrap; gap: 5px; }
    .chip {
      font-size: 11px; padding: 3px 8px; border-radius: 999px;
      background: rgba(122,140,255,0.13); color: #b8c2ff;
      border: 1px solid rgba(122,140,255,0.28); cursor: pointer;
    }
    .chip:hover { background: rgba(122,140,255,0.24); }
    .dial { display: grid; grid-template-columns: repeat(3, 1fr); gap: 4px; background: var(--card); padding: 3px; border-radius: 8px; border: 1px solid var(--border); }
    .dial button { padding: 5px 6px; font-size: 11px; border: none; border-radius: 6px; background: transparent; color: var(--muted); }
    .dial button.active { background: rgba(122,140,255,0.22); color: var(--fg); }
    .row { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
    button {
      border: 1px solid var(--border); border-radius: 8px; padding: 6px 11px;
      font: 600 12px/1 inherit; cursor: pointer; background: var(--card); color: var(--fg);
    }
    button.primary { background: var(--accent); color: #0b0d13; border-color: transparent; }
    button.warn { background: rgba(245,166,35,0.18); color: var(--warn); border-color: rgba(245,166,35,0.4); }
    button.danger { background: rgba(255,92,124,0.16); color: var(--danger); border-color: rgba(255,92,124,0.35); }
    .card {
      background: var(--card); border: 1px solid var(--border);
      border-radius: 10px; padding: 9px 10px;
    }
    #feed { flex: 1; overflow-y: auto; display: flex; flex-direction: column; gap: 6px; }
    .step { font-size: 11.5px; padding: 6px 8px; border-radius: 7px; background: rgba(255,255,255,0.03); }
    .step .idx { color: var(--accent); font-weight: 600; margin-right: 5px; }
    .muted { color: var(--muted); font-size: 11px; }
    #selectionBanner, #workspaceCard, #trustBar { display: none; font-size: 11px; }
    #selectionBanner { border-color: rgba(122,140,255,0.4); }
  </style>
</head>
<body>
  <header>
    <div class="brand"><span class="dot"></span><span>Hollow Co-Pilot</span></div>
    <span id="connLabel" class="muted">Connecting…</span>
  </header>

  <select id="profileSelect" title="Target Profile"></select>

  <div class="dial" id="presenceDial" role="group" aria-label="Agent Presence Dial">
    <button type="button" data-mode="whisper">Whisper</button>
    <button type="button" data-mode="co_pilot">Co-Pilot</button>
    <button type="button" data-mode="cockpit" class="active">Cockpit</button>
  </div>

  <div id="trustBar" class="card">
    <div class="row">
      <span id="trustSummary" class="muted">Site trust</span>
      <button id="resetTrustBtn" type="button" style="padding:2px 7px;font-size:10px;">Reset</button>
    </div>
  </div>

  <div id="selectionBanner" class="card">
    <div class="row">
      <strong>Selected Context</strong>
      <button id="clearSelectionBtn" style="padding:2px 6px;font-size:10px;">Clear</button>
    </div>
    <div id="selectionPreview" class="muted" style="margin-top:4px;"></div>
  </div>

  <div class="chips" id="chipStrip"></div>

  <textarea id="taskInput" placeholder="Ask Hollow to act on this tab… Use @Tab1 or @vault:alias"></textarea>

  <div class="row">
    <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">
      <label class="muted" style="display:flex;align-items:center;gap:4px;cursor:pointer;">
        <input type="checkbox" id="autoApproveToggle" /> Auto-Approve
      </label>
      <label class="muted" style="display:flex;align-items:center;gap:4px;cursor:pointer;">
        <input type="checkbox" id="approveToggle" /> Step-by-step
      </label>
      <select id="maxStepsSelect" title="Step limit for this browser" style="width:auto;padding:4px 7px;font-size:11px;">
        <option value="12">12 steps</option>
        <option value="24" selected>24 steps</option>
        <option value="40">40 steps</option>
        <option value="75">75 steps</option>
        <option value="120">120 steps</option>
        <option value="200">200 steps</option>
      </select>
    </div>
    <button id="runBtn" class="primary">Run ↵</button>
  </div>

  <div id="liveControls" class="card" style="display:none;">
    <div class="row">
      <strong id="liveStateLabel">Running</strong>
      <div style="display:flex;gap:5px;flex-wrap:wrap;">
        <button id="liveMoreStepsBtn" type="button" title="Add 15 steps to this live run">+15 Steps</button>
        <button id="liveAutoApproveBtn" type="button">⚡ Auto-Approve</button>
        <button id="yieldBtn" class="warn">Take Over</button>
        <button id="resumeBtn" class="primary" style="display:none;">Approve / Continue</button>
        <button id="cancelBtn" class="danger">Stop</button>
      </div>
    </div>
    <div id="gateReason" class="muted" style="margin-top:5px;"></div>
  </div>

  <div id="workspaceCard" class="card">
    <strong id="wsGoal">Workspace</strong>
    <div id="wsMilestones" class="muted" style="margin-top:4px;"></div>
  </div>

  <div id="feed" class="card">
    <div class="muted">Shortcuts: ⌘K Spotlight · ⌃Space Fill · Tab Apply · ⌘Z Undo · ⌥Click Pick · ⌘⇧E Snip</div>
  </div>

  <script src="sidepanel.js"></script>
</body>
</html>
"#;

const SIDEPANEL_JS: &str = r##"
(async () => {
  const profileSelect = document.getElementById("profileSelect");
  const presenceDial = document.getElementById("presenceDial");
  const trustBar = document.getElementById("trustBar");
  const trustSummary = document.getElementById("trustSummary");
  const resetTrustBtn = document.getElementById("resetTrustBtn");
  const chipStrip = document.getElementById("chipStrip");
  const taskInput = document.getElementById("taskInput");
  const autoApproveToggle = document.getElementById("autoApproveToggle");
  const approveToggle = document.getElementById("approveToggle");
  const maxStepsSelect = document.getElementById("maxStepsSelect");
  const runBtn = document.getElementById("runBtn");
  const liveControls = document.getElementById("liveControls");
  const liveStateLabel = document.getElementById("liveStateLabel");
  const gateReason = document.getElementById("gateReason");
  const liveMoreStepsBtn = document.getElementById("liveMoreStepsBtn");
  const liveAutoApproveBtn = document.getElementById("liveAutoApproveBtn");
  const yieldBtn = document.getElementById("yieldBtn");
  const resumeBtn = document.getElementById("resumeBtn");
  const cancelBtn = document.getElementById("cancelBtn");

  autoApproveToggle.addEventListener("change", () => {
    if (autoApproveToggle.checked) approveToggle.checked = false;
  });
  approveToggle.addEventListener("change", () => {
    if (approveToggle.checked) autoApproveToggle.checked = false;
  });
  const workspaceCard = document.getElementById("workspaceCard");
  const wsGoal = document.getElementById("wsGoal");
  const wsMilestones = document.getElementById("wsMilestones");
  const feed = document.getElementById("feed");
  const connLabel = document.getElementById("connLabel");
  const selectionBanner = document.getElementById("selectionBanner");
  const selectionPreview = document.getElementById("selectionPreview");
  const clearSelectionBtn = document.getElementById("clearSelectionBtn");

  let cfg = { api_origin: "http://127.0.0.1:8787", bearer_token: "" };
  let cachedProfiles = [];
  let selectedText = null;
  let activeTaskId = null;
  let pollTimer = null;

  try {
    const res = await fetch(chrome.runtime.getURL("config.json"));
    cfg = await res.json();
  } catch (_) {}

  function node(tag, className, text) {
    const n = document.createElement(tag);
    if (className) n.className = className;
    if (text !== undefined && text !== null) n.textContent = String(text);
    return n;
  }

  async function api(path, opts = {}) {
    const headers = Object.assign(
      { "Authorization": `Bearer ${cfg.bearer_token}`, "Content-Type": "application/json" },
      opts.headers || {}
    );
    const resp = await fetch(`${cfg.api_origin}${path}`, Object.assign({}, opts, { headers }));
    if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
    if (resp.status === 204) return null;
    return resp.json();
  }

  function syncDialHighlight(mode) {
    for (const btn of presenceDial.querySelectorAll("button[data-mode]")) {
      btn.classList.toggle("active", btn.getAttribute("data-mode") === mode);
    }
  }

  async function reportSidepanelPresence(open, modeOverride) {
    const pid = (profileSelect && profileSelect.value) || cfg.default_profile_id;
    if (!pid) return;
    const payload = { open: Boolean(open) };
    if (modeOverride) payload.agent_presence = modeOverride;
    try {
      await fetch(`${cfg.api_origin}/profiles/${pid}/sidepanel-presence`, {
        method: "POST",
        keepalive: true,
        headers: {
          "Authorization": `Bearer ${cfg.bearer_token}`,
          "Content-Type": "application/json"
        },
        body: JSON.stringify(payload)
      });
    } catch (_) {}
  }

  for (const btn of presenceDial.querySelectorAll("button[data-mode]")) {
    btn.addEventListener("click", async () => {
      const mode = btn.getAttribute("data-mode");
      syncDialHighlight(mode);
      await reportSidepanelPresence(true, mode);
    });
  }

  window.addEventListener("pagehide", () => { reportSidepanelPresence(false); });
  document.addEventListener("visibilitychange", () => {
    reportSidepanelPresence(document.visibilityState === "visible");
  });

  function insertChip(token) {
    const cur = taskInput.value;
    taskInput.value = cur ? `${cur.trimEnd()} ${token} ` : `${token} `;
    taskInput.focus();
  }

  async function refreshTrust(pid) {
    if (!pid) {
      trustBar.style.display = "none";
      return;
    }
    try {
      const rows = await api(`/profiles/${pid}/trust`);
      if (rows && rows.length) {
        const autoCount = rows.filter((r) => r.autonomy_tier === "auto_reversible").length;
        trustSummary.textContent = `Learned site trust: ${rows.length} origin(s)${autoCount ? ` · ${autoCount} Auto+⌘Z` : ""}`;
        trustBar.style.display = "block";
      } else {
        trustBar.style.display = "none";
      }
    } catch (_) {
      trustBar.style.display = "none";
    }
  }

  resetTrustBtn.onclick = async () => {
    const pid = profileSelect.value;
    if (!pid) return;
    try {
      await api(`/profiles/${pid}/trust`, { method: "DELETE" });
      trustBar.style.display = "none";
    } catch (_) {}
  };

  async function refreshContext() {
    try {
      const profiles = await api("/profiles");
      cachedProfiles = profiles || [];
      connLabel.textContent = "Live";
      profileSelect.textContent = "";
      for (const p of cachedProfiles) {
        const opt = document.createElement("option");
        opt.value = p.id;
        opt.textContent = p.name;
        if (cfg.default_profile_id && p.id === cfg.default_profile_id) opt.selected = true;
        profileSelect.appendChild(opt);
      }
      const activeProf = cachedProfiles.find((p) => p.id === profileSelect.value);
      const curMode = (activeProf && activeProf.settings && activeProf.settings.agent_presence) || cfg.default_presence || "co_pilot";
      syncDialHighlight(curMode);
      reportSidepanelPresence(true);
      await refreshChips();
    } catch (_) {
      connLabel.textContent = "Offline";
    }
  }

  async function refreshChips() {
    chipStrip.textContent = "";
    const pid = profileSelect.value;
    const activeProf = cachedProfiles.find((p) => p.id === pid);
    if (activeProf && activeProf.settings) {
      if (activeProf.settings.agent_presence) {
        syncDialHighlight(activeProf.settings.agent_presence);
      }
      if (activeProf.settings.default_max_steps) {
        const want = String(activeProf.settings.default_max_steps);
        if (![...maxStepsSelect.options].some((o) => o.value === want)) {
          const custom = document.createElement("option");
          custom.value = want;
          custom.textContent = `${want} steps`;
          maxStepsSelect.appendChild(custom);
        }
        maxStepsSelect.value = want;
      } else {
        maxStepsSelect.value = "24";
      }
    }
    await refreshTrust(pid);
    if (pid) {
      try {
        const tabs = await api(`/profiles/${pid}/tabs`);
        tabs.slice(0, 3).forEach((t, idx) => {
          const shortTitle = (t.title || t.url || `Tab ${idx + 1}`).slice(0, 16);
          const c = node("span", "chip", `@Tab${idx + 1} · ${shortTitle}`);
          c.onclick = () => insertChip(`@Tab${idx + 1}`);
          chipStrip.appendChild(c);
        });
      } catch (_) {}
    }
    try {
      const secrets = await api("/vault/secrets");
      secrets.slice(0, 3).forEach((s) => {
        const c = node("span", "chip", `@vault:${s.alias}`);
        c.onclick = () => insertChip(`@vault:${s.alias}`);
        chipStrip.appendChild(c);
      });
    } catch (_) {}
    try {
      const playbooks = await api("/playbooks");
      playbooks.slice(0, 3).forEach((pb) => {
        const c = node("span", "chip", `▶ ${pb.name}`);
        c.title = pb.description || "Run saved playbook";
        c.onclick = async () => {
          if (!pid) return;
          connLabel.textContent = `Running ${pb.name}…`;
          try {
            const res = await api(`/profiles/${pid}/playbooks/${pb.id}/run`, {
              method: "POST",
              body: JSON.stringify({ params: {} })
            });
            connLabel.textContent = res && res.passed ? `✓ ${pb.name}` : "Playbook failed";
          } catch (e) {
            connLabel.textContent = e.message;
          }
        };
        chipStrip.appendChild(c);
      });
    } catch (_) {}
  }

  function renderTask(view) {
    activeTaskId = view.id;
    const isLive = ["queued", "launching", "running", "awaiting_human", "verifying"].includes(view.state);
    liveControls.style.display = isLive ? "block" : "none";
    const stepCount = (view.steps || []).length;
    const stepCap = view.max_steps || Number(maxStepsSelect.value) || 24;
    liveStateLabel.textContent = `${view.state.replace("_", " ").toUpperCase()} · ${stepCount}/${stepCap}`;
    liveMoreStepsBtn.dataset.maxSteps = String(stepCap);
    const awaiting = view.state === "awaiting_human";
    yieldBtn.style.display = awaiting ? "none" : "inline-block";
    resumeBtn.style.display = awaiting ? "inline-block" : "none";
    const isAuto = Boolean(view.auto_approve);
    liveAutoApproveBtn.textContent = isAuto ? "⚡ Auto-Approve ON" : "⚡ Auto-Approve";
    liveAutoApproveBtn.classList.toggle("primary", isAuto);
    liveAutoApproveBtn.dataset.enabled = isAuto ? "1" : "0";
    gateReason.textContent = (view.human_gate && view.human_gate.reason) ? view.human_gate.reason : "";

    if (view.workspace && ((view.workspace.milestones && view.workspace.milestones.length) || (view.workspace.entities && view.workspace.entities.length))) {
      workspaceCard.style.display = "block";
      const ms = view.workspace.milestones || [];
      const doneCount = ms.filter((m) => m.done).length;
      wsGoal.textContent = `Workspace · ${doneCount}/${ms.length} milestones`;
      wsMilestones.textContent = ms.map((m) => `${m.done ? "✓" : "○"} ${m.label}`).join(" · ");
    } else {
      workspaceCard.style.display = "none";
    }

    feed.textContent = "";
    for (const s of (view.steps || [])) {
      const div = node("div", "step");
      const head = node("div", "");
      head.append(node("span", "idx", `#${s.index}`), node("strong", "", s.action.action));
      div.appendChild(head);
      div.appendChild(node("div", "muted", (s.outcome || "").slice(0, 220)));
      if (s.action && s.action.fields && s.action.fields.length) {
        div.appendChild(node("div", "muted", `✦ ${s.action.fields.length} staged field diff(s)`));
      }
      feed.appendChild(div);
    }
    if (view.result) {
      const done = node("div", "step");
      const title = node("strong", "", "Result");
      title.style.color = "#3dd68c";
      done.append(title, node("div", "", view.result));
      feed.appendChild(done);
    } else if (view.error) {
      const err = node("div", "step");
      const title = node("strong", "", "Stopped");
      title.style.color = "#ff5c7c";
      err.append(title, node("div", "", view.error));
      feed.appendChild(err);
    }
    feed.scrollTop = feed.scrollHeight;
    if (!isLive && pollTimer) {
      clearInterval(pollTimer);
      pollTimer = null;
    }
  }

  async function pollActiveTask() {
    if (!activeTaskId) return;
    try {
      const view = await api(`/tasks/${activeTaskId}`);
      renderTask(view);
    } catch (_) {}
  }

  runBtn.onclick = async () => {
    const pid = profileSelect.value;
    const task = taskInput.value.trim();
    if (!pid || !task) return;
    let activeUrl = undefined;
    try {
      const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
      if (tab && tab.url && /^https?:\/\//.test(tab.url)) activeUrl = tab.url;
    } catch (_) {}
    const chosenMaxSteps = Number(maxStepsSelect.value) || 24;
    const body = {
      task,
      url: activeUrl,
      max_steps: chosenMaxSteps,
      selected_text: selectedText || undefined,
      auto_approve: autoApproveToggle.checked,
      require_action_approval: autoApproveToggle.checked ? false : approveToggle.checked
    };
    try {
      const view = await api(`/profiles/${pid}/tasks`, { method: "POST", body: JSON.stringify(body) });
      taskInput.value = "";
      renderTask(view);
      if (pollTimer) clearInterval(pollTimer);
      pollTimer = setInterval(pollActiveTask, 900);
    } catch (e) {
      connLabel.textContent = e.message;
    }
  };

  taskInput.addEventListener("keydown", (e) => {
    if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
      e.preventDefault();
      runBtn.click();
    }
  });

  liveMoreStepsBtn.onclick = async () => {
    if (!activeTaskId) return;
    const cur = Number(liveMoreStepsBtn.dataset.maxSteps) || 24;
    const next = Math.min(200, cur + 15);
    const view = await api(`/tasks/${activeTaskId}/max-steps`, {
      method: "POST",
      body: JSON.stringify({ max_steps: next })
    });
    renderTask(view);
  };

  liveAutoApproveBtn.onclick = async () => {
    if (!activeTaskId) return;
    const next = liveAutoApproveBtn.dataset.enabled !== "1";
    const view = await api(`/tasks/${activeTaskId}/auto-approve`, {
      method: "POST",
      body: JSON.stringify({ enabled: next })
    });
    renderTask(view);
  };

  yieldBtn.onclick = async () => {
    if (!activeTaskId) return;
    const view = await api(`/tasks/${activeTaskId}/yield`, {
      method: "POST",
      body: JSON.stringify({ reason: "Operator took over from Chrome Side Panel" })
    });
    renderTask(view);
  };

  resumeBtn.onclick = async () => {
    if (!activeTaskId) return;
    const view = await api(`/tasks/${activeTaskId}/resume`, {
      method: "POST",
      body: JSON.stringify({ operator_note: "Approved / resumed from Chrome Side Panel" })
    });
    renderTask(view);
  };

  cancelBtn.onclick = async () => {
    if (!activeTaskId) return;
    const view = await api(`/tasks/${activeTaskId}/cancel`, { method: "POST" });
    renderTask(view);
  };

  clearSelectionBtn.onclick = () => {
    selectedText = null;
    selectionBanner.style.display = "none";
    chrome.storage.local.remove("hollowPendingContext");
  };

  function loadPendingSelection() {
    chrome.storage.local.get("hollowPendingContext", (res) => {
      const ctx = res && res.hollowPendingContext;
      if (ctx && ctx.selectedText) {
        selectedText = ctx.selectedText;
        selectionPreview.textContent = selectedText.slice(0, 180);
        selectionBanner.style.display = "block";
      }
    });
  }

  chrome.storage.onChanged.addListener((changes) => {
    if (changes.hollowPendingContext) loadPendingSelection();
  });

  profileSelect.onchange = refreshChips;
  loadPendingSelection();
  await refreshContext();
})();
"##;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_valid_mv3_sidepanel_extension_with_command_shortcut() {
        let root = std::env::temp_dir().join(format!("hollow-sidepanel-{}", uuid::Uuid::new_v4()));
        let cfg = SidepanelRuntimeConfig {
            api_origin: "http://127.0.0.1:8787".into(),
            bearer_token: "hlw_tok_test".into(),
            default_profile_id: Some(ProfileId::new()),
            default_profile_name: Some("Zurich".into()),
            default_presence: Some("whisper".into()),
        };
        let dir = write_sidepanel_extension(&root, &cfg).expect("write sidepanel");
        assert!(dir.ends_with(SIDEPANEL_DIR));
        let manifest_raw = std::fs::read_to_string(sidepanel_manifest_path(&root)).unwrap();
        let m: serde_json::Value = serde_json::from_str(&manifest_raw).unwrap();
        assert_eq!(m["manifest_version"], 3);
        assert_eq!(m["side_panel"]["default_path"], "sidepanel.html");
        assert_eq!(
            m["commands"]["_execute_action"]["suggested_key"]["mac"],
            "Command+Shift+A"
        );
        let perms = m["permissions"].as_array().unwrap();
        assert!(perms.iter().any(|p| p == "sidePanel"));
        assert!(perms.iter().any(|p| p == "contextMenus"));
        assert!(dir.join("sw.js").is_file());
        assert!(dir.join("sidepanel.html").is_file());
        assert!(dir.join("sidepanel.js").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }
}
