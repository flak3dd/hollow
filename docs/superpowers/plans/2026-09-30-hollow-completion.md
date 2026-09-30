# Hollow Completion Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Finish Hollow as a usable macOS product: honest docs/git baseline, Phase 8 cookies end-to-end (CDP → Service → HTTP/MCP → Swift + e2e), keychain wired in bins, ad-hoc Hollow.app via just + CI Swift, Phase 6 validator CLI, Phase 7 threat ADR + recovery tests, Identity/Persona + Archives first-class, thin `hollow` CLI, spark implement-or-remove, then polish — without App Store/TestFlight/notarization or fingerprint spoofing.

**Architecture:** Keep the existing Rust workspace service layer. All product rules live in `crates/api` service (or modules it owns); `http.rs` and `mcp.rs` stay thin; Swift `APIClient` / `AppModel` consume the same JSON shapes. Cookie ops attach to a running profile’s CDP port the same way `fingerprint.rs` does. HollowApp remains the first-class GUI; loopback HTTP + MCP remain automation surfaces. Distribution is local ad-hoc `codesign -` only.

**Tech Stack:** Rust workspace + Swift HollowApp + just + GitHub Actions macOS

## Global Constraints
- No App Store / TestFlight / notarization required
- Fingerprint spoofing out of scope
- Prefer existing patterns in crates/api service → http → mcp → Swift APIClient
- machine work on Mac; do not introduce DGX AIUI constraints into Hollow
- Initial git commit excludes e2e-*-run.log, .DS_Store, target/, .build/, secrets

**Design:** [`docs/superpowers/specs/2026-09-30-hollow-completion-design.md`](../specs/2026-09-30-hollow-completion-design.md)  
**Research:** [`docs/superpowers/research/2026-09-30-hollow-completion-research.md`](../research/2026-09-30-hollow-completion-research.md)

---

## File Structure

```
hollow/
├── .gitignore                          # T1: e2e logs, .build, swift logs, secrets noise
├── README.md                           # T1/T5/T7/T13: honesty + API/MCP/HollowApp
├── justfile                            # T6: bundle, app-test, check-app
├── .github/workflows/ci.yml            # T6: Swift test job
├── docs/
│   ├── superpowers/
│   │   ├── research/2026-09-30-hollow-completion-research.md
│   │   ├── specs/2026-09-30-hollow-completion-design.md
│   │   └── plans/2026-09-30-hollow-completion.md   # this file
│   ├── adr/
│   │   ├── 2026-09-30-threat-model.md              # T8
│   │   └── 2026-09-30-hollow-spark.md              # T12
│   └── validator-checks.md                         # T7: stable check id list
├── crates/
│   ├── cdp/src/
│   │   ├── lib.rs                                  # T2: export cookies module
│   │   └── cookies.rs                              # T2: NEW Network.* helpers
│   ├── core/src/cookie.rs                          # exists; T3/T4 consume
│   ├── core/src/{identity,persona}.rs              # exists; T9 consume
│   ├── store/src/
│   │   ├── lib.rs                                  # T9: identity/persona CRUD
│   │   └── keys.rs                                 # T5: resolution order helpers if needed
│   ├── profile/src/archive.rs                      # exists; T10 wrap
│   ├── api/src/
│   │   ├── service.rs                              # T3/T9/T10: methods + ProfileSpec fields
│   │   ├── http.rs                                 # T3/T9/T10: routes
│   │   ├── mcp.rs                                  # T3/T9/T10: tools + tool-list test
│   │   ├── fingerprint.rs                          # pattern reference for attach
│   │   ├── cookies.rs                              # T3: NEW optional cookie ops module
│   │   └── bin/
│   │       ├── hollow-api.rs                       # T5: keychain chain
│   │       ├── hollow-mcp.rs                       # T5: keychain chain
│   │       └── hollow.rs                           # T11: NEW CLI (or separate crate bin)
│   ├── validator/
│   │   ├── src/lib.rs                              # exists
│   │   └── src/bin/hollow-validator.rs             # T7: NEW CLI
│   ├── e2e/tests/
│   │   ├── sessions.rs                             # T8: extend recovery
│   │   └── cookies.rs                              # T4: NEW ignored live jar test
│   └── spark/                                      # T12: implement or remove
├── apps/HollowApp/
│   ├── Scripts/bundle.sh                           # exists; T6 just wraps
│   ├── Sources/HollowApp/
│   │   ├── APIClient.swift                         # T4/T9/T10: already has cookie paths
│   │   ├── AppModel.swift                          # T4/T9/T10
│   │   ├── CookiesView.swift / ProfileDetailView   # T1 hide; T4 re-enable
│   │   ├── Models.swift                            # T9 identity/persona models
│   │   └── … Views for identity/archives           # T9/T10
│   └── Tests/                                      # T4/T6 WireContract
└── scripts/fetch-engine.sh                         # T13: document from app path
```

