# HollowApp UI/UX A–Z checklist

**Date:** 2026-09-30 (AEST)  
**Repo:** `/Users/adminuser/hollow`  
**Focus:** `apps/HollowApp/Sources/HollowApp/` + callable surface in `crates/api`  
**Scope:** Research / audit only — no product code changed.  
**Audience:** Parent agent + writing-plans for a Full UI/UX enhancement cycle.

**Status legend:** Done · Partial · Missing · Broken  
**Priority:** P0 (blocks complete control-center operation) · P1 (expected modern browser-profile ops) · P2 (polish / scale) · P3 (delight / optional)

**Git context (2026-09-30):** `main` @ `dd4b962`. Untracked only: `crates/store/src/identity.rs`. T1–T8 of completion plan done in commits; **T9 Identity stopped mid-flight** (store CRUD draft exists, not `mod`-wired, no API/Swift, not committed). Cookies API live (`CookiesBackend.ready = true`). No App Store.

---

## Summary counts

| Status | Count (approx.) |
|---|---|
| Done | ~28 |
| Partial | ~22 |
| Missing | ~30 |
| Broken | ~2 |

**Top P0 themes:** Identity/Persona vertical (T9), Archives (T10), cookie export client, themed launch UX, first-run/onboarding empty states, sidebar scale (search + keyboard), accessibility baseline, quit/dirty-edit safety, batch ops, help/settings IA.

---

## A — Onboarding & first run

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| A1 | Auto-start local API on app open | Done | `HollowApp.swift` `.task { await startServer() }` | P0 | Works; no first-run explanation of what “server” means. |
| A2 | First-launch welcome / product tour | Missing | No welcome view; Nav starts at `.server` | P1 | Control-center users need “what is a profile / proxy / identity” once. |
| A3 | Empty profiles CTA with guided create | Partial | Sidebar “No profiles yet” text only (`ContentView.swift`); `+` creates nameless “New profile” | P0 | No guided “create → attach proxy → launch” path. |
| A4 | Binary / engine missing recovery UX | Partial | `ServerController.resolveServerBinary()`; fault card in `ServerView` | P1 | Fault string shown; no “how to build/install hollow-api” in-app. |
| A5 | Permissions / Keychain prompt copy | Missing | Keychain is bin-side (T5); app silent | P2 | If keychain prompt fires, user gets OS dialog with no Hollow context. |

---

## B — Server lifecycle

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| B1 | Start server | Done | Sidebar footer + `ServerView` → `AppModel.startServer` | P0 | |
| B2 | Stop server + browsers (ordered) | Done | `AppModel.stopServer` stops browsers then server | P0 | Correct ordering documented in comments. |
| B3 | Status band (ONLINE/port/profiles/live) | Done | `ContentView.StatusBand` | P0 | |
| B4 | Health / endpoints display | Done | `ServerView` endpoints card | P1 | |
| B5 | Reveal data root / open panel | Done | `ServerController.revealDataRoot` / `openPanel` | P1 | |
| B6 | Restart server (stop+start one control) | Missing | Separate Start/Stop only | P2 | Nice for token/binary swap. |
| B7 | Port conflict / bind failure messaging | Partial | `.failed(reason)` banner + Fault card | P1 | Depends on child stderr quality. |
| B8 | Token visibility / rotate | Missing | Token file read internally; never shown or rotatable in UI | P2 | Power users debugging Bearer auth must dig in Finder. |

---

## C — Profiles CRUD

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| C1 | List profiles in sidebar | Done | `ContentView.Sidebar` | P0 | No sort/filter (see S). |
| C2 | Create profile | Done | `AppModel.createProfile` → `POST /profiles` | P0 | Always “New profile N”; no create dialog. |
| C3 | Edit draft + Save (replace semantics) | Done | `ProfileDetailView` + `ProfileDraft.spec` | P0 | Correct whole-spec replace. |
| C4 | Delete with confirm | Done | confirmationDialog in `ProfileDetailView` | P0 | |
| C5 | Duplicate profile | Missing | No API clone; no UI | P1 | Archives import is different; quick duplicate is table-stakes. |
| C6 | Rename from sidebar / inline | Missing | Name only in detail form | P2 | |
| C7 | Dirty-edit discard guard | Missing | Refresh skipped while dirty; nav away silently loses draft | P0 | Easy data loss. |
| C8 | Profile color lamp + running glow | Done | `profileLamp` / `StatusDot` | P1 | |
| C9 | Show identity_id / persona_id on profile | Partial | `Models.Profile` decodes ids; UI never shows or edits | P0 | Blocked on T9 API attach. |
| C10 | Create-profile dialog (name/proxy/color) | Missing | Instant create then edit | P1 | |

