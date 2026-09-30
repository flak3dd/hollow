# HollowApp Full UI/UX Enhancement Design

**Date:** 2026-09-30 (AEST)  
**Status:** DRAFT — awaiting user approval before implementation  
**Repo:** `/Users/adminuser/hollow`  
**Research:** [`docs/superpowers/research/2026-09-30-hollowapp-ui-ux-az-checklist.md`](../research/2026-09-30-hollowapp-ui-ux-az-checklist.md)  
**Plan:** [`docs/superpowers/plans/2026-09-30-hollowapp-ui-ux.md`](../plans/2026-09-30-hollowapp-ui-ux.md)  
**Related:** Completion design T9–T13 still open; this spec **owns the HollowApp product shell** and wires remaining completion UI (identity, archives) into one coherent IA.

---

## Goal

Evolve HollowApp from a **usable dark control-room shell** into a **new-age, multi-functional browser-profile control center**: one place to run local API lifecycle, manage many isolated profiles, proxies, cookies, diagnostic fingerprints, identities/personas, archives, agents (local + Browser Use), appearance/themed engine, and logs — with modern empty/loading/error patterns, keyboard reachability, and accessibility baselines — **without** App Store distribution or fingerprint spoofing.

---

## Product framing

HollowApp is the **operator console** for Hollow:

- Profiles are first-class workspaces (isolated Chromium + CDP + proxy).
- Geo **Identity** and **Persona** are reusable library entities (expensive coherent geo vs cheap PII surface) — not free-form notes buried in a misnamed “Identity” name/color card.
- Cookies and fingerprint are **running-browser** tools (409 / “launch first” is correct).
- Appearance skins the **HTML panel + optional themed engine extension**; the app chrome stays a consistent DesignSystem dark room unless the user opts into effects reduction.
- Agents are a Library surface with two rails: local CDP agent (API) and Browser Use Cloud (Swift client).

---

## Non-goals

| Out of scope | Why |
|---|---|
| App Store / TestFlight / notarization / Developer ID | Locked for this cycle; ad-hoc local bundle only. |
| Fingerprint spoofing, patching, auto-remediation | Product stance unchanged. |
| Rewriting Rust core / supervisor / CDP | Only **API gaps that block UI** (identity CRUD+attach, archives HTTP, optional thin glue). |
| Changing security model (non-loopback, token in URL, CORS) | Phase 7 threat model documents it; UI must not bypass. |
| Full localization / iOS / multi-window workspace sync | Optional later. |
| Implementing `hollow` CLI or spark decision | Remains completion T11–T12; UI plan may *consume* CLI later, not own it. |
| Live Browser Use Cloud contract tests | External SaaS; keep UI + decode coverage. |

---

## What to keep vs redesign

### Keep (strengths)

| Asset | Why |
|---|---|
| `DesignSystem.swift` tokens (`Palette`, `Typo`, `Card`, `SectionLabel`, `FieldRow`, `MonoField`, `SecureMonoField`, `SlabButtonStyle`, `StatusDot`) | Single source of truth; control-room consistency. |
| Hand-built sidebar visual language (selection bar, lamps, hover) | Distinctive; fits “control room”. **Add** keyboard + search rather than replacing with stock `List` unless keyboard proves too costly. |
| Draft-then-Save profile editing + whole-spec replace honesty | Matches API semantics. |
| Proxy credential write-only + destructive clear confirm | Security UX gold — preserve pattern for persona secrets / archives. |
| Ordered quit (browsers → server) with grace timeout | Do not regress. |
| Banner strip for transient outcomes | Keep; extend with optional action buttons later. |
| Cookies running-only gate + skipped import report | Correct model. |
| Fingerprint on-demand diagnostic | Correct model. |
| Matrix + Harmonica as **optional polish layer** | Keep code; gate behind Reduce Motion / Effects preference. |

### Redesign / extend

| Gap | Direction |
|---|---|
| IA incomplete (no Identity, Archives, Settings/Help) | Expand sidebar Library + optional Settings scene. |
| Profile detail as endless scroll | Segment into tabs or sticky subnav: Overview · Browser · Network · Cookies · Fingerprint · Advanced. |
| “Identity” card = name/color | Rename to **Profile** card; add real **Geo identity / Persona** attach pickers + library screens. |
| Themed launch orphaned | Explicit Launch menu: Launch · Launch themed; preference default. |
| Cookie export missing in client | Wire `APIClient` + Save panel. |
| Custom sidebar not keyboardable | Arrow keys / typeahead / ⌘1… shortcuts. |
| No shared empty/loading/error atoms | Add to DesignSystem. |
| AgentsView density / possible token drift | Restyle onto DesignSystem; collapse recipes behind disclosure. |
| Dirty-edit / quit data loss | Confirm discard; terminate check. |