---

## Task T1: Baseline honesty

**Slice:** 1  
**Files:**
- Modify: `.gitignore`
- Modify: `README.md` (layout, HollowApp, roadmap, API table drift notes that cookies are next, MCP count including `update_profile`, keychain “implemented / wiring in T5”, validator CLI “closing in T7”)
- Modify: `apps/HollowApp/Sources/HollowApp/ProfileDetailView.swift` and/or `CookiesView.swift` — hide Cookies section or show non-calling “Coming in next build” banner
- Create: nothing product; ensure docs/superpowers already present are committable
- Git: first commit

**Interfaces:** None (docs + git hygiene).

### Steps

- [x] **Update `.gitignore`** to include at least:
  - `e2e-*-run.log`
  - `**/swift-test-run.log`
  - `apps/HollowApp/.build/`
  - `apps/HollowApp/build/`
  - `.DS_Store` (already present)
  - `target/` (already `/target`)
  - common secret globs if any appear (`*.pem`, `api.token` copies) without ignoring legitimate fixtures
- [x] **README honesty pass** (no App Store language):
  - Document `apps/HollowApp` as the native macOS shell; stop saying there is “no shell” without qualifying “no CLI yet”.
  - Layout tree: add `gateway`, `validator`, `spark`, `apps/`.
  - API table: include `PATCH /profiles/{id}`; note cookie routes land in T3.
  - MCP: list includes `update_profile` (today’s code); fix “Eighteen” count to match `mcp.rs` tool list test.
  - Phase 4: say keychain type exists; default wiring lands in T5 (do not leave “done / default on macOS” if bins still file-first).
  - Phase 6: diagnostic only; CLI claim deferred to T7.
- [x] **Hide broken Cookies UI** so primary tabs never 404: gate `CookiesView` behind a feature flag constant `cookiesBackendReady = false` or replace body with static unavailable copy that does **not** call `APIClient` cookie methods.
- [x] **Run** `just check` (or `cargo fmt/clippy/test`) to confirm tree still green after README-only + Swift compile (`swift build` in `apps/HollowApp` if UI changed).
- [x] **First commit** on `main` with a message like `chore: initial import (v0.1.0 baseline)`. Verify with `git status` / `git ls-files` that `e2e-*-run.log`, `.DS_Store`, `target/`, `.build/`, and secret files are **not** staged.

**How to test:** `git status` clean of ignored junk; open HollowApp profile detail — Cookies does not fire network calls; README grep for “App Store|TestFlight|notariz” returns nothing claiming those as product paths.

---

## Task T2: Cookie CDP helpers

**Slice:** 2  
**Files:**
- Create: `crates/cdp/src/cookies.rs`
- Modify: `crates/cdp/src/lib.rs` (mod + re-exports)
- Test: unit tests in `cookies.rs` or mock-client tests mirroring `client.rs` test server pattern

**Interfaces:**

