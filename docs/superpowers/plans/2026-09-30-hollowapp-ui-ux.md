# HollowApp Full UI/UX Enhancement Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver a plan-first Full UI/UX enhancement so HollowApp operates as a complete multi-function browser-profile control center: finish T9 Identity/Persona + T10 Archives (API gaps that block UI), wire cookie export + themed launch, expand IA, harden empty/error/keyboard/a11y/quit safety, and polish DesignSystem consistency — without App Store or fingerprint spoofing.

**Architecture:** Keep Rust service → thin `http.rs`/`mcp.rs` → Swift `APIClient`/`AppModel`/`Views`. Resume untracked `crates/store/src/identity.rs`, wire it, expose REST/MCP, then build library + attach UI. Archives wrap existing `hollow_profile::archive`. UI redesign is incremental on `DesignSystem.swift` + sidebar IA; do not rewrite the Rust core except API gaps.

**Tech Stack:** SwiftUI HollowApp (macOS 14+) · Rust `hollow-api` / store / profile · just · existing WireContract tests

**Design:** [`docs/superpowers/specs/2026-09-30-hollowapp-ui-ux-design.md`](../specs/2026-09-30-hollowapp-ui-ux-design.md)  
**Research:** [`docs/superpowers/research/2026-09-30-hollowapp-ui-ux-az-checklist.md`](../research/2026-09-30-hollowapp-ui-ux-az-checklist.md)  
**Upstream completion:** [`docs/superpowers/plans/2026-09-30-hollow-completion.md`](./2026-09-30-hollow-completion.md) (T9–T10 absorbed here for UI-blocking work; T11–T13 remain separate)

---

## Global Constraints

- No App Store / TestFlight / notarization
- No fingerprint spoofing / auto-remediation
- Prefer existing patterns: `service.rs` rules → `http.rs` / `mcp.rs` → Swift `APIClient`
- Do not regress quit ordering (browsers then server) or proxy credential write-only semantics
- Machine work on Mac (`machineId` as provided by parent); Hollow stays Mac-local
- T9 file `crates/store/src/identity.rs` is currently **untracked and unwired** — finish and commit before depending on it from API
- Docs in this plan may be committed; product code only in the Tasks below (this writing pass does not implement)

---

## File Structure

```
hollow/
├── docs/superpowers/
│   ├── research/2026-09-30-hollowapp-ui-ux-az-checklist.md   # audit (done)
│   ├── specs/2026-09-30-hollowapp-ui-ux-design.md            # design (done)
│   └── plans/2026-09-30-hollowapp-ui-ux.md                   # this file
├── crates/store/src/
│   ├── identity.rs          # T9 resume: wire mod + tests
│   └── lib.rs               # pub mod identity; exports
├── crates/api/src/
│   ├── service.rs           # identity/persona CRUD; ProfileSpec fields; archives
│   ├── http.rs              # /identities /personas /archives routes
│   ├── mcp.rs               # matching tools + tool-list test
│   ├── launch.rs            # apply GeoIdentity when profile.identity_id set
│   └── archives.rs          # NEW optional module wrapping profile::archive
├── crates/profile/src/archive.rs   # exists — wrap only
└── apps/HollowApp/Sources/HollowApp/
    ├── DesignSystem.swift   # EmptyState, SearchField, Subnav, badges
    ├── ContentView.swift    # IA + search + keyboard
    ├── Models.swift         # Identity/Persona/Archive DTOs; ProfileSpec fields
    ├── APIClient.swift      # new routes + cookie export
    ├── AppModel.swift       # library state; themed launch; dirty/quit hooks
    ├── ProfileDetailView.swift  # rename cards; tabs; attach; themed Launch
    ├── CookiesView.swift    # export UI
    ├── IdentitiesView.swift # NEW
    ├── PersonasView.swift   # NEW
    ├── ArchivesView.swift   # NEW
    ├── PreferencesView.swift# NEW
    ├── HelpView.swift       # NEW optional
    ├── AgentsView.swift     # token consistency / split
    ├── HollowApp.swift      # Settings scene; commands; quit dirty check
    └── …
```

---

## Task U0: Resume T9 store — wire + test `identity.rs`