---

## Information architecture

```
┌ StatusBand: HOLLOW · ONLINE · PORT · PROFILES · LIVE · AGENT ────────┐
├ Sidebar (236→resizable later) ─┬ Detail pane (Matrix optional) ──────┤
│ Server                         │                                     │
│   · Server                     │  Route content                      │
│ Profiles                       │                                     │
│   · [search]                   │                                     │
│   · profile lamps…             │                                     │
│ Library                        │                                     │
│   · Proxies                    │                                     │
│   · Identities  (NEW)          │                                     │
│   · Personas    (NEW)          │                                     │
│   · Archives    (NEW)          │                                     │
│   · Agents                     │                                     │
│   · Appearance                 │                                     │
│   · Server log                 │                                     │
│ System (optional footer)       │                                     │
│   · Preferences                │                                     │
│   · Help                       │                                     │
│ Footer: Start / Refresh / Panel / + │                                │
└────────────────────────────────┴─────────────────────────────────────┘
```

### NavItem evolution

```swift
enum NavItem: Hashable {
    case server
    case profile(String)
    case proxies
    case identities      // NEW
    case personas        // NEW
    case archives        // NEW
    case agents
    case appearance
    case preferences     // NEW (or Settings scene)
    case log
    case help            // NEW optional
}
```

### Profile detail hierarchy

1. **Header** — name, lamp, running port, Launch ▾ (plain / themed), Stop, Save, Delete  
2. **Subnav tabs** — Overview | Browser | Network | Cookies | Fingerprint | Advanced  
3. **Overview** — name/color, attached Identity, attached Persona, quick status  
4. **Browser** — UA studio, headless, hide automation, languages/timezone *or* “inherited from identity” callout  
5. **Network** — proxy picker, expected geo hints  
6. **Cookies / Fingerprint** — existing views, promoted out of scroll graveyard  
7. **Advanced** — extensions, extra args, raw ids, export archive  

When an Identity is attached, Browser languages/timezone fields become **read-only inherited** with “Edit identity” link (single source of truth). Free-form settings remain available when no identity attached (migration path).

---

## Key screens

### 1. Server

Keep Controls / Endpoints / Data / Fault. Add:

- Restart  
- Optional “Show API token” (reveal once, copy) with warning  
- Agent diagnostics stay or deep-link to Agents  

### 2. Profile (detail)

As above. Empty missing-profile state already exists — keep.

### 3. Proxies

Keep CRUD + credential honesty. Add Test proxy (async) when API exposes or via launch dry-run later; filter field; empty CTA “Add proxy before launching geo-sensitive profiles”.

### 4. Identities (NEW)

List + editor for `GeoIdentity`: timezone, offset, language(s), lat/lon, accuracy, claimed OS. Show referencing profile count; refuse delete while referenced (mirror proxy pattern). Template/presets (e.g. Melbourne, London) as P2.

### 5. Personas (NEW)

List + key/value field editor with validation hints (email/phone/birth_date). Attach from profile Overview.

### 6. Archives (NEW)

- Export selected/stopped profile → NSSavePanel  
- Import archive → NSOpenPanel → new profile id  
- Copy: **archives are unsigned**; checksum verifies integrity not trust  
- Inspect summary before import  

### 7. Agents

Keep dual rails; reorganize:

- Config card (local)  
- Run task card  
- Task list  
- Browser Use (disclosure)  
- Recipes (disclosure)  

### 8. Appearance

Keep skin controls. Add note: “Themed Launch loads this skin into the browser engine.” Link to Preferences → default Launch themed.

### 9. Preferences (NEW)

- Auto-start server on open (default on)  
- Default launch: plain vs themed  
- Visual effects: full / reduce motion / off  
- Confirm quit when browsers live  

### 10. Log / Help

Log: add filter + reveal file. Help: short Getting Started, keyboard cheatsheet, links to local docs paths / README.

---

## Empty / loading / error patterns

Introduce DesignSystem atoms:

