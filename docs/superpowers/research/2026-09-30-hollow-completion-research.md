# Hollow completion research brief

**Date:** 2026-09-30 (AEST)  
**Repo:** `/Users/adminuser/hollow`  
**Scope:** Research only — no features implemented.  
**Audience:** Parent agent / writing-plans skill for a build-to-completion plan.

---

## Product goal

Hollow is a **profile-isolated browser automation system**: each profile gets its own Chromium process, user-data directory, CDP port, and proxy, with no shared state. Geo identity and persona are designed as separate reusable entities so one coherent geo can back many cheap personas. The product surface today is a loopback, token-authenticated HTTP API plus an MCP stdio server over one service layer, a self-contained HTML control panel, and a native macOS SwiftUI shell (`HollowApp`) that spawns `hollow-api` as a child. Encryption at rest (XChaCha20-Poly1305), fail-closed proxying, DNS leak prevention, fingerprint **diagnostics** (not spoofing), and LLM-driven agent tasks against live profiles are in scope. Fingerprint spoofing, a general CLI/shell, and whatever `hollow-spark` will become are explicitly deferred or reserved.

---

## Done vs not-done matrix

| Area | State | Evidence |
|---|---|---|
| **Phase 0** Workspace, domain types, store, migrations | **Done** | `Cargo.toml` workspace; `crates/core`, `crates/store` with forward-only migrations |
| **Phase 1** Profile lifecycle, archives, engine discovery, supervisor | **Done** | `crates/profile`, `crates/supervisor`; archives export/unpack; engine discovery + vendored path |
| **Phase 2** CDP client + automation verbs | **Done** | `crates/cdp` (client, page, locate, verbs, wait, dialogs, tabs) |
| **Phase 3** Proxy manager, per-profile ports, geo | **Done** | `crates/proxy`; geo verify on start; fail-closed; e2e proxy suite green |
| **Phase 4** Encryption at rest + keychain | **Partial** | Crypto + `KeychainKeySource` exist; **bins do not use keychain** (file + env only) — see Risks |
| **Phase 5** Local HTTP API + MCP | **Done** (docs slightly stale) | `crates/api`; HTTP + MCP + panel; agent routes present |
| **Phase 6** Environment consistency validator | **In use, diagnostic only** | `crates/validator` + `POST /fingerprint`; no spoof/patch; no standalone CLI binary |
| **Phase 7** Crash recovery, hardening, threat model | **Planned / partial already** | Some stale-lock reclaim + launch reaping exist; no dedicated threat-model doc; README marks planned |
| **Phase 8** Cookie import / export / pruning | **Split: domain+UI ahead of API** | `core::cookie` (~1214 LOC) + Swift `CookiesView`/`APIClient` cookie methods; **zero cookie routes in `http.rs`** |
| **HollowApp (Swift)** | **Usable shell, not in README** | 20 source files; spawns server; profiles/proxies/agents/appearance/fingerprint wired; cookies call missing backend |
| **hollow-gateway** | **Done as library** | Session manager, budgets, override supervision; used by `api::launch` / agent |
| **hollow-spark** | **Empty reserved crate** | `description = "Reserved for future use; currently empty."` |
| **Identity / Persona entities** | **Schema + domain only** | Tables + `Profile.identity_id`/`persona_id`; **no store CRUD, no API fields on `ProfileSpec`** |
| **Archive import/export over API** | **Not exposed** | `profile::archive` exists; no HTTP/MCP tools |
| **CLI / shell** | **Explicitly absent** | README: “There is still no shell or CLI.” |
| **CI release of Hollow.app** | **Not present** | CI: Rust fmt/clippy/test + release build only; no Swift, no e2e `--ignored`, no `bundle.sh` |
| **Git history** | **None** | `main` has **no commits**; entire tree untracked |

---

## Architecture snapshot

