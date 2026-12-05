# Hollow — Grok Build Automation Replacement & Fallback Implementation Plan

**Date:** 2026-12-05 (AEST)
**Scope:** Replace ~35,000 lines of bespoke LLM planner, multi-agent orchestration, cognitive memory, workflow DSL, and multi-studio SwiftUI code across `crates/api` and `apps/HollowApp` with **Grok Build** (`xai-org/grok-build` — `grok agent stdio` ACP + `grok -p`) over Hollow's Tier-1 browser substrate (`hollow-mcp`), guarded by a **4-tier fail-closed Fallback Contract**.
**Companion docs:** [`2026-11-30-hollow-engine-fork.md`](../../adr/2026-11-30-hollow-engine-fork.md) · [`2026-12-04-hollow-30-day-marketing-plan.md`](./2026-12-04-hollow-30-day-marketing-plan.md) · [`2026-12-04-hollowapp-ui-ux-audit.md`](../research/2026-12-04-hollowapp-ui-ux-audit.md)

---

## Executive Summary & Architectural Cut-Line

Hollow currently carries **47,824 lines** of automation code across `crates/api` and `apps/HollowApp`, maintaining an entire bespoke AI framework alongside its core anti-detect browser substrate. Standardizing on **Grok Build** (`xai-grok-pager-bin` / `grok`) lets Hollow delete **~34,500 lines (~72%)** of custom agent machinery while gaining native Plan Mode, parallel subagent execution, `SKILL.md` extensibility, and standardized Agent Client Protocol (ACP) streaming — **without** sacrificing persona isolation, Keychain secret blinding, zero-token playbook replay, BYOM (Ollama / OpenRouter / OpenAI) support, or uptime during upstream CLI/API outages.