---

## D — Launch / stop / themed engine

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| D1 | Launch selected profile | Done | `ProfileHeader` → `launchSelected` → `POST …/launch` | P0 | |
| D2 | Stop selected profile | Done | `stopSelected`; 409 treated as already stopped | P0 | |
| D3 | Busy / in-flight disable | Done | `AppModel.busy` | P0 | |
| D4 | Themed launch toggle | Missing (client) | `APIClient.launch(themed:)` exists; `AppModel` always default `false` | P0 | Appearance skin regenerates theme extension only when themed=true (`launch.rs`). |
| D5 | Headless launch indicator | Partial | Toggle in Browser card; no header badge when headless | P2 | |
| D6 | Multi-profile concurrent run | Done | `running: [String:Int]` map | P0 | |
| D7 | Stop-all browsers without stopping API | Missing | Only via stopServer | P1 | Useful mid-session wipe. |
| D8 | Engine / debug-port display | Done | Header shows port; banner shows engine | P1 | |
| D9 | Launch error empty-states (no engine, proxy fail) | Partial | Banner `report(error)` | P1 | No structured recovery actions. |

---

## E — Proxies + credentials

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| E1 | List / create / update / delete proxies | Done | `ProxiesView` + `APIClient` CRUD | P0 | |
| E2 | Credential write-only + clear confirm | Done | `ProxyDraft.clearsStoredCredentials` + dialogs | P0 | Excellent honesty. |
| E3 | In-use proxy delete guard | Done | `proxyInUse` + confirm | P0 | |
| E4 | Empty proxies state | Done | Empty copy in `ProxiesView` | P1 | |
| E5 | Proxy connectivity / geo test button | Missing | API has launch-time geo verify; no “Test proxy” in UI | P1 | |
| E6 | Attach proxy from profile Network card | Done | Picker in `networkCard` | P0 | |
| E7 | Search/filter proxies | Missing | Linear list only | P2 | |
| E8 | SOCKS remote DNS + expected country/IP fields | Done | `ProxyDraft` fields | P1 | |

---

## F — Cookies

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| F1 | List cookies (running profile) | Done | `CookiesView` + `GET …/cookies`; `CookiesBackend.ready = true` | P0 | |
| F2 | Import Netscape/JSON | Done | file picker → `importCookies` | P0 | |
| F3 | Delete one / clear all + confirm | Done | `CookiesView` | P0 | |
| F4 | Filter cookies | Done | local `searchText` | P1 | |
| F5 | Skipped-import report | Done | `lastImportResult` UI | P1 | |
| F6 | Export cookies (Netscape/JSON) | Missing (Swift) | HTTP `GET …/cookies/export` + MCP `export_cookies` live; **no** `APIClient`/`AppModel`/`CookiesView` export | P0 | Backend ahead of UI. |
| F7 | Cookie ops when not running | Done | Info banner “Launch first” | P0 | |
| F8 | Domain grouping | Done | `Dictionary(grouping:by:\.domain)` | P2 | |

---

## G — Fingerprint (diagnostic)

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| G1 | Inspect fingerprint on demand | Done | `FingerprintView` → `POST …/fingerprint` | P0 | Deliberately not auto on launch. |
| G2 | Severity badges / findings list | Done | `FingerprintView` | P1 | |
| G3 | Clear report on stop | Done | `forgetBrowser` drops fingerprints | P1 | |
| G4 | Spoof / auto-fix | N/A (non-goal) | Product stance | — | Do not add. |
| G5 | Link findings → settings fields | Missing | Report is read-only | P2 | e.g. “timezone mismatch → open Browser card”. |

---

## H — Agents (local + Browser Use)

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| H1 | Local agent config get/set | Done | `AgentsView` + `/agent/config` | P0 | |
| H2 | Start / cancel / poll local tasks | Done | `AppModel` agent loop | P0 | |
| H3 | Site credentials on task | Done | `SiteCredentialModel` editor | P1 | Secrets in memory/UI — document risk. |
| H4 | Browser Use Cloud client | Done | `BrowserUseClient.swift` + large Agents UI | P1 | Swift-only; external SaaS. |
| H5 | Recipe / SDK snippets | Done | AgentsView recipe tabs | P2 | |
| H6 | Agent empty / not-configured state | Partial | Falls back to default config view on load error | P1 | |
| H7 | Agent task history persistence | Missing | Cleared on server stop (`cleanupAgentTasks`) | P2 | |
| H8 | MCP tool discovery in UI | Partial | Copy-paste recipes; no live tool list from server | P3 | |