**Priority:** P0 · **Slice:** API foundation  
**Files:**
- Modify: `crates/store/src/lib.rs` — `mod identity;` / `pub use`
- Modify: `crates/store/src/identity.rs` — fix `StoreError` variant misuse if needed; complete delete-while-referenced
- Test: store upsert/get/list/delete identity & persona; refuse delete when profile references

### Steps

- [x] **Read** untracked `identity.rs`; align error types with `StoreError` (avoid permanent Proxy-error abuse).
- [x] **Write failing tests** in `crates/store` for IdentityStore + PersonaStore CRUD + referencing_profiles gate.
- [x] **Run** `cargo test -p hollow-store` → fail.
- [x] **Wire** `mod identity` and exports; implement until green.
- [x] **Commit:** `feat(store): identity and persona CRUD`

**How to test:** `cargo test -p hollow-store`

---

## Task U1: T9 API — identities/personas HTTP + MCP + ProfileSpec attach

**Priority:** P0  
**Files:**
- Modify: `crates/api/src/service.rs`, `http.rs`, `mcp.rs`, `launch.rs`
- Tests: API create identity → attach profile → get returns ids; launch applies timezone/locale/geo from identity when set

### Steps

- [x] **Extend** `ProfileSpec` / profile views with optional `identity_id` / `persona_id`.
- [x] **Add routes:** `GET/POST /identities`, `GET/PUT/DELETE /identities/{id}` (same for `/personas`).
- [x] **MCP tools** + update tool-list completeness test; README MCP count if in same commit series.
- [x] **Launch path:** if profile has `identity_id`, load `GeoIdentity` and apply overrides (prefer identity over conflicting free-form settings; document precedence).
- [x] **Run** `cargo test -p hollow-api`.
- [x] **Commit:** `feat(api): identity/persona CRUD + attach + launch geo`

**How to test:** HTTP round-trip; MCP tool list includes new tools; launch unit/e2e assert when feasible.

---

## Task U2: T10 Archives API + MCP

**Priority:** P0  
**Files:**
- Create/Modify: `crates/api/src/archives.rs` (or service methods)
- Modify: `http.rs`, `mcp.rs`
- Wrap: `hollow_profile::archive::{export,inspect,unpack}`
- Refuse path traversal; keep under data root or stream download

### Steps

- [x] **Write failing API tests** export stopped profile; inspect; import → new id; `../` rejected.
- [x] **Implement** routes (e.g. `POST /profiles/{id}/export`, `POST /archives/inspect`, `POST /archives/import`).
- [x] **MCP** `export_profile` / `import_archive` / `inspect_archive`.
- [x] **Run** `cargo test -p hollow-api`.
- [x] **Commit:** `feat(api): profile archive export/import`

**How to test:** Export → import yields second profile; traversal fails.

---

## Task U3: DesignSystem atoms + Agents token pass

**Priority:** P0/P1  
**Files:**
- Modify: `DesignSystem.swift`
- Modify: `AgentsView.swift` (replace one-off colors with `Palette`/`Typo`/`Card` where drifted)

### Steps

- [x] **Add** `EmptyState`, `SearchField` (MonoField-styled), `PillBadge`, `SubnavTabBar` (or equivalent).
- [x] **Document** in file header that Preferences.effects gates motion (hook later).
- [x] **Sweep** AgentsView for raw `Color.white` / system fonts that break the room.
- [x] **Run** `swift test` (Harmonica + WireContract still green).
- [x] **Commit:** `feat(app): DesignSystem empty/search/subnav atoms`

**How to test:** Build HollowApp; visual smoke on Agents + empty sidebar.

---

## Task U4: Cookie export client + UI

**Priority:** P0  
**Files:** `APIClient.swift`, `AppModel.swift`, `CookiesView.swift`

### Steps

- [ ] **Add** `exportCookies(profileId:format:) -> Data` matching `GET …/cookies/export`.
- [ ] **UI:** Export button → NSSavePanel; respect not-running gate.
- [ ] **WireContract** if response headers/body shape needs fixture.
- [ ] **Commit:** `feat(app): cookie export save panel`

**How to test:** Running profile → export Netscape/JSON → file non-empty; stop → button disabled/info.

---

## Task U5: Themed launch + Preferences basics