```rust
// crates/cdp/src/cookies.rs
use hollow_core::cookie::Cookie;

pub async fn enable_network(client: &CdpClient) -> Result<()>;
pub async fn get_all_cookies(client: &CdpClient) -> Result<Vec<Cookie>>;
pub async fn set_cookie(client: &CdpClient, cookie: &Cookie) -> Result<()>;
pub async fn delete_cookie(client: &CdpClient, name: &str, domain: &str, path: Option<&str>) -> Result<()>;
pub async fn clear_cookies(client: &CdpClient) -> Result<()>; // get-all then delete, or Network.clearBrowserCookies if reliable

fn cookie_from_cdp(v: &serde_json::Value) -> Result<Cookie, …>;
fn cookie_to_set_params(c: &Cookie) -> serde_json::Value; // uses c.cdp_domain(), SameSite::cdp()
```

### Steps

- [x] **Write failing unit test** that `cookie_to_set_params` emits dotted domain for non-host-only cookies and `sameSite` only when `SameSite::cdp()` is `Some`.
- [x] **Run** `cargo test -p hollow-cdp cookie_to_set_params -- --nocapture` → expect fail (module missing).
- [x] **Implement** `cookies.rs`: map CDP `Network.Cookie` JSON ↔ `hollow_core::cookie::Cookie` (camelCase fields already on `Cookie`). Call `client.send("Network.enable", …)`, `Network.getAllCookies`, `Network.setCookie`, `Network.deleteCookies`.
- [x] **Run** `cargo test -p hollow-cdp` → pass.
- [x] **Commit:** `feat(cdp): Network cookie get/set/delete helpers`

**How to test:** `cargo test -p hollow-cdp`; optional manual attach later in T4 e2e.

---

## Task T3: Cookie Service + HTTP + MCP

**Slice:** 3  
**Files:**
- Create (optional): `crates/api/src/cookies.rs` — attach + call cdp helpers (mirror `fingerprint.rs`)
- Modify: `crates/api/src/lib.rs` (mod)
- Modify: `crates/api/src/service.rs` — thin wrappers or keep cookies module called from http/mcp with shared `Launcher`
- Modify: `crates/api/src/http.rs` — routes matching Swift:
  - `GET    /profiles/{id}/cookies`
  - `POST   /profiles/{id}/cookies/import` (raw body text; detect format)
  - `POST   /profiles/{id}/cookies/delete` (JSON `{name, domain}`)
  - `DELETE /profiles/{id}/cookies`
  - `GET    /profiles/{id}/cookies/export?format=netscape|json` (Phase 8 remainder; include now)
- Modify: `crates/api/src/mcp.rs` — tools `list_cookies`, `import_cookies`, `delete_cookie`, `clear_cookies` (and export if MCP-worthy); update `the_tool_list_is_complete_…` expected names
- Modify: `crates/api/Cargo.toml` if needed (already depends on cdp/core)

**Interfaces:**

```rust
// Match Swift CookieItem / CookieImportResult shapes (camelCase JSON).
pub struct CookieImportResult {
    pub cookies: Vec<hollow_core::cookie::Cookie>,
    pub skipped: Vec<hollow_core::cookie::SkippedCookie>,
}

// Errors: NotRunning → 409 (same as FingerprintError::NotRunning)
```

Swift already calls:

| Method | Path |
|---|---|
| `listCookies` | `GET /profiles/{id}/cookies` |
| `importCookies` | `POST /profiles/{id}/cookies/import` |
| `deleteCookie` | `POST /profiles/{id}/cookies/delete` |
| `clearCookies` | `DELETE /profiles/{id}/cookies` |

### Steps

- [ ] **Write failing HTTP test** (axum oneshot or existing api test style): import body with one Netscape line against a mock/stub launcher returns 409 NotRunning when profile stopped — proves route exists.
- [ ] **Run** targeted api test → fail (no route).
- [ ] **Implement** cookie module: resolve debug port from `Launcher` (reap-aware, like `fingerprint::inspect`); on missing → `NotRunning`; else CDP helpers; import uses `hollow_core::cookie::parse` + set each accepted cookie; return `CookieImportResult`.
- [ ] **Wire** `http.rs` router entries next to fingerprint route (~line 80).
- [ ] **Wire** MCP tools; fix tool-list completeness test and README MCP count in same commit or follow-up in T13.
- [ ] **Run** `cargo test -p hollow-api` → pass.
- [ ] **Commit:** `feat(api): cookie list/import/delete/clear/export over HTTP and MCP`