---

## I — Appearance / skins / themed engine

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| I1 | Skin editor (theme/accent/radius/density) | Done | `AppearanceView` → `PUT /appearance` | P0 | Affects HTML panel + theme extension. |
| I2 | Preview before save | Partial | Live draft; Apply/Revert | P2 | No live panel preview pane. |
| I3 | Themed browser launch tied to skin | Broken/Missing | Skin saved but launch never passes `themed: true` | P0 | See D4. |
| I4 | App chrome theming from skin | Missing | HollowApp forces `.environment(\.colorScheme, .dark)` + fixed `Palette` | P2 | Skin is panel/engine; app stays fixed Matrix control room — OK if intentional. |
| I5 | Matrix rain background | Done | `MatrixRainView` in detail pane | P3 | Polish; reduce-motion needed (see Z). |

---

## J — Identity / Persona (backend gap)

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| J1 | Domain types GeoIdentity / Persona | Done | `crates/core/src/{identity,persona}.rs` | P0 | |
| J2 | Schema tables + profile FK columns | Done | `crates/store` migrations | P0 | |
| J3 | Store CRUD IdentityStore/PersonaStore | Partial | **Untracked** `crates/store/src/identity.rs` (~381 LOC); **not** `mod identity` in `lib.rs` | P0 | T9 mid-flight. |
| J4 | HTTP `/identities` `/personas` | Missing | Not in `http.rs` router | P0 | |
| J5 | MCP identity/persona tools | Missing | Not in mcp tool list | P0 | |
| J6 | ProfileSpec attach identity_id/persona_id | Missing | API `ProfileSpec` + Swift `ProfileSpec` omit fields (Profile decode has optional ids) | P0 | |
| J7 | Launch applies geo from attached identity | Partial | `launch.rs` `apply_identity_overrides` uses **BrowserSettings**, not GeoIdentity row | P0 | T9 step unfinished. |
| J8 | Swift Identity library UI (CRUD list) | Missing | No NavItem; “Identity” card is name/color only | P0 | Misnamed card vs geo entity. |
| J9 | Persona field editor (email/phone/…) | Missing | No UI | P0 | |
| J10 | Free-form timezone/languages on profile | Done (workaround) | `browserCard` MonoFields → settings | P1 | Temporary until identity attach ships. |

---

## K — Archives

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| K1 | Library export/inspect/unpack | Done | `crates/profile/src/archive.rs` | P0 | Unsigned archive honesty in docs. |
| K2 | HTTP/MCP archive routes | Missing | T10 unchecked; no routes | P0 | |
| K3 | Swift export (NSSavePanel) | Missing | — | P0 | |
| K4 | Swift import (NSOpenPanel) | Missing | — | P0 | |
| K5 | “Unsigned archive” copy in UI | Missing | — | P1 | Required by completion design. |

---

## L — Logs

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| L1 | Server stdout/stderr log view | Done | `LogView` + `LogBox` | P0 | |
| L2 | Empty state | Done | “No output yet” | P1 | |
| L3 | Clear / refresh / auto-scroll | Partial | Clear+Refresh; autoScroll present; no toggle in UI scan | P2 | |
| L4 | Search / level filter | Missing | Color by substring only | P1 | |
| L5 | Reveal log file on disk | Partial | Path shown; no “Reveal” button (data root has Reveal) | P2 | |
| L6 | Per-profile browser logs | Missing | Only API process log | P2 | |

---

## M — Errors / empty / loading patterns

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| M1 | Global banner (info/success/failure) | Done | `Banner` + `BannerStrip` | P0 | |
| M2 | Per-view empty states | Partial | Profiles, proxies, cookies, log, fingerprint gates | P1 | No shared `EmptyState` component. |
| M3 | Loading spinners | Partial | Cookies/Fingerprint/Agents ProgressView | P1 | Profile refresh has none. |
| M4 | Structured API error → action | Missing | Banner text only | P1 | e.g. 409 → “Launch first”. |
| M5 | Offline / server-down detail panes | Partial | Controls disabled; detail still editable locally then fail on save | P1 | |

---

