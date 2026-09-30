# Hollow Completion Design

**Date:** 2026-09-30 (AEST)  
**Status:** APPROVED  
**Repo:** `/Users/adminuser/hollow`  
**Research:** [`docs/superpowers/research/2026-09-30-hollow-completion-research.md`](../research/2026-09-30-hollow-completion-research.md)  
**Plan:** [`docs/superpowers/plans/2026-09-30-hollow-completion.md`](../plans/2026-09-30-hollow-completion.md)

---

## Goal

Finish Hollow as a **usable, honest, profile-isolated browser automation product** on macOS, with `HollowApp` as a first-class shell over the existing loopback HTTP API / MCP service layer.

Completion means:

1. Every primary UI surface that ships in HollowApp has a working backend (no 404 cookie tab).
2. README, roadmap, API tables, and keychain claims match the code.
3. Cookie import/list/delete/clear/export against a **running** profile browser (Phase 8).
4. Keychain master-key resolution is actually used by `hollow-api` / `hollow-mcp` on macOS when available.
5. Local ad-hoc `Hollow.app` bundle path is documented and gated by `just` + CI Swift tests.
6. Phase 6 stays **diagnostic only**; Phase 7 has a written threat model and recovery tests; Identity/Persona and Archives become first-class API + UI; a thin `hollow` CLI exists; `hollow-spark` is either designed or removed.

---

## Non-goals

| Out of scope | Why |
|---|---|
| App Store, TestFlight, Developer ID distribution, notarization | Explicitly locked out of this completion cycle. Ad-hoc local `codesign -` only (`apps/HollowApp/Scripts/bundle.sh`). |
| Fingerprint **spoofing**, patching, or auto-remediation | Product stance: validator reports contradictions; it does not hide them. |
| Changing the security model (non-loopback bind, token in env/argv, CORS, sandbox-on for child spawn) | Existing model is intentional; Phase 7 documents it, does not dismantle it. |
| Rewriting crates or inventing a second service layer | Prefer `service.rs` → `http.rs` / `mcp.rs` → Swift `APIClient` patterns already in tree. |
| DGX / AIUI / remote-machine constraints | Hollow is a Mac-local product; do not import those constraints. |
| Live Browser Use Cloud contract tests | External SaaS; keep decode/migrate coverage only. |
| Designing `hollow-spark` contents in this document | Deferred to Slice 11 / Task T12 decision doc. |

---

## Architecture

Unchanged topology; completion fills the missing vertical slices.

```
┌─────────────────────────────────────────────────────────────┐
│ HollowApp (SwiftUI, macOS 14+)     ← first-class product UI │
│  ServerController → Process(hollow-api)                     │
│  APIClient (Bearer) → AppModel → Views                      │
│  BrowserUseClient → api.browser-use.com (Swift-only today)  │
└───────────────────────────┬─────────────────────────────────┘
                            │ loopback HTTP + bearer token
┌───────────────────────────▼─────────────────────────────────┐
│ hollow-api / hollow-mcp / optional `hollow` CLI             │
│  http.rs / panel.rs / mcp.rs  →  service.rs (rules)         │
│  launch.rs → supervisor + proxy + gateway overrides         │
│  agent.rs  → CDP observe/act + LLM                          │
│  fingerprint.rs → validator (diagnostic)                    │
│  NEW: cookie service methods (attach → CDP Network.*)       │
│  NEW: identity / persona CRUD; archive export/import        │
└───┬─────────┬─────────┬──────────┬──────────┬───────────────┘
    │         │         │          │          │
 core     store     profile   supervisor   cdp / proxy / gateway / validator
 (Cookie,  (SQLite+  (layout+  (spawn+lock) (Network cookie helpers NEW)
  GeoIdent, crypto+   archive)
  Persona)  keychain)
```

**Invariant:** HTTP and MCP remain thin. Cookie rules, identity attach rules, and archive path rules live in `crates/api/src/service.rs` (or a sibling module called only from Service), never duplicated in handlers.

**Cookie data path (new):**

1. Profile must be running (`Launcher::debug_port` / same NotRunning → 409 pattern as `fingerprint.rs`).
2. Attach via `hollow_cdp::attach_first_page` + `CdpClient::connect`.
3. Enable Network domain; call `Network.getAllCookies` / `Network.setCookie` / `Network.deleteCookies` / clear-all via delete-each or CDP clear if available.
4. Parse import files with `hollow_core::cookie::{parse, CookieFormat::detect}` (already ~1214 LOC, unit-tested).
5. Map `Cookie` ↔ CDP params using `Cookie::cdp_domain`, `SameSite::cdp`, existing camelCase serde shape that Swift already expects.