**How to test:** `cargo test -p hollow-api`; curl against local `serve-api` with a launched profile (manual smoke).

---

## Task T4: Cookie Swift re-enable + e2e

**Slice:** 4  
**Files:**
- Modify: `ProfileDetailView.swift` / `CookiesView.swift` — set `cookiesBackendReady = true` / remove banner
- Modify: `apps/HollowApp/Tests/HollowAppTests/WireContractTests.swift` if new export route or error shapes need fixtures
- Create: `crates/e2e/tests/cookies.rs` — `#[ignore]` live test
- Modify: `AgentsView.swift` only if cookie capability presets should flip to honest-true after backend exists

**Interfaces:** Existing `APIClient` cookie methods; `CookieItem` / `CookieImportResult` in `Models.swift`.

### Steps

- [ ] **Write failing e2e** (`#[ignore]`): launch profile fixture → import one host-only cookie via HTTP → list contains it → delete → list empty → clear is idempotent. Use `--test-threads=1` pattern from `just e2e`.
- [ ] **Run** `cargo test -p hollow-e2e --test cookies -- --ignored --test-threads=1` → fail until T3 complete (if T3 done, may fail on assert until helpers correct).
- [ ] **Re-enable** Swift Cookies UI; ensure `AppModel` load/import/delete/clear paths unchanged.
- [ ] **Run** `cd apps/HollowApp && swift test` → 34+ tests pass (WireContract still decodes cookie types).
- [ ] **Run** ignored cookie e2e → pass.
- [ ] **Commit:** `feat(app): re-enable Cookies UI; add live cookie jar e2e`

**How to test:** `swift test`; `just e2e` (includes new file) or targeted ignored test; manual Hollow.app import of a small `cookies.txt`.

---

## Task T5: Keychain resolution for app/bins

**Slice:** 5  
**Files:**
- Modify: `crates/api/src/bin/hollow-api.rs`
- Modify: `crates/api/src/bin/hollow-mcp.rs`
- Modify: `crates/store/src/keys.rs` and/or tests — document order helper if useful
- Modify: `README.md` key source table to match

**Interfaces:**

```rust
// macOS with keychain feature (store default):
//   1. KeychainKeySource::new("hollow", "master-key") if KeychainKeySource::is_available()
//   2. FileKeySource(data_root/master.key)  // also persist target
//   3. EnvKeySource(HOLLOW_MASTER_KEY)
// non-macOS / unavailable keychain: file then env (today’s behavior)
let key = resolve_key(&sources, &file_persist)?;
```

### Steps

- [ ] **Write failing test** (store or api bin-level unit): resolution order prefers keychain entry when a fake `KeySource` sequence is `{keychain_hit, file}` — or document test via `resolve_key` with `MemoryKeySource` stand-ins proving first-wins (extend existing `keys.rs` tests).
- [ ] **Run** `cargo test -p hollow-store` → show current file-first bin comments outdated; implement bin change.
- [ ] **Implement** shared helper e.g. `hollow_store::default_key_sources(data_root) -> (Vec<Box<dyn KeySource>>, FileKeySource)` used by both bins to avoid drift.
- [ ] **Update README** Phase 4 / key table: keychain default on macOS when login keychain unlocked; file remains persist + headless fallback; env last.
- [ ] **Run** `cargo test -p hollow-store` and `cargo build -p hollow-api --bins` → pass.
- [ ] **Commit:** `feat(store/api): prefer macOS keychain for master key in bins`

**How to test:** On Mac with unlocked keychain, delete env override, launch once — key appears in keychain service `hollow`; headless CI still uses file/env.

---

## Task T6: just bundle / app-test + CI Swift

**Slice:** 6  
**Files:**
- Modify: `justfile` — add `app-test`, `bundle`, `check-app`
- Modify: `.github/workflows/ci.yml` — Swift job on `macos-14`
- Modify: `README.md` — document `just bundle` → `open apps/HollowApp/build/Hollow.app`; **ad-hoc only, not for distribution**