```
┌─────────────────────────────────────────────────────────────┐
│ HollowApp (SwiftUI, macOS 14+)                              │
│  ServerController → Process(hollow-api)                     │
│  APIClient (Bearer) → AppModel → Views                      │
│  BrowserUseClient → api.browser-use.com (cloud, Swift-only) │
└───────────────────────────┬─────────────────────────────────┘
                            │ loopback HTTP + token
┌───────────────────────────▼─────────────────────────────────┐
│ hollow-api                                                  │
│  http.rs / panel.rs / mcp.rs  →  service.rs (rules)         │
│  launch.rs (Launcher)  → supervisor + proxy + gateway ovrs  │
│  agent.rs (AgentRunner) → CDP observe/act loop + LLM        │
│  fingerprint.rs → validator::collect + check                │
└───┬─────────┬─────────┬──────────┬──────────┬───────────────┘
    │         │         │          │          │
 core     store     profile   supervisor   cdp / proxy / gateway / validator
 (types)  (SQLite+  (layout+  (spawn+lock) (drive browser / SOCKS / sessions)
           crypto)   archive)
```

**On-disk** (`HOLLOW_DATA_DIR` / App Support `Hollow/`): `hollow.db`, `master.key` (0600), `api.token` (0600), `appearance.json`, `agent.json`, `browser-theme/`, `engines/<version>/`, `profiles/<uuid>/{manifest.json,data/}`.

**Workspace members:** `core`, `store`, `profile`, `supervisor`, `cdp`, `proxy`, `api`, `validator`, `gateway`, `e2e`, `spark`.

### Crate public surfaces (brief)

| Crate | Modules / exports |
|---|---|
| **core** | `browser`, `browser_theme`, `cookie`, `identity`, `persona`, `profile`, `proxy`, `skin`; domain validation |
| **store** | Migrations, `upsert/get/delete/list_profiles`, `ProxyStore`, `SecretBox`/`MasterKey`, `resolve_key` + File/Env/(macOS) Keychain sources |
| **profile** | `ProfileManager`, `Engine` discovery, `HOST_RESOLVER_RULES`, archive `export`/`inspect`/`unpack` |
| **supervisor** | `Supervisor`, `Registry`, lock + pid_start_time liveness |
| **cdp** | `CdpClient`, locate/verbs/page/wait/dialog/tabs/target |
| **proxy** | `ProxyManager`, local SOCKS5, upstream, `geo::{resolve,verify,check}` |
| **gateway** | `SessionManager`, `ActionBudget`, override apply/supervise |
| **api** | `Service`, `Launcher`, `AgentRunner`, HTTP, MCP, panel, theme_extension, fingerprint |
| **validator** | Pure `check(Snapshot, Expectation) → Report`; `collect` over CDP; probe JS |
| **e2e** | Fixtures + `#[ignore]` live Chrome tests |
| **spark** | Empty placeholder |

### HollowApp Sources inventory

| File | Role | Wired? |
|---|---|---|
| `HollowApp.swift` | Entry, async quit with grace | Yes |
| `ContentView.swift` | Sidebar nav: server / profile / proxies / agents / appearance / log | Yes |
| `ServerController.swift` | Spawn `hollow-api`, token wait, health probe, logs | Yes |
| `APIClient.swift` | Full HTTP client incl. **cookie routes that 404** | Partial |
| `AppModel.swift` | Profiles, proxies, launch, fingerprint, cookies, agent | Partial (cookies) |
| `ProfileDetailView.swift` | Edit + embed Cookies + Fingerprint | Yes UI |
| `CookiesView.swift` | List/import/delete/clear UI | **UI only — backend missing** |
| `FingerprintView.swift` | Renders `FingerprintReport` | Yes |
| `ProxiesView.swift` / `AppearanceView.swift` / `ServerView.swift` / `LogView.swift` | CRUD / skin / status / logs | Yes |
| `AgentsView.swift` | MCP/HTTP snippets + local agent config + **Browser Use Cloud** | Dual path |
| `BrowserUseClient.swift` | External cloud API v4 | Yes (Swift-only) |
| `Models.swift` / `DesignSystem.swift` / `Harmonica.swift` / `MatrixRainView.swift` / `Utils.swift` / `Validators.swift` | Models, chrome, physics, validators | Yes |