> [!IMPORTANT]
> **Core Architectural Invariant:** Grok Build replaces the **reasoning, planning, subagent coordination, and skill authoring layers** *above* [sessions.rs](file:///Users/adminuser/hollow/crates/api/src/sessions.rs). It **never** receives raw CDP ports, plaintext Keychain secrets, or unconstrained host shell/network tools. 100% of browser and vault interaction flows through a worker-scoped `hollow-mcp` stdio server governed by per-profile exclusive leases and `SecretTaint`.

```mermaid
flowchart TD
    UI["HollowApp & Web Panel (Prompt, Plan Card, AgentNeedsYou, Verdict)"]
    Coord["HarnessCoordinator & HarnessDriver Trait (crates/api/src/harness)"]

    subgraph Ladder["4-Tier Fallback Ladder"]
        T0["Tier 0: Compiled Trace Replay (playbooks.rs, 0 tokens, pure Rust)"]
        T1["Tier 1: Vendored Pinned grok-build (grok agent stdio / grok -p)"]
        T2["Tier 2: External ACP CLI (claude / codex / opencode stdio)"]
        T3["Tier 3: MinimalBuiltin Loop (<350 LoC OpenAI/Ollama fallback)"]
    end

    MCP["Worker-Scoped hollow-mcp (--mode=worker --profile-id --lease-id)"]
    Sub["Hollow Substrate (sessions.rs, ActionJournal, vault.rs SecretTaint, autofill.rs, Hollow Chromium.app)"]

    UI <-->|"Canonical SSE & Approvals"| Coord
    Coord -->|"Saved deterministic steps"| T0
    Coord -->|"Default interactive & LocatorMiss repair"| T1
    Coord -.->|"Failover / user preference"| T2
    Coord -.->|"Emergency zero-binary floor"| T3
    T0 --> Sub
    T1 -->|"Seatbelt + requirements.toml (--deny shell/fs/net)"| MCP
    T2 -->|"Seatbelt + worker token"| MCP
    T3 -->|"In-process tool dispatch"| MCP
    MCP -->|"1-Writer Lease + Blinded {{secret:...}} Handles"| Sub
```

---

## Codebase Inventory: Keep vs. Replace vs. Delete

| Subsystem | Current Files & Size | Disposition | Target State |
| --- | --- | --- | --- |
| **Browser & Privacy Substrate** | `hollow-cdp`, `hollow-gateway`, `hollow-validator`, `hollow-profile`, [sessions.rs](file:///Users/adminuser/hollow/crates/api/src/sessions.rs) (`1,434` LoC), [vault.rs](file:///Users/adminuser/hollow/crates/api/src/vault.rs) (`740` LoC), [autofill.rs](file:///Users/adminuser/hollow/crates/api/src/autofill.rs) (`2,737` LoC), [redact.rs](file:///Users/adminuser/hollow/crates/api/src/redact.rs) (`210` LoC) | **KEEP & HARDEN** | Add 1-writer `ProfileId` lease, `ActionJournal`, delta `Ref` snapshots, and `--mode=worker` MCP scoping. |
| **Single-Agent ReAct Loop** | [agent/mod.rs](file:///Users/adminuser/hollow/crates/api/src/agent/mod.rs), [decider.rs](file:///Users/adminuser/hollow/crates/api/src/agent/decider.rs), [decision.rs](file:///Users/adminuser/hollow/crates/api/src/agent/decision.rs), [driver.rs](file:///Users/adminuser/hollow/crates/api/src/agent/driver.rs), [prompt.rs](file:///Users/adminuser/hollow/crates/api/src/agent/prompt.rs), [tests.rs](file:///Users/adminuser/hollow/crates/api/src/agent/tests.rs) (`14,268` LoC) | **DELETE ~90%** (`-12,800` LoC) | Replaced by `crates/api/src/harness/` (`HarnessDriver` trait, `GrokBuildAcpDriver`, `ExternalAcpDriver`, `<350`-LoC `MinimalBuiltinDriver`). Retain only `@tab`/`@vault` expander (`copilot.rs`) and `SinkRiskTier` (`risk.rs`). |
| **Multi-Agent & Cognitive Memory** | [orchestrator.rs](file:///Users/adminuser/hollow/crates/api/src/orchestrator.rs) (`3,020` LoC), [cognitive.rs](file:///Users/adminuser/hollow/crates/api/src/cognitive.rs) (`1,330` LoC), [agent_memory.rs](file:///Users/adminuser/hollow/crates/api/src/agent_memory.rs) (`1,222` LoC) | **DELETE 100%** (`-5,572` LoC) | Replaced by Grok Build native parallel subagents + per-profile chrooted `profiles/<id>/grok_workspace/AGENTS.md` & `.grok/` memory. |
| **Workflows & Playbooks** | [workflow.rs](file:///Users/adminuser/hollow/crates/api/src/workflow.rs) (`1,261` LoC), [practice.rs](file:///Users/adminuser/hollow/crates/api/src/practice.rs) (`340` LoC), [playbooks.rs](file:///Users/adminuser/hollow/crates/api/src/playbooks.rs) (`1,208` LoC) | **DELETE `workflow.rs` & `practice.rs`; SLIM `playbooks.rs`** (`-1,950` LoC) | Keep Tier-0 zero-token `hollow-cdp` trace replay + `pending_heals` quarantine in `playbooks.rs`; replace `AgentStep` & selector-heal reasoning with read-only `SKILL.md` + `grok -p`. |
| **Fleet Batches & Cron** | [batches.rs](file:///Users/adminuser/hollow/crates/api/src/batches.rs) (`635` LoC), [schedule.rs](file:///Users/adminuser/hollow/crates/api/src/schedule.rs) (`1,165` LoC) | **KEEP & RE-POINT** | Dispatch Tier-0 compiled traces first, invoking `HarnessCoordinator` (`grok -p`) only on `LocatorMiss` or open-ended prompts, gated by pre-launch coherence checks. |
| **macOS SwiftUI Agent Chrome** | [AgentsView.swift](file:///Users/adminuser/hollow/apps/HollowApp/Sources/HollowApp/AgentsView.swift), `AgentsStudios+*.swift`, [ProfileAgentPane.swift](file:///Users/adminuser/hollow/apps/HollowApp/Sources/HollowApp/ProfileAgentPane.swift), [LightweightAgentUX.swift](file:///Users/adminuser/hollow/apps/HollowApp/Sources/HollowApp/LightweightAgentUX.swift), [BrowserUseClient.swift](file:///Users/adminuser/hollow/apps/HollowApp/Sources/HollowApp/BrowserUseClient.swift), [TeamRunStudioViews.swift](file:///Users/adminuser/hollow/apps/HollowApp/Sources/HollowApp/TeamRunStudioViews.swift), [TaskRecipes.swift](file:///Users/adminuser/hollow/apps/HollowApp/Sources/HollowApp/TaskRecipes.swift), [ProcessLogReviewSheet.swift](file:///Users/adminuser/hollow/apps/HollowApp/Sources/HollowApp/ProcessLogReviewSheet.swift) (`15,659` LoC) | **PRUNE ~75%** (`-11,800` LoC) | Collapse into `ProfileAgentDrawer.swift` (Prompt + Grok Plan-Mode review card), [AgentNeedsYou.swift](file:///Users/adminuser/hollow/apps/HollowApp/Sources/HollowApp/AgentNeedsYou.swift), [StructuredAgentVerdictView.swift](file:///Users/adminuser/hollow/apps/HollowApp/Sources/HollowApp/StructuredAgentVerdictView.swift), and a 1-page Harness & BYOM settings card. |

---

## Phased Implementation Plan (Strangler-Fig Execution)

Every phase ends with `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cd apps/HollowApp && swift test` green so the workspace is never left in a half-torn state.

---

### Phase 0: Substrate Hardening — Session Leases, `ActionJournal`, Delta Snapshots & Worker `hollow-mcp`

**Goal:** Lock down the browser/vault boundary before connecting an external agent binary.

1. **Author ADR (`docs/adr/2026-12-05-grok-build-harness-consolidation.md`):**
   - Record the cut-line, threat model (host-egress bypass, cross-persona memory bleed, `updatedInput` secret log leaks, `SKILL.md` self-poisoning, mid-run double-execution), and the 4-tier fallback contract.
2. **Exclusive Per-Profile Writer Leases & `ActionJournal` in [sessions.rs](file:///Users/adminuser/hollow/crates/api/src/sessions.rs):**
   - Extend `SessionOpenSpec` with `exclusive_writer: bool` (default `true` for agent runs) and return a `lease_id: Uuid`.
   - Reject concurrent write-capable `open_session` calls on an already-leased `ProfileId` with `SessionError::ProfileAlreadyLeased { profile_id, holder_session_id }` (preventing parallel Grok subagents from colliding on one tab while allowing parallel subagents across *distinct* profiles).
   - Add an in-memory bounded `ActionJournal` (`VecDeque<JournalEntry>`, cap `100`) on each `ManagedSession`, recording `(step_seq, timestamp, action_kind, target_label, sink_risk: SinkRiskTier, url_after, secret_tainted: bool)`.
   - Ensure `SessionExpirePolicy::DetachKeepBrowser` triggers automatically when a `grok agent stdio` child exits or closes its pipe.
3. **Delta-Compacted `Ref` Observations in [sessions.rs](file:///Users/adminuser/hollow/crates/api/src/sessions.rs):**
   - Add `compact_delta: Option<bool>` to `SessionObserveRequest`. When `true` and the top-level document origin + `RefTable` baseline exist, emit changed/added/removed interactive `Ref` nodes plus current URL/title/scroll viewport (~75% token reduction across multi-turn MCP transcripts).
4. **Worker-Scoped Mode in [mcp/mod.rs](file:///Users/adminuser/hollow/crates/api/src/mcp/mod.rs) & [hollow-mcp.rs](file:///Users/adminuser/hollow/crates/api/src/bin):**
   - Add CLI flags `--mode=operator|worker`, `--profile-id=<uuid>`, and `--lease-id=<uuid>` to `hollow-mcp`.
   - In `worker` mode, register **only** the 12 profile-bound substrate tools (`session_observe`, `session_act`, `session_tabs`, `session_watch_network`, `session_read_network`, `session_start_recording`, `session_stop_recording`, `list_vault_secrets` [aliases & opaque `{{secret:alias.field}}` templates only — zero plaintext], `request_autofill`, `replay_trace`, `propose_playbook_heal`, `profile_coherence_audit`), pinned to `--profile-id` and `--lease-id`.
   - Explicitly omit `run_task`, `start_batch`, `delete_profile`, `export_cookies`, `export_profile`, and cross-profile `open_session` in `worker` mode.

**Phase 0 Verification:**
- Unit + integration tests in `crates/api/src/mcp/tests.rs` and `crates/api/src/sessions.rs` proving:
  - Worker `hollow-mcp` refuses cross-profile `ProfileId` arguments and omits `run_task` / `export_cookies`.
  - Two concurrent writer `open_session` calls on one `ProfileId` fail deterministically; revoking `lease_id` unlocks immediate takeover.
  - `ActionJournal` records monotonic `step_seq` and preserves `SecretTaint`.

---

### Phase 1: `HarnessEngine` Discovery, Vendored `grok-build` Packaging & `verify_harness()` Canary

**Goal:** Package and pin `xai-org/grok-build` with the same cryptographic & schema rigor as `Hollow Chromium.app`.

1. **Core Types in [profile.rs](file:///Users/adminuser/hollow/crates/core/src/profile.rs):**
   - Add `ProfileHarness` (`Vendored` [auto-uses pinned `grok-build`, degrades down the 4-tier ladder], `GrokStrict` [fails closed if `grok-build` unavailable], `ExternalAcp`, `MinimalBuiltin`), defaulting to `Vendored` with full serde backward-compatibility.
2. **Fetch & Bundle Pipeline (`scripts/fetch-harness.sh` + [justfile](file:///Users/adminuser/hollow/justfile) + [bundle.sh](file:///Users/adminuser/hollow/apps/HollowApp/Scripts/bundle.sh)):**
   - Create `scripts/fetch-harness.sh` (`just fetch-grok-build [version|archive]`): fetches or builds `xai-org/grok-build` (`xai-grok-pager-bin`, installed as `grok`), writes `<dataRoot>/harnesses/grok-build-<version>/hollow-harness.json` (`{"harness":"grok-build","version":"...","acp_schema":1,"supports_custom_endpoint":true,"sha256":"..."}`), ad-hoc signs on macOS, and writes `<dataRoot>/harnesses/current`.
   - Update `apps/HollowApp/Scripts/bundle.sh` to optionally bundle a verified `grok` binary inside `Hollow.app/Contents/Helpers/grok` when present.
3. **Sandbox & Canary Verifier (`crates/api/src/harness/engine.rs`):**
   - Generate per-profile Seatbelt profile (`profiles/<id>/grok_workspace/hollow-grok.sb` on macOS) + `requirements.toml` policy lock:
     - **Filesystem:** Read/write allowed *only* inside `profiles/<id>/grok_workspace/`; read-only on `grok` binary, system libs/certs, and read-only `skills/` mount; **deny all access** to `profiles/<other_id>/`, `hollow.db`, `api.token`, and `$HOME/.ssh` / Keychain files.
     - **Tools:** `requirements.toml` + `--deny` disables built-in `shell`/`bash`/`exec`/`write_outside_workspace` tools so only `[mcp_servers.hollow]` tools are callable.
   - Implement `verify_harness(binary, manifest)` (cached by `(path, mtime, sha256)`):
     1. Enforces `manifest.acp_schema == 1`.
     2. Boots `grok agent stdio --no-auto-update` under Seatbelt + `requirements.toml`, completes ACP `initialize` within `2s`, and verifies host shell/file tools report disabled/denied.
     3. Fails closed on mismatch or timeout, logging a structured diagnostic and triggering fallback selection.

**Phase 1 Verification:**
- Unit tests covering `hollow-harness.json` schema version refusal (`acp_schema: 999`), missing binary fallback, corrupted SHA-256 refusal, and Seatbelt profile generation blocking reads of `api.token` and sibling profile directories.

---

### Phase 2: `HarnessDriver` Trait, 4-Tier Fallback Stack & Mid-Flight Failover

**Goal:** Stand up the new `HarnessCoordinator` behind Hollow's existing `/tasks` HTTP/SSE and MCP contracts.

```mermaid
stateDiagram-v2
    [*] --> LeaseAcquired: open_session (exclusive lease_id)
    LeaseAcquired --> Tier1_GrokAcp: verify_harness() OK
    LeaseAcquired --> Tier2_ExternalAcp: Tier 1 absent & ExternalAcp configured
    LeaseAcquired --> Tier3_MinimalBuiltin: No ACP binary available

    Tier1_GrokAcp --> PlanReview: ACP Plan Mode proposed
    PlanReview --> Tier1_GrokAcp: Operator approves / edits plan
    Tier1_GrokAcp --> ApprovalGate: PreToolUse / MutateHigh / OOPIF Autofill
    ApprovalGate --> Tier1_GrokAcp: Approved (macOS or iOS Face ID)

    Tier1_GrokAcp --> FailoverCheck: Crash / 429 / ACP pipe EOF
    FailoverCheck --> ApprovalGate: ActionJournal has MutateHigh step (prevent double-submit)
    FailoverCheck --> Tier2_ExternalAcp: Read/Low-risk only (resume from live DOM + ActionJournal)
    Tier2_ExternalAcp --> Tier3_MinimalBuiltin: ExternalAcp unavailable / failed

    Tier1_GrokAcp --> VerdictCompleted: Task done
    Tier2_ExternalAcp --> VerdictCompleted: Task done
    Tier3_MinimalBuiltin --> VerdictCompleted: Task done
    VerdictCompleted --> [*]: DetachKeepBrowser & release lease_id
```

1. **Define `HarnessDriver` Trait (`crates/api/src/harness/driver.rs`):**
   ```rust
   #[async_trait::async_trait]
   pub trait HarnessDriver: Send + Sync {
       fn kind(&self) -> HarnessKind;
       async fn run_session(
           &self,
           ctx: HarnessRunContext,
           events_tx: tokio::sync::mpsc::Sender<HarnessEvent>,
           control_rx: tokio::sync::mpsc::Receiver<HarnessControl>,
       ) -> Result<HarnessOutcome, HarnessError>;
   }
   ```
   - `HarnessControl` carries `ApprovePlan { edited_steps }`, `ResolveToolApproval { approved: bool }`, `Steer { message }`, and `Cancel`.
   - `HarnessEvent` maps 1:1 into Hollow's existing `TaskEvent` / `TaskView` SSE payloads so `GET /tasks/{id}/events` and `StructuredAgentVerdictView` work without breaking wire compatibility.
2. **Implement Tier 1 (`GrokBuildAcpDriver` in `crates/api/src/harness/grok_acp.rs`):**
   - Expands `@tab` and `@vault` mentions via `copilot::expand_mentions` (preserving opaque `{{secret:...}}` handles).
   - Writes an ephemeral `0600` `GROK_CONFIG_PATH` (`profiles/<id>/grok_workspace/.grok/config.toml`) configuring:
     - Model & endpoint credentials unsealed in-memory from Keychain (supporting **xAI / Grok**, **OpenRouter**, **OpenAI**, and **Local Ollama** via custom base URL).
     - `[mcp_servers.hollow]` pointing to `hollow-mcp --mode=worker --profile-id=<id> --lease-id=<lease_id>`.
     - `PreToolUse` hook endpoint posting to loopback `POST /internal/harness/pre-tool` (authenticated by a single-run capability nonce) to intercept high-stakes DOM actions (`SinkRiskTier::High`) and OOPIF autofill approvals before execution.
   - Drives JSON-RPC over `grok agent stdio --no-auto-update`, forwarding Plan Mode proposals to `PlanReady` and final markdown + extracted entities to `VerdictCompleted`.
3. **Implement Tier 2 (`ExternalAcpDriver` in `crates/api/src/harness/external_acp.rs`):**
   - Reuses the exact same ACP JSON-RPC framing and worker-scoped `hollow-mcp` mount for any user-specified ACP agent command (`codex`, `claude`, `opencode`).
4. **Implement Tier 3 (`MinimalBuiltinDriver` in `crates/api/src/harness/minimal_builtin.rs`, `<350` LoC):**
   - Frozen, zero-binary single-file `reqwest` OpenAI `chat/completions` tool-calling loop over `session_observe` + `session_act` (capped at `25` turns, honoring `SinkRiskTier` approvals and `SecretTaint`).
5. **Implement Journaled Mid-Flight Failover (`crates/api/src/harness/coordinator.rs`):**
   - On unexpected Tier 1 termination (`EOF`, non-zero exit, `429`/`503` timeout):
     1. Revoke dead child's `lease_id` in `SessionHub`.
     2. Inspect `ActionJournal`: if any `SinkRiskTier::High` action executed or was pending, transition task to `WaitingForHuman` (`ApprovalNeeded`) with the exact journal summary so the operator confirms before resuming.
     3. Otherwise, mint a fresh `lease_id`, capture `session_observe(compact_delta=false)`, prepend the completed `ActionJournal` digest, and continue seamlessly on Tier 2 or Tier 3.

**Phase 2 Verification:**
- Mock ACP `stdio` test server simulating: (a) happy-path Plan Mode → `session_observe` → `session_act` → `VerdictCompleted`, (b) `MutateHigh` sink pause + iOS/macOS approval resume, (c) mid-run `EOF` crash after read-only steps failing over cleanly to `MinimalBuiltinDriver` without restarting from step 1, and (d) mid-run crash after a `MutateHigh` click halting safely for human confirmation.
- Verify plaintext secrets in `vault.rs` never appear in `GROK_CONFIG_PATH`, `stdio` JSON-RPC logs, or `profiles/<id>/grok_workspace/.grok/` transcripts.

---

### Phase 3: Migrate Playbooks, Skills, Batches & Schedules

**Goal:** Preserve zero-token deterministic replay at scale while moving authoring & self-healing to Grok Build.

1. **Hybrid Tier-0 Replay + Grok `LocatorMiss` Repair in [playbooks.rs](file:///Users/adminuser/hollow/crates/api/src/playbooks.rs):**
   - Retain deterministic `hollow-cdp` `Locator` step execution (`0` tokens) and `pending_heals` quarantine (`POST /playbooks/{id}/promote-heals` / `discard-heals`).
   - Replace `AgentRunner` calls inside `LocatorMissPolicy::QuarantineHeal` and `PlaybookStep::AgentStep` with `HarnessCoordinator` (`grok -p --no-auto-update --output-format streaming-json` -> Tier 2 -> Tier 3 fallback).
   - Export saved playbooks/skills into a **read-only (`0444`)** `skills/<slug>/SKILL.md` mount inside the worker workspace; any proposed selector or instruction repair must be emitted via the `propose_playbook_heal` MCP tool into `pending_heals`, never by mutating `SKILL.md` on disk.
2. **Re-Point [batches.rs](file:///Users/adminuser/hollow/crates/api/src/batches.rs) & [schedule.rs](file:///Users/adminuser/hollow/crates/api/src/schedule.rs):**
   - Switch `BatchCoordinator` and `ScheduleCoordinator` from `Arc<AgentRunner>` to `Arc<HarnessCoordinator>`.
   - Enforce pre-launch 38-check coherence verification (`evaluate_coherence`) per partition before opening browser sessions; run compiled Tier-0 traces directly and spawn per-profile isolated `HarnessCoordinator` sessions only when needed.

**Phase 3 Verification:**
- Integration test proving a 5-partition batch of a deterministic playbook executes in `0` LLM calls when selectors match, and invokes `HarnessCoordinator` *only* on the single partition where a selector misses, storing the healed locator in `pending_heals` while leaving `SKILL.md` unmodified.

---

### Phase 4: Delete Legacy Rust Automation Stack (~21,000 LoC Removed)

**Goal:** Eliminate dead code, duplicate abstractions, and unused SQLite tables once `HarnessCoordinator` powers all HTTP & MCP routes.

1. **Switch [http/mod.rs](file:///Users/adminuser/hollow/crates/api/src/http/mod.rs) & [mcp/mod.rs](file:///Users/adminuser/hollow/crates/api/src/mcp/mod.rs) to `Arc<HarnessCoordinator>`:**
   - Route `/tasks*`, `/agent/config*`, and the 7 task/config MCP tools in `operator` mode through `HarnessCoordinator`.
   - Remove `/orchestrate*` and `/agent/cognitive*` routes (or keep thin `410 Gone` / compatibility stubs if needed by older CLI builds; update `hollow` CLI subcommands to match).
2. **Delete Retired Modules:**
   - `crates/api/src/agent/{mod.rs, decider.rs, decision.rs, driver.rs, prompt.rs, registry.rs, tests.rs}` (after moving `copilot.rs`, `risk.rs`, and sealed provider `config.rs` into `crates/api/src/harness/`).
   - `crates/api/src/orchestrator.rs`
   - `crates/api/src/cognitive.rs` & `crates/api/src/http/cognitive_route_tests.rs`
   - `crates/api/src/agent_memory.rs`
   - `crates/api/src/workflow.rs`
   - `crates/api/src/practice.rs`
3. **Store Cleanup (`crates/store`):**
   - Add an idempotent SQLite migration dropping unused cognitive/blackboard tables (`orchestration_runs`, `worker_messages`, `blackboard_entries`, `episodic_logs`, `stored_skills`, `task_ledgers`, `event_triggers`) while keeping `profiles`, `proxies`, `identities`, `vault_secrets`, `autofill_*`, `playbooks`, `schedules`, and `coherence_history` untouched.

**Phase 4 Verification:**
- `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings) and `cargo test --workspace` (100% green).
- Confirm `wc -l crates/api/src/**/*.rs` reflects a net reduction of **>19,000 lines** of Rust.

---

### Phase 5: Simplify `HollowApp` SwiftUI & Web Panel (~11,800 LoC Pruned)

**Goal:** Align the desktop UI and web panel with Hollow's calm, high-contrast workbench design — surfacing Plan Mode, approvals, and clean verdicts while hiding raw developer-CLI plumbing.

1. **Prune Legacy Studio Views in `apps/HollowApp/Sources/HollowApp/`:**
   - Remove [BrowserUseClient.swift](file:///Users/adminuser/hollow/apps/HollowApp/Sources/HollowApp/BrowserUseClient.swift), [TeamRunStudioViews.swift](file:///Users/adminuser/hollow/apps/HollowApp/Sources/HollowApp/TeamRunStudioViews.swift), [TaskRecipes.swift](file:///Users/adminuser/hollow/apps/HollowApp/Sources/HollowApp/TaskRecipes.swift), [ProcessLogReviewSheet.swift](file:///Users/adminuser/hollow/apps/HollowApp/Sources/HollowApp/ProcessLogReviewSheet.swift), and consolidate `AgentsView.swift` + `AgentsStudios+*.swift` + `ProfileAgentPane.swift` + `LightweightAgentUX.swift`.
2. **Build Four Focused ACP-Backed Surfaces (using `DesignTokens` & WCAG-verified semantic `*Ink` tokens):**
   - **`ProfileAgentDrawer.swift`:** Lightweight per-profile prompt composer (`@tab` / `@vault` chips), **Grok Plan-Mode Review Card** (step list with inline edit + `Approve & Run` / `Cancel`), and compact live step indicator.
   - **[AgentNeedsYou.swift](file:///Users/adminuser/hollow/apps/HollowApp/Sources/HollowApp/AgentNeedsYou.swift):** Unified approval card for `MutateHigh` browser actions, OOPIF payment/credential fills, and mid-run failover resume confirmation.
   - **[StructuredAgentVerdictView.swift](file:///Users/adminuser/hollow/apps/HollowApp/Sources/HollowApp/StructuredAgentVerdictView.swift):** Renders final markdown, tables, harvested entities, and collapsible `ActionJournal` proof steps.
   - **Harness & Model Card (in [PreferencesView.swift](file:///Users/adminuser/hollow/apps/HollowApp/Sources/HollowApp/PreferencesView.swift) & [AppearanceView.swift](file:///Users/adminuser/hollow/apps/HollowApp/Sources/HollowApp/AppearanceView.swift)):**
     - **Automation Engine:** Status pill (`Grok Build <ver> Verified` / `Install Grok Build`) + fallback policy picker (`Automatic — Grok Build with Fallback`, `Strict Grok Build`, `External ACP CLI`, `Built-in Micro-Loop`).
     - **Model Provider (BYOM):** 1-screen selector (`xAI / Grok`, `OpenRouter`, `OpenAI`, `Local Ollama`) sealed in Keychain and materialized automatically into `GROK_CONFIG_PATH`.
3. **Update [panel.html](file:///Users/adminuser/hollow/crates/api/src/panel.html) & Docs:**
   - Remove retired cognitive/orchestrator tabs from `panel.html` and expose the unified prompt + Plan Mode approval + verdict view.
   - Update `docs/USER-GUIDE.md` and `docs/superpowers/plans/2026-12-04-hollow-30-day-marketing-plan.md` (MCP tool count & Grok Build positioning).

**Phase 5 Verification:**
- `cd apps/HollowApp && swift test` (including `wcagContrastAndSemanticInkFloorsHoldInDarkAndLight()`, `verdictFormatterParsesMarkdownTablesBulletsAndJson()`, and new `HarnessSettingsTests` + `PlanApprovalCardTests`).
- Live E2E smoke (`just check-app` + real `Hollow Chromium.app` profile run driven by `grok agent stdio` -> Plan approval -> `session_observe`/`session_act` -> `StructuredAgentVerdictView`, plus forced kill of `grok` mid-run verifying clean `ActionJournal` failover to `MinimalBuiltinDriver`).
- Rebuild and install `/Applications/Hollow.app` via `just install-app`.

---

## Open Decisions Before Execution

1. **Bundling vs. On-Demand Download of `grok-build`:** Should `Hollow.app` bundle the compiled `grok` (`xai-grok-pager`) binary directly inside `Hollow.app/Contents/Helpers/` (~25–35 MB added to `.dmg`), or download & pin it on demand into `~/Library/Application Support/Hollow/harnesses/` via `HollowApp` (matching how `Hollow Chromium.app` is installed, with Tier 3 `MinimalBuiltin` immediately usable before download)?
2. **External ACP CLI Presets (Tier 2):** Which external ACP commands should ship as 1-click presets alongside Grok Build in Preferences (`claude`, `codex`, `opencode`, plus a custom binary path), or keep Tier 2 strictly to a single "Custom ACP Command" field so the UI stays maximally simple?
3. **Legacy Cognitive/Orchestrator SQLite Data:** Confirm we can drop the unused cognitive/orchestrator SQLite tables cleanly in Phase 4 without archiving historical test runs (profile cookies, vault secrets, playbooks, proxies, and coherence history remain 100% intact).
