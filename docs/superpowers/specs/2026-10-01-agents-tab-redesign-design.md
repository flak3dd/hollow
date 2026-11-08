# Agents tab redesign — design

**Date:** 2026-10-01  
**Status:** Approved for planning (UI IA; no API rewrite)  
**Product:** Hollow.app (Swift shell + existing `hollow-api` agent/task routes)

## Problem

The Agents tab is a global settings + run console disconnected from the profile browser the user is actually steering. Day-to-day automation feels like a separate product surface instead of a copiloting loop on the live profile.

## Goals

- Run and watch agent tasks **from the selected profile**, beside Launch / Cookies / identity context.
- Keep a **hub** for endpoints, keys, recipes, and cross-profile history.
- Reuse existing HTTP/MCP task + agent-config APIs; no new backend protocol for v1.

## Non-goals (v1)

- Embedding Chrome inside Hollow.
- Floating overlay on the Chrome window.
- Multi-thread chat / multi-agent rooms.
- Starting Browser Use Cloud runs from the profile pane.
- Changing CDP step semantics or the LLM agent loop in Rust.

> The second is now built: an **in-page bar** (task field + Run) is injected
> into every page of a launched profile by the gateway's tab watcher. See
> `crates/gateway/src/overlay.js` and README § *Agentic automation*.

## Decision summary

| Choice | Decision |
|--------|----------|
| Day-to-day surface | Profile → **Agent** subnav |
| Hub role | Endpoints, Browser Use config, recipes, multi-profile history |
| Interaction | Chat-style composer + live step feed (observe → decide → act) |
| Run binding | Always the open profile; auto-launch if stopped |
| Concurrency | One active local task per profile in the pane |

## Information architecture

### Profile → Agent

- Composer (task text), Run / Cancel.
- Read-only active endpoint chip with link/jump to Agents hub.
- Live step feed from task view (status, decisions, outcomes).
- Advanced disclosure (collapsed): target URL, optional site credentials already supported by the API.
- Empty / error states: endpoint missing or unreachable → banner + “Open Agents hub”.

### Sidebar → Agents (hub)

- Local endpoint catalogue (CRUD, active selection) — same `agent.json` / config API as today.
- Browser Use Cloud keys, model tier, CDP profile attach config.
- Recipe / preset library; applying a recipe navigates to the profile Agent pane with the prompt filled (or “Open on profile…” picker).
- Task history across profiles; selecting a running task can deep-link to that profile’s Agent pane.
- **No** primary duplicate “pick profile + type task” form for single-profile day-to-day.

## Data flow

1. User selects profile → Agent tab → types task → Run.
2. Client calls existing `POST /profiles/{id}/task` (or equivalent Swift `startTask`); server starts browser if needed.
3. Pane polls `GET /tasks/{id}` (and/or list filter) to refresh steps until terminal state.
4. Cancel → existing cancel route.
5. Hub lists all tasks; config mutations stay on hub only.

## Swift shape (implementation hint)

- Split `AgentsView.swift`: hub remains Agents; extract `ProfileAgentPane` into profile subnav (`ProfileDetailView` tabs).
- Shared models for `AgentTaskView` / config already on `AppModel` / `APIClient`.
- Keyboard: optional ⌘⇧A focuses profile Agent composer when a profile is selected (nice-to-have).

## Trust & safety

- Step feed must not display API keys or proxy passwords.
- Same profile isolation as today: task CDP only on that profile’s session.

## Success criteria

- User can Launch a profile and run a local agent task without visiting the Agents hub (if an endpoint is already configured).
- Hub is only required for first-time endpoint setup and for history / recipes / Cloud.
- No regression to existing task API or MCP tools.

## Open follow-ups (post-v1)

- “Run via Cloud” toggle on profile pane.
- Richer intervene (pause / inject note mid-run) if the agent loop gains hooks.

## Background-task lifetime

Local agent runs are **API-owned**: `hollow-api` keeps the in-memory registry and
spawned loop until Cancel/Stop or terminal state. The Swift UI only observes and
reattaches (list + poll). Pane disappear / tab switch must not cancel. Tasks die
with the `hollow-api` process (same lifetime as the app’s managed server child);
there is no separate daemon or disk resume of mid-flight runs.
