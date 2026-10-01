# Agents Tab Hybrid Redesign Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Move day-to-day local agent run/watch into a profile **Agent** subnav (composer + live step feed), and slim the sidebar **Agents** hub to endpoints, Browser Use, recipes, and multi-profile history.

**Architecture:** Swift-only IA change. Reuse `AppModel.startAgentTask` / `cancelAgentTask` / `agentTasks` and existing HTTP routes. Extract profile run UX from `AgentsView.swift` into `ProfileAgentPane`; keep hub config/recipes/history in `AgentsView`. Wire `ProfileDetailTab.agent`.

**Tech Stack:** SwiftUI HollowApp, existing `APIClient` agent APIs, DesignSystem atoms already in tree.

## Global Constraints

- Spec: `docs/superpowers/specs/2026-10-01-agents-tab-redesign-design.md`
- No Rust/API protocol changes for v1; no Cloud run from profile pane; no Chrome embed/overlay
- Leave untracked `attack_chain.py` alone
- Prefer DesignSystem (`SlabButtonStyle`, `SectionLabel`, Palette) over new one-off styles
- One active local task **shown** as primary for the open profile (other profiles’ live tasks remain visible only on hub)

## File map

| File | Role |
|------|------|
| `apps/HollowApp/Sources/HollowApp/ProfileDetailView.swift` | Add `ProfileDetailTab.agent`; host `ProfileAgentPane` |
| `apps/HollowApp/Sources/HollowApp/ProfileAgentPane.swift` | **New** — composer, run/cancel, step feed, endpoint chip, advanced disclosure |
| `apps/HollowApp/Sources/HollowApp/AgentsView.swift` | Hub only: env + endpoints + Browser Use + presets/recipes + cross-profile history; remove primary single-profile run form |
| `apps/HollowApp/Sources/HollowApp/AppModel.swift` | Helpers if needed: `liveAgentTask(for:)` / ensure refresh when pane opens (prefer thin wrappers) |
| `apps/HollowApp/Tests/...` or manual smoke | Build + tab smoke; optional UI test if suite exists |
| `README.md` (light) | One line: Agents hub vs profile Agent |

---

## Task A1: Profile Agent tab shell

**Files:** `ProfileDetailView.swift`, new `ProfileAgentPane.swift` (stub)

- [ ] Add `case agent` to `ProfileDetailTab` with display title `"Agent"`.
- [ ] Add tab button in existing subnav (same pattern as cookies/fingerprint).
- [ ] Create `ProfileAgentPane(model:profileId:)` stub showing profile name + “Agent” header.
- [ ] Switch `tab == .agent` → `ProfileAgentPane`.
- [ ] `just bundle debug` (or Swift package build) succeeds; open profile → Agent tab visible.
- [ ] Commit: `feat(ui): add Profile Agent subnav shell`

---

## Task A2: Composer + run/cancel wired to AppModel

**Files:** `ProfileAgentPane.swift`, optionally thin helpers on `AppModel`

- [ ] Composer `TextField` (axis vertical) bound to local `@State` prompt.
- [ ] Run calls `await model.startAgentTask(profileId:task:url:credentials:)` with empty/nil advanced fields for now.
- [ ] Disable Run when prompt blank or a live task already exists for this `profileId`.
- [ ] Cancel calls `model.cancelAgentTask(id:)` for that live task.
- [ ] Show endpoint chip from `model.agentConfig` (active name/base URL); if missing config, banner + button that sets sidebar selection to Agents (reuse whatever navigation hook ContentView already has, or `Notification` / binding — match existing prefs deep-link patterns if any; else temporary `Text` “Configure in Agents tab”).
- [ ] Manual smoke: with endpoint configured, Run creates a task visible in `model.agentTasks`.
- [ ] Commit: `feat(ui): profile Agent composer run/cancel`

---

## Task A3: Live step feed

**Files:** `ProfileAgentPane.swift`

- [ ] List steps for the profile’s current/most recent task from `model.agentTasks` (prefer live, else last terminal for this profile).
- [ ] Each row: step index/status + decision/outcome text already on `AgentTaskView` / step type — **do not** invent fields; mirror whatever AgentsView already renders for local task progress.
- [ ] Auto-scroll or keep latest visible; polling already via `refreshAgentTaskLoop` — ensure pane appears while loop active (call `listAgentTasks` on appear if needed).
- [ ] Empty state copy when no tasks yet.
- [ ] Commit: `feat(ui): profile Agent live step feed`

---

## Task A4: Advanced disclosure + hub deep-link polish

**Files:** `ProfileAgentPane.swift`, `ContentView.swift` if needed for hub jump

- [ ] DisclosureGroup: optional target URL + credentials list (copy UX from AgentsView local card; keep compact).
- [ ] Endpoint chip / banner taps navigate to Agents hub when a navigation path exists; otherwise document hub path in UI string.
- [ ] Commit: `feat(ui): profile Agent advanced fields + hub link`

---

## Task A5: Slim Agents hub

**Files:** `AgentsView.swift`

- [ ] Remove (or gate behind unused) the primary “pick profile + task + Run” local run card so day-to-day run isn’t duplicated.
- [ ] Keep: Hollow environment blurb, endpoint CRUD, Browser Use Cloud section, presets/recipes.
- [ ] Add or keep a **Task history** section listing `model.agentTasks` (all profiles) with profile name + status; row action “Show profile” selects that profile in the sidebar when possible.
- [ ] Recipes: on apply, set selected profile’s Agent tab and prefill prompt if straightforward; else “Copy prompt” + instruct user to open profile Agent (prefer prefill via `@State` on AppModel `pendingAgentPrompt` if needed).
- [ ] Build succeeds; hub still configures endpoints.
- [ ] Commit: `refactor(ui): Agents hub = config/history, not primary run`

---

## Task A6: Docs + verify

**Files:** `README.md` (short), optional build guide note

- [ ] Document: Profile → Agent for runs; Agents tab for endpoints / Cloud / history.
- [ ] `just bundle debug` + manual checklist: configure endpoint on hub → profile Agent run → steps update → cancel → history on hub.
- [ ] Commit: `docs: Agents hub vs profile Agent`

---

## Done when

- [ ] User can run a local agent from Profile → Agent without using the hub run form.
- [ ] Hub still manages endpoints and shows history.
- [ ] No Rust changes required; MCP tools unchanged.