## N — Accessibility

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| N1 | accessibilityLabel / hints | Missing | Zero `.accessibility` matches in Sources | P0 | Custom sidebar/buttons need labels. |
| N2 | VoiceOver focus order | Missing | Hand-built sidebar | P1 | |
| N3 | Contrast / non-color status | Partial | Text labels + lamps; some color-only severity | P1 | |
| N4 | Dynamic Type | Missing | Fixed `Typo` sizes | P2 | macOS control rooms often fixed; document choice. |
| N5 | Reduce Motion | Missing | Matrix rain + Harmonica springs always on | P1 | |

---

## O — Keyboard

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| O1 | Sidebar keyboard navigation | Missing | Comment in `ContentView`: hand-built sidebar; selection/keyboard minimal | P0 | |
| O2 | ⌘S save profile | Done | `.keyboardShortcut("s")` on Save | P1 | |
| O3 | ⌘N new profile / proxy | Missing | `CommandGroup(replacing: .newItem) {}` removes New | P1 | |
| O4 | ⌘R refresh | Missing | Button only | P1 | |
| O5 | Space/Enter launch focused profile | Missing | — | P2 | |
| O6 | Esc dismiss banner / cancel edit | Partial | Banner has X; no Esc binding | P2 | |

---

## P — Search / filter

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| P1 | Profile search in sidebar | Missing | — | P0 | Multi-profile control center needs it. |
| P2 | Cookie filter | Done | `CookiesView` | P1 | |
| P3 | Proxy filter | Missing | — | P2 | |
| P4 | Agent task filter | Missing | — | P2 | |
| P5 | Global command palette | Missing | — | P3 | Nice-to-have “new age” IA. |

---

## Q — Batch operations

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| Q1 | Multi-select profiles | Missing | Single nav selection | P1 | |
| Q2 | Batch launch / stop | Missing | — | P1 | |
| Q3 | Batch delete | Missing | — | P2 | |
| Q4 | Batch attach proxy / identity | Missing | Needs T9 | P2 | |
| Q5 | Stop-all browsers | Missing | See D7 | P1 | |

---

## R — Settings / preferences

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| R1 | Appearance as product settings | Done | Appearance nav | P1 | |
| R2 | App preferences window (auto-start, reduce motion, default themed launch) | Missing | No Settings scene / UserDefaults | P0 | Themed-launch default belongs here. |
| R3 | Agent defaults location | Partial | On Agents + Server diagnostics | P1 | Split across two places. |
| R4 | Data directory override UI | Missing | Env/`Application Support` only | P2 | |

---

## S — Quit / safety

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| S1 | Async quit: browsers then server | Done | `applicationShouldTerminate` + 8s grace | P0 | Strong. |
| S2 | Confirm quit while browsers live | Missing | Quits after stop attempt; no “N browsers still running” confirm | P1 | |
| S3 | Unsaved profile draft on quit | Missing | No dirty check at terminate | P0 | |
| S4 | Confirm stop server with live browsers | Missing | Destructive button, no dialog | P1 | |

---

## T — Help / docs / about

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| T1 | In-app Help menu | Missing | Commands only clear New Item | P1 | |
| T2 | About / version | Missing | — | P2 | |
| T3 | Link to README / threat model / panel | Missing | — | P2 | |
| T4 | Contextual help on cards | Partial | Inline faint captions (extensions, cookies, etc.) | P1 | Keep; extend. |

---

## U — Theming consistency / DesignSystem

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| U1 | Central Palette / Typo / Card / SlabButton | Done | `DesignSystem.swift` | P0 | Keep as system of record. |
| U2 | All screens use tokens | Partial | Most do; AgentsView is large and may drift | P1 | Audit Agents for raw colors. |
| U3 | Shared EmptyState / ErrorCallout / Toolbar | Missing | Patterns duplicated | P1 | Add to DesignSystem. |
| U4 | SectionLabel / FieldRow / MonoField | Done | Widely used | P0 | |

---

## V — Matrix / Harmonica polish

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| V1 | Matrix rain detail backdrop | Done | `ContentView` opacity 0.35 | P3 | |
| V2 | Harmonica springs on UA studio | Done | `ProfileDetailView` UserAgentStudio | P3 | |
| V3 | Harmonica particle sparks on rain | Done | `MatrixRainView` | P3 | |
| V4 | Performance budget / pause when backgrounded | Missing | Always animating | P2 | |
| V5 | Toggle “effects off” | Missing | — | P1 | Pairs with Reduce Motion. |

---