**On-disk (unchanged):** `HOLLOW_DATA_DIR` / Application Support `Hollow/` — `hollow.db`, `master.key` (0600), `api.token` (0600), `appearance.json`, `agent.json`, `browser-theme/`, `engines/`, `profiles/<uuid>/`.

---

## Slice order (1–11)

Sequential product slices. Each slice ends testable. Dependencies flow downward only.

| # | Slice | Outcome | Primary paths |
|---|---|---|---|
| **1** | Baseline honesty | `.gitignore` covers e2e logs / `.build` / secrets noise; README documents HollowApp + honest keychain/API/MCP; Cookies UI hidden or bannered until Slice 4; first git commit on `main` excludes build artefacts and run logs | `.gitignore`, `README.md`, `ProfileDetailView.swift` / `CookiesView.swift`, git |
| **2** | Cookie CDP helpers | Typed helpers on `CdpClient` (or `crates/cdp/src/cookies.rs`) for get-all / set / delete; unit tests with mock WS where practical | `crates/cdp/src/` |
| **3** | Cookie Service + HTTP + MCP | `Service` (or dedicated module) methods; routes matching Swift client; MCP tools; unit tests on parse→service boundary | `crates/api/src/{service,http,mcp}.rs` |
| **4** | Cookie Swift re-enable + e2e | Unhide Cookies UI; WireContract updates if needed; one `#[ignore]` e2e jar round-trip | `apps/HollowApp/`, `crates/e2e/` |
| **5** | Keychain resolution | Bins prefer `KeychainKeySource` on macOS when available, then file, then env; tests for order; README matches | `crates/api/src/bin/hollow-{api,mcp}.rs`, `crates/store/src/keys.rs` |
| **6** | Bundle + CI Swift | `just bundle` / `just app-test`; CI job runs Swift tests; document ad-hoc-only distribution | `justfile`, `.github/workflows/ci.yml`, `apps/HollowApp/Scripts/bundle.sh` |
| **7** | Phase 6 closeout | Add `hollow-validator` CLI **or** remove README claim (decision in plan: **add CLI**); freeze check-id note | `crates/validator/`, `README.md` |
| **8** | Phase 7 threat + recovery | Threat-model ADR; recovery checklist; tests for stale lock / api relaunch survival already partially covered — extend | `docs/`, `crates/e2e/tests/sessions.rs`, `launch.rs` |
| **9** | Identity / Persona | Store CRUD → `ProfileSpec` fields → HTTP/MCP → Swift editor; launch applies geo from attached identity | `crates/store`, `crates/api`, `apps/HollowApp` |
| **10** | Archives API + UI | HTTP/MCP wrap `profile::archive::{export,inspect,unpack}`; Swift import/export actions | `crates/api`, `apps/HollowApp` |
| **11** | CLI + Spark decision + Polish | `hollow` CLI for common ops; Spark ADR implement-or-remove; themed-launch UX, ignore hygiene, panel/API table parity, copyright year | `crates/` new bin or `hollow-api` bin, `crates/spark`, polish files |

Slices 2–4 are one vertical (Phase 8) split for review size. Slice 11 may ship as three plan tasks (T11–T13) but is one completion gate.

---

## Success criteria

### Must (completion gate)

- [ ] `main` has an initial commit; `e2e-*-run.log`, `.DS_Store`, `target/`, `.build/`, and secrets are not in history.
- [ ] README lists `apps/HollowApp`, gateway, validator, spark; API table includes `PATCH /profiles/{id}` and cookie routes; MCP tool count matches `mcp.rs`; no claim of App Store / TestFlight / notarization.
- [ ] Cookie list/import/delete/clear work against a running profile from HollowApp without 404.
- [ ] Cookie export (Netscape and/or JSON via `core::cookie::{to_netscape,to_json}`) available over HTTP (and MCP if list/import are).
- [ ] Keychain is in the bin resolution chain on macOS; README no longer contradicts bins.
- [ ] `just app-test` and `just bundle` work locally; CI runs Swift tests on macOS.
- [ ] Phase 6 documented as diagnostic; spoofing still OOS; validator CLI claim resolved (binary exists).
- [ ] Phase 7 threat-model markdown exists; stale-lock / dead-browser reclaim covered by tests.
- [ ] Identity and Persona CRUD + attach on profiles work end-to-end in API and Swift.
- [ ] Archive export/import exposed over API and reachable from HollowApp.
- [ ] `hollow` CLI can at least health-check / list profiles / launch / stop (thin HTTP client).
- [ ] `hollow-spark` either has an approved mini-design and a first implementation slice, or is removed from the workspace with README updated.
- [ ] `just check` green; Swift tests green; local `just e2e` still green after cookie e2e addition.

### Explicitly not required

