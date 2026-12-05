# ADR: Consolidating Hollow Automation onto Grok Build (`xai-org/grok-build`) with a 4-Tier Fallback Contract

**Date:** 2026-12-05
**Status:** Shipped

## Context

Hollow accumulated ~47,800 lines of automation code across `crates/api` and `apps/HollowApp` (`agent/*`, `orchestrator.rs`, `cognitive.rs`, `agent_memory.rs`, `workflow.rs`, `practice.rs`, and ~15.6k lines of SwiftUI AI studios). Maintaining a bespoke ReAct loop, multi-agent blackboard, 3-tier sleep-consolidation memory, and IDE-scale UI dilutes focus from Hollow's core moat: **isolated, coherent browser profiles (`Hollow Chromium.app`), residential proxy tunnels, blinded Keychain vault handles, OOPIF autofill, and deterministic zero-token trace replay**.

Meanwhile, **Grok Build** (`xai-org/grok-build` / `grok`) ships a production Rust agent harness supporting:
- **Agent Client Protocol (ACP)** over `stdio` (`grok agent stdio`),
- Headless streaming execution (`grok -p`),
- Interactive **Plan Mode**, parallel subagent fan-out, `SKILL.md` workflows, `PreToolUse` hooks, `GROK_CONFIG_PATH` / `requirements.toml` policy locks, and native MCP server mounting (`[mcp_servers.hollow]`),
- Custom OpenAI-compatible base URLs and API keys (preserving Bring-Your-Own-Model support for OpenRouter, OpenAI, and local Ollama alongside xAI).

## Decision

1. **Cut-Line Above `SessionHub`:** Replace Hollow's bespoke reasoning, multi-agent orchestration, cognitive memory, and workflow DSL layers with `HarnessCoordinator` (`crates/api/src/harness/`), while keeping 100% of browser control, proxy egress, coherence validation, blinded `{{secret:alias.field}}` resolution, `SecretTaint` origin locking, and DOM readback scrubbing inside `sessions.rs`, `vault.rs`, `autofill.rs`, and `redact.rs`.
2. **Worker-Scoped `hollow-mcp` (`--mode=worker`):** External agent harnesses never receive raw CDP ports, `hollow.db`, or the full 70-tool operator MCP catalog. Instead, each worker process mounts `hollow-mcp --mode=worker --profile-id=<uuid> --lease-id=<lease>`, exposing **only** 12 profile-bound session, vault-handle, autofill-proposal, trace-replay, heal-proposal, and coherence tools over loopback HTTP (`ApiForward`).
3. ** Sandbox & Policy Confinement:** Worker processes run inside a per-profile directory (`profiles/<id>/grok_workspace/`) under macOS Seatbelt (`sandbox-exec`) + `requirements.toml` denying built-in host shell, arbitrary filesystem, and direct host network tools so all web traffic traverses the profile's `hollow-proxy` tunnel.
4. **4-Tier Fail-Closed Fallback Contract:**
   - **Tier 0 (`PlaybookTraceRunner`):** Zero-token pure-Rust `hollow-cdp` trace replay (`playbooks.rs`) for saved deterministic steps and fleet batches.
   - **Tier 1 (`GrokBuildAcpDriver`):** Bundled (`Hollow.app/Contents/Resources/grok`) or pinned (`<dataRoot>/harnesses/grok-build-<ver>/`) Grok Build binary verified by `verify_harness()`.
   - **Tier 2 (`ExternalAcpDriver`):** User-selected ACP `stdio` CLI (`claude`, `codex`, `opencode`, or custom command) speaking the same `HarnessDriver` contract.
   - **Tier 3 (`MinimalBuiltinDriver`, `<350` LoC):** Embedded single-file OpenAI-compatible tool-calling loop over `SessionHub`, guaranteeing zero-binary availability offline or during upstream CLI outages.
5. **Journaled Mid-Flight Failover:** `SessionHub` maintains a monotonic `ActionJournal` and rotatable `lease_id`. When an external harness terminates mid-run, `SessionHub` rotates `lease_id` (`DetachKeepBrowser`), halts for human confirmation if any `HighStakesCommit` action ran, and otherwise resumes Tier 2/3 from live DOM state plus the `ActionJournal` digest without re-running completed steps.

## Consequences

- Deletes ~34,500 lines of bespoke Rust and SwiftUI automation code while preserving `/tasks` HTTP/SSE and operator MCP backward compatibility.
- Eliminates cross-persona memory contamination by chrooting `.grok/` workspace state inside each profile's isolated directory.
- Keeps batch/playbook marginal token cost at zero (`Tier 0`) unless a selector misses (`QuarantineHeal` via `propose_playbook_heal` into `pending_heals`, with `SKILL.md` mounted read-only).