**Interfaces:** Wrap existing `apps/HollowApp/Scripts/bundle.sh` and `swift test`.

### Steps

- [ ] **Add just recipes:**
  ```just
  app-test:
      cd apps/HollowApp && swift test
  bundle config="release":
      ./apps/HollowApp/Scripts/bundle.sh {{config}}
  check-app: check app-test
  ```
- [ ] **Run** `just app-test` → pass (failing recipe is the red before CI).
- [ ] **CI job** `swift` (needs: check or parallel): checkout, `swift test` in `apps/HollowApp`. Do **not** upload notarized artefacts; optional `bundle.sh debug` as non-failing smoke is OK but keep job time reasonable.
- [ ] **Document** in README: Hollow.app is local/ad-hoc; Gatekeeper may still warn; no TestFlight.
- [ ] **Commit:** `ci: Swift tests + just bundle/app-test recipes`

**How to test:** `just app-test`; `just bundle debug`; push/PR runs Swift job green.

---

## Task T7: Phase 6 validator CLI (close README claim)

**Slice:** 7  
**Decision (locked by design):** **Implement** `hollow-validator` binary; do not merely delete the README claim.

**Files:**
- Create: `crates/validator/src/bin/hollow-validator.rs` (or `[[bin]]` in `Cargo.toml`)
- Modify: `crates/validator/Cargo.toml` — bin + deps (`clap` or argv minimal; cdp attach; serde_json expectation file)
- Create: `docs/validator-checks.md` — stable check id list + severities (from `validator::check`)
- Modify: `README.md` — point to binary usage matching reality

**Interfaces:**

```text
hollow-validator --port <cdp> --expect expectation.json
# attaches, collect::collect, check, exit 0 if coherent else 1; print Report JSON
```

### Steps

- [ ] **Write failing smoke:** `cargo run -p hollow-validator -- --help` fails (no bin).
- [ ] **Implement** CLI: parse args; `attach_first_page`; `collect` + `check`; print report; exit codes documented.
- [ ] **Write** `docs/validator-checks.md` from current check ids in `crates/validator/src/lib.rs` (~276–305).
- [ ] **Update README** Phase 6 / validator section to the real invocation.
- [ ] **Run** `cargo test -p hollow-validator`; `cargo build -p hollow-validator --bins`.
- [ ] **Commit:** `feat(validator): hollow-validator CLI + check catalog doc`

**How to test:** Against a launched profile’s debug port, CLI exits 0/1 consistently with `POST /fingerprint`.

---

## Task T8: Phase 7 threat ADR + recovery tests

**Slice:** 8  
**Files:**
- Create: `docs/adr/2026-09-30-threat-model.md`
- Modify: `crates/e2e/tests/sessions.rs` (and/or new `recovery.rs`) — extend beyond existing stale-lock test
- Modify: `README.md` Phase 7 → done-as-documented (lite)

**Interfaces:** Document threats and mitigations; no new public Rust API required unless a small `Launcher::reap_orphans` export helps tests.

### Steps

- [ ] **Write ADR** covering: loopback+token, MCP stdio trust boundary, sealed proxy creds, fail-closed proxy/DNS, unsigned archives, cookie jar scoped to profile CDP, keychain vs file, agent.json / browser-use-config.json secret surfaces, app-sandbox off (intentional), ad-hoc codesign limits, spoofing OOS.
- [ ] **Write failing recovery test** ideas (pick at least one new):
  - Stale lock reclaim already exists — keep green.
  - After `stop`, debug port is released and relaunch succeeds.
  - Simulated dead browser pid → `is_running` / next launch reaps (extend if gap remains).
- [ ] **Implement** any small production fix required for the new test (prefer documenting existing `launch.rs` reap behavior over new features).
- [ ] **Run** `cargo test -p hollow-e2e -- --ignored --test-threads=1` for sessions/recovery → pass.
- [ ] **Commit:** `docs(adr): phase 7 threat model; strengthen recovery e2e`

