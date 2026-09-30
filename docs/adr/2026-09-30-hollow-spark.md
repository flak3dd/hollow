# ADR: hollow-spark purpose and Browser Use Cloud placement

- **Status:** Accepted
- **Date:** 2026-09-30
- **Context:** `crates/spark` was an empty workspace reservation. Design open
  decisions asked whether Browser Use Cloud belongs in Rust, stays Swift-only,
  or the crate should be deleted. Leaving an empty “Reserved for future use”
  member without a decision is not allowed.

## Options considered

| Option | Summary |
|---|---|
| **(a)** Move Browser Use Cloud bridge into `hollow-spark` | Full HTTP client + run lifecycle leave Swift. Large rewrite; Swift UI already ships decode/migrate coverage. |
| **(b)** Alternate local agent runtime | Overlaps `AgentRunner` / MCP / HTTP task routes already in `hollow-api`. |
| **(c)** Delete the crate | Honest and small, but loses a shared place for the on-disk Browser Use config contract that HollowApp already writes. |
| **(d)** Keep empty with expiry | Explicitly rejected by the completion plan. |

## Decision

1. **Browser Use Cloud runtime stays Swift-only** in HollowApp
   (`BrowserUseClient`, `AgentsView`). No Rust HTTP client for
   `api.browser-use.com` in this cycle.
2. **`hollow-spark` owns the shared Browser Use Cloud *config* contract** for
   `<data_root>/browser-use-config.json`: model-tier enum, load/save with
   legacy model-id migration (`bu-ultra` and unknown → `auto`), and a light
   API-key shape check. HollowApp remains the writer today; Rust tools and a
   future API/CLI can read the same file without depending on Swift.
3. Agents / MCP local automation remain in `hollow-api` (unchanged).

## Consequences

- Workspace member `hollow-spark` is no longer empty; README describes the
  config surface, not a vague reservation.
- AgentsView / Browser Use Cloud product positioning stays “parallel Swift
  cloud product + local Hollow agents”, not “moved behind spark HTTP”.
- Expanding spark into a full cloud bridge (option a) would be a new ADR.

## Non-goals

- Calling Browser Use Cloud from Rust.
- Replacing Hollow’s local agent runner.
- App Store / notarization distribution of any spark tooling.