**AppModel / APIClient / ServerController gaps**

1. **Cookies:** `APIClient` calls `/profiles/{id}/cookies`, `/cookies/import`, `/cookies/delete` — **no matching routes** in `crates/api/src/http.rs` (router ends at agent config). Phase 8.
2. **Themed launch:** `APIClient.launch(themed:)` defaults `false`; UI does not clearly force vendored-engine themed mode as a first-class control.
3. **Identity/persona:** Models decode `identityId`/`personaId` but `ProfileSpec` (Rust + Swift) has no attach/create for those entities.
4. **ServerController:** Resolves binary (env → bundle → checkout); uses Application Support data root; no keychain UI; no engine-fetch UX beyond whatever user does manually.
5. **AgentsView:** Parallel products — Hollow local agent (`/task`) **and** Browser Use Cloud; cookie capability flagged in presets despite missing API.

---

## Git status

| Item | Finding |
|---|---|
| Branch | `main`, **no commits yet** |
| Recent commits | N/A — empty history |
| Working tree | Entire project untracked (`??` Cargo.toml, crates/, apps/, README, CI, justfile, logs, …) |
| Docs | **No `docs/` prior to this brief**; no `DESIGN.md` / ADR files |
| Roadmap beyond phase 6 | Phases 7–8 in README table only; no further phases; spoofing explicitly OOS |

---

## Test coverage picture

### Known greens (from run logs on disk)

| Suite | Count | Notes |
|---|---|---|
| Rust e2e live (`--ignored`) | **49** | 38 `browser` + 3 `proxy` + 8 `sessions` (`e2e-live-run.log`, exit 0) |
| Swift | **34** | 8 Harmonica + 26 WireContract (`swift-test-run.log`) |
| Approximate `#[test]` markers across crates | ~702 | Includes many unit tests; not all run in CI e2e |

### What is NOT tested (high value gaps)

| Gap | Why it matters |
|---|---|
| **Cookie HTTP/MCP/CDP service layer** | UI will 404; `core::cookie` unit-tested in isolation; no API/e2e for import into live jar |
| **HollowApp integration** | No tests for `AppModel`, real server spawn, cookie/agent UI flows; only wire JSON + physics + binary resolve |
| **Keychain path** | `KeychainKeySource` exists; bins never select it — no integration test of “default on macOS” |
| **Identity/persona lifecycle** | Schema only; no API tests |
| **Archive import/export via API** | Library tests only |
| **CI never runs** `cargo test -p hollow-e2e -- --ignored` | Proxy/DNS regressions only caught locally |
| **CI never builds/tests Swift or `bundle.sh`** | Hollow.app can rot |
| **Standalone `hollow-validator` CLI** | Documented; **no `[[bin]]`** |
| **Browser Use Cloud** | Decode/migrate tests only; no live API tests (expected) |
| **Threat / crash-recovery scenarios** beyond stale lock e2e | Phase 7 unfinished |

---

## Phase 6 validator — diagnostic status & “complete”

**Current meaning (by design):** attach to a **running** profile browser, run read-only probe JS, produce `Report` of contradictions. Does **not** patch, spoof, or hide. Wired as `POST /profiles/{id}/fingerprint` + MCP `fingerprint_profile` + Swift `FingerprintView`.

**Checks in `validator::check` today:** automation globals, `navigator.webdriver`, headless markers, platform agreement, client-hints platform, GPU/software renderer, plugins, `window.chrome`, webdriver attribute, iframe instrumentation, UA brands, permissions, sane numbers, screen size, languages, `appVersion` vs UA.

**“Complete” for phase 6 (diagnostic) would mean:**