| Atom | Behavior |
|---|---|
| `EmptyState(icon, title, message, primaryAction?)` | Used for no profiles, no proxies, cookies not running, no identities, etc. |
| `InlineError(message, retry?)` | Card-level failures |
| `BusyOverlay` / button ProgressView | Existing pattern standardized |
| Banner action | Optional trailing button (“Launch”, “Open Preferences”) |

Rules:

1. **Server down** → detail panes show EmptyState “Start the local server” with Start action; forms disabled.  
2. **409 / not running** → specific copy, not generic “Could not …”.  
3. **Partial cookie import** → keep skipped list.  
4. **Destructive** → confirmationDialog with consequence sentence (already used for delete/clear/credentials).  

---

## Design-system tokens (canonical)

Already in `DesignSystem.swift` — **do not fork**:

- Surfaces: `void`, `panel`, `raised`, `inset`  
- Strokes: `stroke`, `strokeStrong`  
- Text: `text`, `textDim`, `textFaint`  
- State: `live`, `starting`, `failed`, `accent`  
- Type: `Typo.title|heading|body|small|value|mono*`  

Enhancement plan may **add** (not replace):

- `Palette.warning` if needed beyond `starting`  
- `EmptyState`, `PillBadge`, `SubnavTabBar`, `SearchField` styled like `MonoField`  
- Motion: `Harmonica.spring` already used — respect Preferences effects flag  

App chrome remains dark (`colorScheme: .dark`) even if panel skin is light — intentional split between **operator console** and **browser chrome**.

---

## Wiring to remaining completion work

| Completion task | UI/UX plan ownership |
|---|---|
| **T9 Identity/Persona** | Finish store wire-up + API/MCP (blocking); Swift library + attach UI is **in this UI plan** |
| **T10 Archives** | API + Swift actions **in this UI plan** (or joint tasks) |
| T11 CLI | Out of UI plan |
| T12 Spark | Out of UI plan |
| T13 Polish | Overlaps: themed launch UX, panel parity — UI plan covers HollowApp half |

Cookie export client is a **P0 UI gap** against already-live API (post-T4).

---

## Success criteria

### Must

- [ ] Sidebar IA includes Identities, Personas, Archives (or equivalent discoverable entry points).  
- [ ] User can CRUD identity & persona, attach to profile, see ids round-trip via API; launch applies geo from attached identity.  
- [ ] User can export/import profile archives from HollowApp with unsigned-archive copy.  
- [ ] Cookie **export** works from Cookies UI (Netscape and/or JSON).  
- [ ] Launch supports **themed** path from UI; preference for default.  
- [ ] Profile search + keyboard move selection in sidebar.  
- [ ] Dirty draft discard confirm; quit checks unsaved draft.  
- [ ] Shared EmptyState used on primary empty surfaces; zero critical flows without loading/error affordance.  
- [ ] Baseline accessibility labels on sidebar rows and primary actions; Reduce Motion / effects preference disables Matrix/Harmonica.  
- [ ] DesignSystem remains single token source; AgentsView brought onto tokens.  
- [ ] No App Store / spoofing work; Rust changes limited to API gaps above.  
- [ ] `swift test` green; WireContract covers identity/persona/archive payloads when added.

### Should

- [ ] Profile detail subnav tabs.  
- [ ] Stop-all browsers; confirm stop server when live.  
- [ ] Preferences scene; Help cheatsheet.  
- [ ] Proxy filter; log filter.  
- [ ] Duplicate profile.

### Nice

- [ ] Command palette; identity presets; per-profile browser logs; restart server control.

---

## Risks & open decisions

| Topic | Recommendation |
|---|---|
| Sidebar vs `NavigationSplitView` | Keep custom visual; invest in keyboard. Revisit only if a11y fails. |
| Identities + Personas as two nav items vs one “Library → People” | Two items clearer for domain; combine under “Library” group. |
| Free-form timezone vs identity-only | Inherit-when-attached; allow override only in Advanced (explicit). |
| Where Preferences live | Nav item **or** macOS Settings scene — prefer Settings scene + sidebar link. |
| T9 untracked `identity.rs` | Resume T9 first in plan (wire + tests + commit) before Swift library UI. |
| AgentsView size (~66k) | Split file in UI plan task; behavior preserve. |

---

## Out-of-scope reminder for implementers

Do not: ship spoofing; rewrite `launch.rs` identity application beyond attaching `GeoIdentity`; add cloud identity sync; require notarization; delete Matrix/Harmonica (gate them instead).