## W — Navigation / IA

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| W1 | Sidebar groups: Server / Profiles / Library | Done | `ContentView` | P0 | |
| W2 | Identity & Persona library entry | Missing | — | P0 | Needed when T9 lands. |
| W3 | Archives entry | Missing | — | P0 | |
| W4 | Settings / Help entries | Missing | Appearance ≠ full settings | P1 | |
| W5 | Profile detail tabs (Settings / Cookies / Fingerprint / Agent) | Missing | One long scroll | P1 | Cookies+FP deep in scroll is discoverability tax. |
| W6 | Deep link / restore last nav | Missing | Always starts server | P3 | |

---

## X — API surface the app can call (coverage)

| ID | Route / capability | App coverage | P | Notes |
|---|---|---|---|---|
| X1 | `/healthz` | Done | P0 | |
| X2 | Proxies CRUD | Done | P0 | |
| X3 | Profiles CRUD + PATCH | Done | P0 | |
| X4 | Launch / stop | Done (themed unused) | P0 | |
| X5 | Fingerprint | Done | P0 | |
| X6 | Cookies list/import/delete/clear | Done | P0 | |
| X7 | Cookies export | Missing client | P0 | |
| X8 | Appearance get/put | Done | P0 | |
| X9 | Agent config + tasks | Done | P0 | |
| X10 | Panel `/` | Done (open in browser) | P1 | |
| X11 | Identities / Personas | Missing API | P0 | T9 |
| X12 | Archives export/import | Missing API | P0 | T10 |
| X13 | MCP (stdio) | Out of app process | — | Documented in Agents recipes |

---

## Y — Validators / wire contracts / tests (UI-adjacent)

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| Y1 | WireContractTests for Profile null ids | Done | `Tests/HollowAppTests/WireContractTests.swift` | P1 | Extend for identity attach. |
| Y2 | Harmonica unit tests | Done | `HarmonicaTests.swift` | P3 | |
| Y3 | UI snapshot / accessibility tests | Missing | — | P2 | |
| Y4 | Validators.swift field helpers | Done | Used by forms | P2 | |

---

## Z — Cross-cutting polish

| ID | Function | Status | Evidence | P | Notes |
|---|---|---|---|---|---|
| Z1 | Window min size / hidden title bar | Done | `HollowApp` | P1 | |
| Z2 | Drag window by background | Done | AppDelegate | P2 | |
| Z3 | Copyable mono values | Partial | Many textSelection enabled | P2 | |
| Z4 | Context menus (proxy) | Partial | Proxies have contextMenu; profiles do not | P2 | |
| Z5 | Localization | Missing | English only | P3 | Non-goal unless requested. |
| Z6 | App Store / notarization | N/A | Explicit non-goal | — | |
| Z7 | Fingerprint spoofing | N/A | Explicit non-goal | — | |

---

## Priority rollup (implementation order hint)

**P0 (must for “complete multi-function control center”):**  
A3, C7, C9, D4/I3, F6, J3–J9, K2–K4, N1, O1, P1, R2, S3, W2–W3, X7/X11/X12

**P1:** A2/A4, C5/C10, D7/D9, E5, G5, H6, L4, M2–M5, N2/N5, O3–O4, Q1–Q2/Q5, S2/S4, T1, U2–U3, V5, W5

**P2–P3:** polish, Matrix performance, command palette, localization, etc.

---

## Evidence index (primary files)

| Area | Files |
|---|---|
| Shell / nav | `HollowApp.swift`, `ContentView.swift` |
| Model / client | `AppModel.swift`, `APIClient.swift`, `Models.swift`, `ServerController.swift` |
| Profile | `ProfileDetailView.swift`, `FingerprintView.swift`, `CookiesView.swift` |
| Library | `ProxiesView.swift`, `AgentsView.swift`, `BrowserUseClient.swift`, `AppearanceView.swift`, `LogView.swift` |
| Design | `DesignSystem.swift`, `Harmonica.swift`, `MatrixRainView.swift`, `Utils.swift`, `Validators.swift` |
| API | `crates/api/src/http.rs`, `launch.rs`, `cookies.rs`, `appearance.rs`, `agent.rs`, `mcp.rs` |
| Identity draft | `crates/store/src/identity.rs` (untracked), `crates/core/src/{identity,persona}.rs` |
| Archives lib | `crates/profile/src/archive.rs` |
| Completion plan | `docs/superpowers/plans/2026-09-30-hollow-completion.md` (T9–T10 open) |