**Priority:** P0  
**Files:** `AppModel.swift`, `ProfileDetailView.swift` (ProfileHeader), `PreferencesView.swift` (new), `HollowApp.swift`, `AppearanceView.swift` (cross-link copy)

### Steps

- [ ] **Add** `launchSelected(themed: Bool)` / header menu Launch · Launch themed.
- [ ] **UserDefaults** (or `@AppStorage`): `defaultLaunchThemed`, `autoStartServer`, `visualEffects` (full/reduce/off), `confirmQuitWhenLive`.
- [ ] **Preferences** screen or Settings scene; Appearance notes themed launch.
- [ ] **MatrixRainView / Harmonica:** honor `visualEffects` / Reduce Motion.
- [ ] **Commit:** `feat(app): themed launch + preferences`

**How to test:** Themed launch returns `themed: true` when engine available; effects off stops rain animation.

---

## Task U6: Swift models + APIClient for identity/persona/archives

**Priority:** P0  
**Files:** `Models.swift`, `APIClient.swift`, WireContract fixtures

### Steps

- [ ] **Add** `GeoIdentity`, `Persona`, archive DTOs; extend `ProfileSpec` / `ProfileDraft` with attach ids.
- [ ] **Client methods** for all new routes.
- [ ] **WireContractTests** for null and non-null identity/persona ids; archive inspect JSON.
- [ ] **Commit:** `feat(app): identity/persona/archive wire models`

**How to test:** `swift test`

---

## Task U7: Identities + Personas library UI + profile attach

**Priority:** P0  
**Files:** `IdentitiesView.swift`, `PersonasView.swift`, `ContentView.swift`, `AppModel.swift`, `ProfileDetailView.swift`

### Steps

- [ ] **NavItem** `.identities` / `.personas`; sidebar Library rows.
- [ ] **CRUD UIs** with EmptyState; delete blocked when in use (list referencing profiles).
- [ ] **Rename** profile “Identity” card → “Profile” (name/color).
- [ ] **Overview attach pickers** for identity_id / persona_id; show inherited geo callout.
- [ ] **Commit:** `feat(app): identities/personas library + attach`

**How to test:** Create identity → attach → save → relaunch app → still attached; delete refused while attached.

---

## Task U8: Archives UI

**Priority:** P0  
**Files:** `ArchivesView.swift`, `AppModel.swift`, `ProfileDetailView.swift` (Advanced export), `ContentView.swift`

### Steps

- [ ] **Archives** nav: import (open panel) + list recent exports if applicable; unsigned copy.
- [ ] **Profile Advanced:** Export archive action.
- [ ] **Commit:** `feat(app): archive import/export UI`

**How to test:** Export → import → two profiles in sidebar.

---

## Task U9: Profile detail subnav + empty/first-run CTAs

**Priority:** P1  
**Files:** `ProfileDetailView.swift`, `ContentView.swift`, `DesignSystem.swift`

### Steps

- [x] **Subnav tabs:** Overview | Browser | Network | Cookies | Fingerprint | Advanced.
- [x] **Empty profiles** EmptyState with primary “Create profile”.
- [x] **Optional create dialog** (name, color, proxy) — or keep instant create + focus name field.
- [x] **Commit:** `feat(app): profile subnav + empty CTAs`

**How to test:** Manual navigation; cookies/fingerprint reachable without deep scroll.

---

## Task U10: Sidebar search + keyboard navigation

**Priority:** P0  
**Files:** `ContentView.swift`, `HollowApp.swift` commands

### Steps

- [x] **Filter** profiles by name (SearchField).
- [x] **Keyboard:** up/down move selection; Enter opens; typeahead optional P2.
- [x] **Restore** useful commands: ⌘N new profile, ⌘R refresh; keep ⌘S save.
- [x] **accessibilityLabel** on SidebarRow and footer buttons.
- [x] **Commit:** `feat(app): sidebar search, keyboard, a11y labels`

**How to test:** VoiceOver reads rows; arrows move selection with many profiles; filter shrinks list.

---

## Task U11: Dirty-edit + quit/stop safety

**Priority:** P0  
**Files:** `ProfileDetailView.swift`, `AppModel.swift`, `HollowApp.swift` / AppDelegate, `ServerView.swift`

### Steps