**How to test:** ADR reviewed for contradictions with README security sections; ignored e2e green.

---

## Task T9: Identity / Persona store + API + Swift

**Slice:** 9  
**Files:**
- Modify: `crates/store/src/lib.rs` — CRUD for `identities` / `personas` tables (schema already exists)
- Modify: `crates/core` only if validation helpers needed
- Modify: `crates/api/src/service.rs` — `ProfileSpec` gains optional `identity_id` / `persona_id`; identity/persona CRUD methods
- Modify: `crates/api/src/http.rs` — `/identities`, `/personas` REST; profile create/update accept attach fields
- Modify: `crates/api/src/mcp.rs` — matching tools; update tool-list test
- Modify: `crates/api/src/launch.rs` — when profile has identity, map `GeoIdentity` into CDP overrides / `BrowserSettings` (timezone, locale, geolocation) instead of only free-form settings
- Modify: Swift `Models.swift`, `APIClient.swift`, `AppModel.swift`, new or extended views under profile detail

**Interfaces:**

```rust
// ProfileSpec addition
pub identity_id: Option<IdentityId>,
pub persona_id: Option<PersonaId>,

// HTTP (illustrative)
// GET/POST /identities  GET/PUT/DELETE /identities/{id}
// GET/POST /personas    GET/PUT/DELETE /personas/{id}
```

Domain types: `hollow_core::{GeoIdentity, Persona}` already validate structurally.

### Steps

- [ ] **Write failing store tests** for upsert/get/list/delete identity and persona; FK-ish attach on profile row.
- [ ] **Run** `cargo test -p hollow-store` → fail.
- [ ] **Implement** store CRUD + service + HTTP + MCP.
- [ ] **Write API test** create identity → attach on profile → get profile returns ids.
- [ ] **Swift:** decode/create/edit/attach UI; WireContract fixtures.
- [ ] **Launch path:** applying identity geo overrides covered by unit or e2e assert on timezone override when feasible.
- [ ] **Run** `cargo test -p hollow-api`; `swift test`.
- [ ] **Commit:** `feat: identity and persona CRUD + attach + Swift editor`

**How to test:** Round-trip identity attach via HTTP and HollowApp; launch still succeeds with proxy profiles.

---

## Task T10: Archives API + UI

**Slice:** 10  
**Files:**
- Modify: `crates/api/src/service.rs` / new `archives.rs` — wrap `hollow_profile::archive::{export,inspect,unpack}`
- Modify: `crates/api/src/http.rs` — e.g. `POST /profiles/{id}/export` (path under data root or returns file bytes), `POST /archives/import`
- Modify: `crates/api/src/mcp.rs` — `export_profile`, `import_archive`
- Modify: Swift — export/import actions on profile list/detail (NSSavePanel / NSOpenPanel)
- Tests: api unit with temp dirs; refuse path traversal

**Interfaces:** Library already: `export(manifest, data_dir, dest)`, `inspect(path)`, `unpack(...)` → new profile id. API must keep archives under `HOLLOW_DATA_DIR` or stream download; never follow user-supplied absolute paths outside root.

### Steps

- [ ] **Write failing API test** export stopped profile to temp zip under data root; inspect returns version; import yields new id.
- [ ] **Implement** service + routes + MCP; update tool list test.
- [ ] **Swift UI** for export/import with clear “unsigned archive” copy (match library docs).
- [ ] **Run** `cargo test -p hollow-api`; `swift test`.
- [ ] **Commit:** `feat(api): profile archive export/import HTTP+MCP+Swift`

**How to test:** Export → import → two profiles; traversing `../` in paths fails.

---

## Task T11: CLI `hollow`

**Slice:** 11 (part A)  
**Files:**
- Create: `crates/api/src/bin/hollow.rs` **or** `crates/cli` workspace member — prefer bin under `hollow-api` to reuse client types lightly, or small reqwest script crate
- Modify: `Cargo.toml` / `crates/api/Cargo.toml` `[[bin]]`
- Modify: `README.md` — “thin CLI” section; still no App Store
- Modify: `justfile` optional `hollow *` passthrough

