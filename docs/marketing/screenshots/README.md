# Hollow Workflow Screenshots (`docs/marketing/screenshots/`)

High-resolution (`1440×900`) native macOS renders capturing every step of the **Hollow Calm** operator workflow experience — from initial fleet overview and profile creation through route/device/engine setup, pre-flight coherence audit + 1-click Auto-fix, live isolated browser verification, hands-free autonomous agent execution, and `⌘K` keyboard control.

| Step | Screenshot | What It Shows |
| :--- | :--- | :--- |
| **01** | `01-fleet-overview.png` | **All Profiles Fleet Overview** — calm 2-column profile list with live status dots, route/device summary, and 1-click `Open`, `Auto-fix`, and `Launch / Stop`. |
| **02** | `02-create-profile.png` | **Create New Profile (`⌘N`)** — single-screen guided composer for naming a profile, selecting a device preset, and attaching a proxy route. |
| **03** | `03-configure-route-proxy.png` | **Attach Proxy & Geo Route** — slide-over `Profile Settings → Route` drawer with SOCKS5h tunnel lock, fail-closed `Require proxy`, and `Europe/Berlin` geo identity. |
| **04** | `04-configure-device-engine.png` | **Choose Device Blueprint & Browser Engine** — `Profile Settings → Device` drawer with 1-click OS presets, 48 Chrome/146 blueprints, and the `Browser engine` selector (`Standard (Vendored)` / `Hollow Fork (Native)`). |
| **05** | `05-health-audit-veto.png` | **Pre-Flight Health Audit Catches Drift** — `Frankfurt Audit` paused at `14/100 Needs fix` with plain-English findings and prominent 1-click `Auto-fix Issues`. |
| **06** | `06-health-audit-ready.png` | **Verified Coherence After Auto-Fix** — `Berlin Research` passing at `88/100 Ready` in the `Health` drawer. |
| **07** | `07-standby-ready-to-launch.png` | **Ready to Launch Standby** — quiet pre-launch canvas (`London Mobile`) showing verified route + device and single `Launch Browser` action. |
| **08** | `08-live-browser-session.png` | **Live Isolated Browser Session** — unobstructed mirrored viewport showing live AmIUnique fingerprint parity, 1-click `Route · Device · Health` header jumps, and quiet collapsed result bar. |
| **09** | `09-autonomous-agent-running.png` | **Autonomous Agent Running Hands-Free** — active vision/DOM mission with live target highlight, inline `Steer` + `Stop`, and live step progress. |
| **10** | `10-automation-settings-and-memory.png` | **Automation Controls & Memory Cloud** — `Profile Settings → Agent` drawer with Hands-free autonomy, model endpoint selector, Max Steps, Playbooks, and Memory Cloud. |
| **11** | `11-quick-jump-command-palette.png` | **Universal `⌘K` Quick Jump** — calm keyboard-first command palette over the active profile workspace. |
| **12** | `12-light-mode-workspace.png` | **Pearl-Alabaster Light Mode** — the complete active workspace in Light appearance preserving canonical contrast and palette tokens. |

## Regenerating
```bash
HOLLOW_WORKFLOW_SCREENSHOT_DIR="$PWD/docs/marketing/screenshots" \
  swift test --package-path apps/HollowApp --filter hollowCalmSimplicityShowcaseSnapshotsRender
```