1. Documented check catalog stable (ids + severities + remedies) — largely true in code.
2. Fingerprint route + UI + MCP all consistent — **true**.
3. Optional standalone CLI (`hollow-validator`) with expectation file — **claimed in README, not built**.
4. Explicit product stance: green = “checked and clean”, never “undetectable” — **true**.
5. **Not** in scope for “complete”: spoofing, auto-remediation, third-party uniqueness sites (explicitly rejected in `fingerprint.rs` docs).

Phase 6 can be marked **done-as-diagnostic** once the CLI claim is either implemented or removed from README; functionally the in-process validator is already shipping.

---

## `hollow-spark` — intended future?

```
// crates/spark/src/lib.rs
//! Reserved crate name. No contents yet; the workspace member exists so the
//! name cannot drift while the design that belongs here is decided.
```

**Interpretation:** name reservation only. No DESIGN/ADR. Possible futures (inference only, needs user decision): Spark-related agent runtime, Browser-Use-adjacent local driver, or a future “spark” UI/automation layer. **Do not implement until product decides.** AgentsView’s Browser Use Cloud path is currently Swift-side and does not live in this crate.

---

## Scripts, justfile, CI, Hollow.app release path

| Mechanism | What it does | Gap |
|---|---|---|
| `justfile` | `build`, `release`, `test`, `e2e`, `check`, `check-all`, `fetch-engine`, `serve-api`, `serve-mcp` | **No Swift / bundle / app test recipes** |
| `scripts/fetch-engine.sh` | Pins Chrome for Testing under `$HOLLOW_DATA_DIR/engines` | Requires `HOLLOW_DATA_DIR`; not invoked by app |
| `apps/HollowApp/Scripts/bundle.sh` | `cargo build hollow-api` + `swift build` → `build/Hollow.app` + ad-hoc codesign; binary in `Contents/Resources/hollow-api` | Local only; ad-hoc not distribution identity |
| `.github/workflows/ci.yml` | macOS-14: fmt, clippy `-D warnings`, `cargo test --workspace`; then release build | No ignored e2e, no Swift, no bundle artifact |
| Built app on disk | `apps/HollowApp/build/Hollow.app` exists (Hollow + hollow-api) | Not gated by CI |

---

## Security / crypto / keychain — status vs gaps

**Strong / present**

- Proxy passwords sealed XChaCha20-Poly1305 + AAD bound to row; plaintext never on disk (store tests).
- `ProxyView` has no password field (compile-time boundary).
- Loopback-only bind; bearer token in `0600` file (not argv/env); Host check vs DNS rebinding; duplicate header refusal.
- Panel `GET /` unauthenticated but Host-gated; token in document; no CORS; fail-closed render.
- Fail-closed proxy (no direct fallback); no loopback/link-local relay; `MAP * ~NOTFOUND` + loopback EXCLUDE.
- Theme extension path is Hollow-owned only (`--load-extension` treated as code-exec primitive).
- Archives: path traversal refused; unsigned (documented).

**Gaps / mismatches**

| Issue | Evidence |
|---|---|
| README Phase 4 “keychain integration **done**” vs bins | `hollow-api.rs` / `hollow-mcp.rs` only `FileKeySource` + `EnvKeySource`; `KeychainKeySource` **never constructed** |
| README table: keychain “default on macOS” | Contradicted by bin resolution order (file first) |
| Cookie API missing | Swift can claim cookie manage capability; server cannot |
| No formal Phase 7 threat-model doc | Security notes live in README only |
| App sandbox off | `HollowApp.entitlements`: `app-sandbox` false (needed for child process / data dir — intentional?) |
| Agent API key in `agent.json` 0600 | Documented; Browser Use key stored under data root as `browser-use-config.json` (Swift) — separate secret surface |
| MCP has no token | Documented as process-boundary trust — correct, but callers must not expose stdio |

---

## Concrete remaining work (ranked)

### P0 — Ship blockers (MVP Hollow.app + honest core)

1. **Implement Phase 8 cookie HTTP (+ service + CDP) or hide the UI**  
   - Evidence: `http.rs` router has no `/cookies*`; `APIClient.swift:168–205` and `AppModel.swift:338–400` call them; README Phase 8 “planned”.  
   - Need: list/import/delete/clear against running browser via `Network.getAllCookies` / `Network.setCookie` / delete; wire `core::cookie::parse`; MCP tools optional for MVP.