- [x] **Nav change / profile switch** while dirty → confirm discard or save.
- [x] **Quit:** if dirty draft, confirm; if live browsers and pref on, confirm.
- [x] **Stop server** with live browsers → confirmationDialog.
- [x] **Commit:** `feat(app): dirty draft and quit/stop confirms`

**How to test:** Edit name → switch profile → prompted; quit with dirty → prompted.

---

## Task U12: Batch ops + stop-all (P1)

**Priority:** P1  
**Files:** `ContentView.swift`, `AppModel.swift`, `ProfileDetailView.swift`

### Steps

- [x] **Stop all browsers** control (Server and/or Profiles toolbar) without stopping API.
- [ ] **Multi-select** (shift/cmd) optional MVP: batch stop / batch delete with confirm. *(deferred — stop-all shipped)*
- [x] If multi-select slips schedule, ship stop-all alone and leave batch as follow-up checkbox.
- [x] **Commit:** `feat(app): stop-all browsers (+ batch if ready)`

**How to test:** Two live profiles → stop-all → `running` empty; server still ONLINE.

---

## Task U13: Logs / Help / duplicate profile / proxy filter (P1–P2)

**Priority:** P1–P2  
**Files:** `LogView.swift`, `HelpView.swift`, `ProxiesView.swift`, `AppModel.swift`

### Steps

- [x] **Log** search/filter; Reveal log file button.
- [x] **Help** nav or menu: getting started, keyboard cheatsheet, unsigned archives note.
- [x] **Duplicate profile** (client-side: GET spec → create with new name) — or wait for API clone if added.
- [x] **Proxy** SearchField.
- [x] **Commit:** `feat(app): help, log filter, duplicate, proxy search`

**How to test:** Manual smoke checklist from design Should criteria.

---

## Task U14: Polish pass + checklist closeout

**Priority:** P2–P3  
**Files:** various; update A–Z checklist statuses in research doc

### Steps

- [ ] **Effects** performance: pause Matrix when window resigns key.
- [ ] **Context menus** on profile rows (launch/stop/export).
- [ ] **Banner** optional action button for common 409s.
- [ ] **Update** checklist statuses Done; ensure completion plan T9/T10 marked done or superseded.
- [ ] **Run** `just check` / `cargo test -p hollow-api` / `swift test` / optional `just app-test`.
- [ ] **Commit:** `chore(app): ui polish + checklist sync`

**How to test:** Design success criteria Must list all checked.

---

## Dependency graph

```
U0 store identity
 └─ U1 API identity ─┬─ U6 Swift models ─┬─ U7 Identity UI
                     │                   └─ U8 needs U2
U2 archives API ─────┴─────────────────── U8 Archives UI

U3 DesignSystem ── U9 subnav / empties
U4 cookie export (independent, can parallel after U3)
U5 themed + prefs (independent; gates Matrix)
U10 search/keyboard (after U3 SearchField)
U11 dirty/quit (after draft attach fields stable)
U12 batch (after U10 selection model)
U13–U14 last
```

**Parallelism:** U4 and U5 can run beside U0–U2. Do not start U7 until U1+U6 green. U8 needs U2+U6.

---

## Mapping to A–Z P0 gaps

| Checklist P0 | Tasks |
|---|---|
| J3–J9 Identity/Persona | U0, U1, U6, U7 |
| K2–K4 Archives | U2, U6, U8 |
| F6 Cookie export | U4 |
| D4 / I3 Themed launch | U5 |
| A3 Empty CTA | U9 |
| C7 / S3 Dirty + quit | U11 |
| P1 / O1 / N1 Search, keyboard, a11y | U10 |
| R2 Preferences | U5 |
| W2–W3 IA | U7, U8 |
| C9 Show attach ids | U7 |

---

## Out of this plan

- App Store / notarization  
- Fingerprint spoofing  
- `hollow` CLI (completion T11)  
- Spark ADR (T12)  
- Rewriting CDP/supervisor/crypto  

---

## Execution handoff

Plan complete and saved to `docs/superpowers/plans/2026-09-30-hollowapp-ui-ux.md`.  

**Suggested next:** User reviews design + this plan; then dispatch **U0** (wire store identity) via subagent-driven-development or executing-plans. If T9 mid-flight file conflicts with local edits, reconcile `identity.rs` before coding U1.