**Interfaces (MVP subcommands):**

```text
hollow health
hollow profiles list
hollow profiles launch <id> [--themed]
hollow profiles stop <id>
hollow cookies list <profile-id>
```

Reads `HOLLOW_DATA_DIR`, token from `api.token`, talks to loopback HTTP (do not re-implement service rules).

### Steps

- [ ] **Write failing** `cargo run -p hollow-api --bin hollow -- health` (bin missing).
- [ ] **Implement** clap/argv router + HTTP client; exit non-zero on API errors.
- [ ] **Smoke test** against `serve-api` in docs or a `#[ignore]` test.
- [ ] **Commit:** `feat(cli): hollow thin HTTP client CLI`

**How to test:** With API up, `hollow profiles list` matches `GET /profiles`.

---

## Task T12: Spark design decision + implement OR remove

**Slice:** 11 (part B)  
**Files:**
- Create: `docs/adr/2026-09-30-hollow-spark.md` — **required before code**
- Then either:
  - **Implement** first vertical per ADR (e.g. move Browser Use config behind crate, or stub trait), **or**
  - **Remove** `crates/spark` from workspace `Cargo.toml`, delete crate, scrub README

**Open decisions to resolve in the ADR (user may already have chosen by T12 time):** see design § Open decisions deferred to Spark slice.

### Steps

- [ ] **Draft ADR** with chosen option (a/b/c/d from design) and consequences for `AgentsView` / Browser Use.
- [ ] **If implement:** failing test for the chosen surface → implement → pass → commit `feat(spark): …`.
- [ ] **If remove:** remove member, update README layout/roadmap, commit `chore: remove empty hollow-spark reservation`.
- [ ] Do **not** leave the empty “Reserved for future use” crate without an ADR expiry.

**How to test:** Workspace builds; README mentions spark only if it exists.

---

## Task T13: Polish

**Slice:** 11 (part C)  
**Files (pick all that still apply after T1–T12):**
- `README.md` — final API/MCP parity, themed launch + `fetch-engine` from app docs
- Swift: themed launch control (stop defaulting silently to `themed: false` without UX)
- `ContentView` / panel parity notes (optional HTML panel catch-up — only if cheap)
- `Info.plist` copyright year → 2026
- `.gitignore` final sweep
- `justfile` / CI: optional `workflow_dispatch` e2e job (document; not required green on every PR)
- AgentsView: cookie capability honesty
- Remove stale “planned” roadmap rows that are now done (Phases 7–8)

### Steps

- [ ] **Checklist pass** against design Success criteria “Must” list; fix gaps.
- [ ] **Themed launch:** UI toggle + README note that themed requires `just fetch-engine` / vendored engine.
- [ ] **Copyright / plist hygiene.**
- [ ] **Run** `just check-app` (or `just check` + `just app-test`); run `just e2e` once on the Mac.
- [ ] **Commit:** `chore: hollow completion polish`

**How to test:** Design success-criteria checkboxes all satisfiable; grep confirms no App Store/TestFlight/notarization product claims; spoofing still documented OOS.

---

## Execution notes for agents

1. Work **on the Mac** (`machineId` provided by parent). Do not introduce DGX/AIUI paths into Hollow.
2. One task per branch/commit series preferred; keep commits bisectable.
3. When a task says “write failing test → run fail → implement → run pass → commit”, do not skip the red run.
4. If blocked on Spark product choice, finish T1–T11 and T13-minus-spark-deps, leave T12 ADR draft for the user.
5. Never add notarization, App Store, or TestFlight workflows under this plan.
6. Never implement fingerprint spoofing or auto-patch in validator/fingerprint paths.

---

## Open item left for user (only)

**T12 Spark / Browser Use product choice** — the ADR must record one of: keep Browser Use Swift-only, move into `hollow-spark`, or remove; and whether the empty crate stays. All other research unknowns are decided in the design spec.