2. **First git commit / baseline**  
   - Evidence: `git status` — no commits. Without history, release/CI/review is undefined.

3. **Wire or demote keychain claim**  
   - Evidence: README Phase 4 “done” + key source table vs `crates/api/src/bin/hollow-api.rs:34–36`.  
   - Either use `KeychainKeySource` first on macOS GUI/app launches, or rewrite README to “implemented, not defaulted in bins”.

4. **Stop shipping a broken Cookies tab**  
   - Until (1): disable/hide `CookiesView` or show “not available yet” without calling API.

### P1 — Product completeness for “usable automation app”

5. **Document HollowApp in README layout + roadmap**  
   - Evidence: README “no shell or CLI”; `apps/HollowApp` is a shell; layout omits `gateway`, `validator`, `spark`, `apps/`.

6. **CI: Swift test + optional `bundle.sh` artifact; document e2e gate**  
   - Evidence: `ci.yml` Rust-only; `just e2e` exists but not in CI.

7. **README API table drift**  
   - Missing: `PATCH /profiles/{id}` (present in `http.rs:74`); MCP tool count “Eighteen” but `update_profile` exists (`mcp.rs:171`); no cookies once added.

8. **`hollow-validator` CLI or drop README claim**  
   - Evidence: README:272 vs no `[[bin]]` under `crates/validator`.

9. **Themed launch UX + engine fetch from app**  
   - Evidence: themed needs vendored engine; `fetch-engine.sh` is manual; Swift launch defaults `themed: false`.

10. **Agent + Browser Use product clarity**  
    - Evidence: `AgentsView` dual stack; `hollow-spark` empty. Decide: first-class cloud integration vs local-only vs spark destination.

### P2 — Phase 7 / hardening / identity

11. **Phase 7 crash recovery checklist**  
    - Partial: stale lock reclaim e2e (`sessions.rs`); launch reaps dead browsers (`launch.rs`). Missing: documented recovery playbook, orphan profile GC, crash of `hollow-api` mid-task, threat-model ADR.

12. **Identity / Persona as first-class API**  
    - Evidence: store tables `identities`/`personas`; `ProfileSpec` has no identity fields (`service.rs:41–56`); overrides come from `BrowserSettings` instead. Either implement CRUD + attach, or stop implying split entities in top-level “What this is”.

13. **Archive import/export HTTP/MCP**  
    - Library done (`profile::archive`); no API surface.

14. **Export cookies (Phase 8 remainder) + pruning policy**  
    - Import path designed in `core::cookie`; export/prune still open once list works.

### P3 — Polish

15. **justfile recipes:** `app-test`, `bundle`, `check-app`.  
16. **Distribution signing** beyond ad-hoc (`bundle.sh` comment).  
17. **Fill or remove `hollow-spark`.**  
18. **Panel HTML parity** with Swift (agents/fingerprint richer in app).  
19. **Ignore/cleanup** `e2e-*-run.log` from tree / gitignore.  
20. **Copyright year / Info.plist** hygiene (`© 2024` in 2026 tree).

---

## Suggested completion definitions

### MVP ship (recommended near-term)

- Cookie API implemented **or** UI removed; no dead ends in primary tabs.  
- README matches reality (HollowApp, keychain, API table, validator CLI).  
- `just check` + Swift 34 + local `just e2e` green; first commit on `main`.  
- `Scripts/bundle.sh` produces runnable Hollow.app; documented run path.  
- Keychain story honest (wired for app **or** docs corrected).  
- Phase 6 left diagnostic; spoofing still OOS.  
- Phases 7–8: cookies at least import/list/delete; crash recovery “good enough” as today’s stale-lock + reap behavior, documented.

### Full vision