- Notarized or Developer ID–signed builds.
- App Store / TestFlight pipelines.
- Fingerprint spoofing or “undetectable” marketing language.
- Nightly ignored-e2e in CI (document manual/`workflow_dispatch` gate; optional polish).

---

## Security notes

Carry forward existing guarantees; completion must not weaken them.

| Control | Requirement through completion |
|---|---|
| Loopback bind | Still non-configurable (`hollow-api.rs`). |
| Bearer token | File `0600` only; never argv/env; Host check + duplicate-header refusal unchanged. |
| MCP | No HTTP token; process-boundary trust; do not expose stdio on multi-user hosts. |
| Proxy secrets | Sealed XChaCha20-Poly1305; `ProxyView` stays password-free. |
| Cookie APIs | Require running profile; operate only on that profile’s CDP jar; never cross profiles. Import parse already skips bad lines and caps `MAX_COOKIES_PER_IMPORT`. Cookie **values** are secrets in transit on loopback — same Host/token gate as other mutating routes. |
| Archives | Remain unsigned; path-traversal refusal in `profile::archive`; import assigns **new** profile id. API must not write outside data root. |
| Theme extension | Hollow-owned path only (`--load-extension` = code-exec). |
| Keychain | Prefer keychain when unlocked on macOS; fall back to file so headless/CI still works; never log key material. |
| Agent / Browser Use keys | Stay mode-0600 under data root; document separate surfaces. |
| App sandbox | Remains off (child process + data dir); note in threat ADR as intentional. |
| Distribution | Ad-hoc signature only; README must not imply Gatekeeper-clean distribution. |

---

## Open decisions deferred to Spark slice (Slice 11 / T12)

These are **not** blocked for Slices 1–10. Record the choice in a short ADR before implementing or deleting spark:

1. **What is `hollow-spark`?** Options: (a) home for Browser Use Cloud bridge moved out of Swift, (b) alternate local agent runtime, (c) delete the crate and drop the workspace member, (d) keep empty reservation with an expiry date.
2. **Browser Use Cloud in HollowApp:** keep as Swift-only parallel product, move behind spark/API, or remove from shipping UI for local-only positioning.
3. **AgentsView cookie capability flags:** once Slice 4 ships, presets may honestly advertise cookie manage; until then they must not.

All other research “risks/unknowns” are **decided** for this design:

| Topic | Decision |
|---|---|
| Primary product surface | HollowApp is first-class; HTTP/MCP/panel remain supported automation surfaces. |
| Keychain | Wire bins: keychain (macOS, if available) → file → env. |
| Cookies | Implement backend (do not permanently strip UI). |
| Identity/Persona | In scope this cycle (Slice 9). |
| Distribution | Ad-hoc local only; no App Store / TestFlight / notarization. |
| Git | Initialize `main` from cleaned tree as v0.1.0 baseline (Slice 1). |
| Spoofing | Remains OOS. |
| Phase 6 CLI | Implement `hollow-validator` binary (Slice 7). |

---

## Self-review checklist

- [x] No `TODO` / `TBD` / placeholder sections left for implementers to invent product scope.
- [x] No contradictions with research brief facts (cookie routes absent, bins skip keychain, spark empty, no commits, Swift ahead of API).
- [x] No App Store, TestFlight, or notarization claims.
- [x] Spoofing explicitly OOS; validator diagnostic-only.
- [x] Slice order is sequential and dependency-safe (CDP → Service → HTTP/MCP → Swift).
- [x] Patterns named: `service.rs` → `http.rs` / `mcp.rs` → `APIClient.swift`.
- [x] Research brief referenced; plan file linked.

---

## Reference anchors (from research)

| Topic | Path |
|---|---|
| HTTP router (no cookies today) | `crates/api/src/http.rs` (~63–85) |
| Service / `ProfileSpec` | `crates/api/src/service.rs` |
| MCP tools | `crates/api/src/mcp.rs` |
| Cookie domain | `crates/core/src/cookie.rs` |
| Swift cookie client | `apps/HollowApp/Sources/HollowApp/APIClient.swift` (~162–205) |
| Key bins | `crates/api/src/bin/hollow-api.rs`, `hollow-mcp.rs` |
| Keychain type | `crates/store/src/keys.rs` (`KeychainKeySource`) |
| Fingerprint attach pattern | `crates/api/src/fingerprint.rs` |
| Archive library | `crates/profile/src/archive.rs` |
| Identity / Persona types | `crates/core/src/{identity,persona}.rs` |
| Schema tables | `crates/store/src/lib.rs` (`identities`, `personas`) |
| Bundle script | `apps/HollowApp/Scripts/bundle.sh` |
| CI | `.github/workflows/ci.yml` |
| Spark stub | `crates/spark/src/lib.rs` |