- Identity/Persona CRUD + geo applied from identity entity (not only free-form settings).  
- Phase 7 threat-model ADR + automated recovery suite.  
- Cookie export + pruning.  
- Archive API.  
- CI: unit + Swift + scheduled/manual e2e + signed notarized app.  
- Decision on spark / Browser Use / local agent unification.  
- Optional CLI (`hollow` / `hollow-validator`).

---

## Risks / unknowns needing user decision

1. **Is HollowApp the primary product, or is HTTP/MCP/panel?** README still denies a shell.  
2. **Keychain default:** change bins to prefer keychain on macOS interactive, or keep file-first for headless compatibility?  
3. **Browser Use Cloud:** keep in-app, move to `hollow-spark`, or remove for local-only positioning?  
4. **Cookie phase before ship:** implement backend now, or strip UI for MVP?  
5. **Identity/Persona:** commit to API in this completion cycle, or downgrade messaging to “future”?  
6. **Distribution:** ad-hoc local only vs Developer ID + notarization?  
7. **Git:** initialize history from current tree as v0.1.0? Any secrets in untracked logs to exclude?  
8. **`hollow-spark` purpose** — name reserved without design.  
9. **Fingerprint spoofing** remains OOS — confirm still true if “completion” is sold as anti-detect (it must not be).

---

## Recommended plan phases (for writing-plans)

Bite-sized, dependency-ordered:

1. **Baseline & honesty** — Initial commit (sans logs); README sync (layout, HollowApp, API table, MCP count, keychain, validator CLI); hide or stub-banner Cookies UI.  
2. **Cookie vertical slice (Phase 8 MVP)** — CDP helpers → `Service` methods → HTTP routes → MCP tools → enable Swift UI → unit + one e2e jar round-trip.  
3. **Keychain decision** — Implement bin/app resolution order **or** doc fix + tests for chosen order.  
4. **App release path** — `just bundle` / `just app-test`; CI job for Swift tests; document Application Support data dir + fetch-engine for themed.  
5. **Phase 6 closeout** — Add `hollow-validator` bin **or** delete claim; freeze check id list in short docs note.  
6. **Phase 7 lite** — Threat-model markdown; orphan/stale recovery checklist; tests for api crash / relaunch; task runner survival policy.  
7. **Identity/Persona (optional track)** — Store CRUD → API → Swift editor → apply geo from identity at launch.  
8. **Archives API (optional)** — Export/import endpoints + UI.  
9. **Product unification** — Decide Browser Use vs spark vs local agent; implement or remove.  
10. **Polish** — Signing, CI e2e nightly, ignore logs, panel parity.

---

## Appendix A — Roadmap quote (README)

> Status: **Phases 0–5 complete.** … Phase 6 … **in use, diagnostic only**. Phase 7 Crash recovery… **planned**. Phase 8 Per-profile cookie import, export and pruning **planned**.  
> Fingerprint **spoofing** is out of scope.

## Appendix B — File anchors (quick index)

| Topic | Anchor |
|---|---|
| Roadmap table | `README.md:91–108` |
| HTTP router | `crates/api/src/http.rs:63–85` |
| Cookie domain types | `crates/core/src/cookie.rs` |
| Swift cookie client | `apps/HollowApp/Sources/HollowApp/APIClient.swift:162–205` |
| Key resolution (bins) | `crates/api/src/bin/hollow-api.rs:34–36` |
| Keychain type | `crates/store/src/keys.rs:175–236` |
| Spark stub | `crates/spark/src/lib.rs` |
| Bundle script | `apps/HollowApp/Scripts/bundle.sh` |
| CI | `.github/workflows/ci.yml` |
| Validator `check` | `crates/validator/src/lib.rs:276–305` |
| Fingerprint philosophy | `crates/api/src/fingerprint.rs:1–36` |

## Appendix C — What this research did not do

- Did not implement features.  
- Did not run a fresh full `cargo test` / e2e / swift test (relied on on-disk logs + source inventory).  
- Did not invent a design for `hollow-spark`.  
- Found **no** `DESIGN.md` / ADR beyond README security & roadmap prose.
