# HollowApp UI/UX Audit — Findings & Prioritised Fixes

**Date:** 2026-12-04 (AEST) · **Updated:** Post-Update Verification Pass across 54 macOS Swift files (`DesignSystem`, `LightweightAgentUX`, `StructuredAgentVerdictView`, `TeamRunStudioViews`, `ProcessLogReviewSheet`)
**Scope:** `apps/HollowApp` (macOS), `apps/HollowiOS` (iOS), `apps/HollowWindows` (WPF), `crates/api/src/panel.html` (web panel), `website/` (marketing)
**Method:** Static code audit of every UI surface + WCAG 2.1 contrast computation against the *actual* `Palette` values + doc-vs-code verification.
**Companion docs:** [`2026-09-30-hollowapp-ui-ux-design.md`](../specs/2026-09-30-hollowapp-ui-ux-design.md) · [`2026-09-30-hollowapp-ui-ux-az-checklist.md`](2026-09-30-hollowapp-ui-ux-az-checklist.md)
**Canonical Palette Decision:** Keep the new lightened Slate-Blue (`#21283A` dark base) + Pearl-Mist (`#F1F4F9` light base) + darker smoked-glass containers/buttons (`Palette.glassCardTop/Bottom`, `Palette.glassButtonTop/Bottom`) in macOS `DesignSystem.swift` as canonical, and sync `design/tokens.json`, `DesignTokens.swift`, `panel.html`, and `HollowiOS` forward to match it.
**Verdict:** The visual language is genuinely distinctive and the craft on *safety-critical* flows, structured agent verdicts, and smoked-glass agent stream surfaces is unusually high. The remaining gaps are not in taste — they are in **systemic enforcement**: `DesignTokens` and downstream surfaces still trail the new macOS palette, and light-mode contrast / keyboard focus / macOS text scaling remain only partially verified.

---

## 1. What is genuinely strong (do not regress)

| # | Strength | Evidence |
|---|---|---|
| 1 | **Safety-critical flows are excellent.** Destructive proxy/identity credential clearing uses write-only fields + explicit "clear" confirm. Profile delete explains *whether a browser will be stopped first*. | `ProxiesView` + `ProxyDraft.clearsStoredCredentials`; `ContentView.swift:143-166` branches the delete message on `model.running[id] != nil` |
| 2 | **Coherent semantic status model.** One `ServerState.tint` is the single source for sidebar dot, status band, and header, so they can never disagree. | `DesignSystem.swift:197-208` |
| 3 | **Motion is properly gated.** `accessibilityReduceMotion` **and** a user Effects pref gate glows and MatrixRain; glow is suppressed when not key. | `DesignSystem.swift:475-479, 521, 834, 1030`; `MatrixRainView.swift:244-249` |
| 4 | **Rich, keyboard-driven command palette.** Scoped (All/Profiles/Settings/Actions), full arrow-key + Return + Esc handling, disabled-state reasons. | `CommandPaletteView.swift:62-90, 501-504` |
| 5 | **Dirty-state protection is thorough.** Leaving a profile/proxy/identity with unsaved edits is intercepted with a confirm; quit is also guarded. | `ContentView.swift:524-537`; checklist S3 |
| 6 | **The web panel has the most mature a11y of the three surfaces.** 12 distinct `aria-*` attributes, semantic landmarks (`main`/`nav`/`header`/`aside`), `aria-live`, `aria-busy`, and real light-mode ink tokens. | `panel.html` — 41 `aria-label`, 9 `aria-live`, 10 `focus-visible`, lines 166-201 |
| 7 | **iOS correctly uses Dynamic Type.** Its `Typo` scale is built on `Font.system(.body/.caption/…)`, so it scales with the system setting. | `HollowiOS/DesignSystem.swift:51-61` |
| 8 | **Onboarding earns its place.** 4 steps that explain *why* (loopback privacy, coherence gates), with Skip + a final "Create first profile" action — not just OK. | `FirstRunTourView.swift:17-42, 134-150` |
| 9 | **Structured, provenance-backed Agent & Team verdicts.** Single-agent `Done`, partial budget summaries, and multi-agent verdicts parse and render clean headings, key-value findings, Markdown tables, collapsible JSON payloads, extracted `TaskWorkspace` entities, and proof badges. | `StructuredAgentVerdictView.swift` (`VerdictFormatter`, `StructuredAgentVerdictView`); `orchestrator.rs`, `cognitive.rs` |
| 10 | **Simplified smoked-glass Agent & Multi-Agent Stream UX.** Unified 3-posture intent bar, slide-over `UnifiedRunInspectorDrawer`, 3-card `TeamRunLauncherSheet` ("Launch Multi-Agent Stream"), and tabbed `Multi-Agent Stream` review sheet with collapsed-by-default technical claim JSON. | `LightweightAgentUX.swift`, `TeamRunStudioViews.swift`, `ProcessLogReviewSheet.swift` |

---

## 2. Documented design intent vs. reality

`design/tokens.json` states it is *"the one source for colour, type, spacing and radius across the Mac app, control panel and website."* It is not.

| Claim | Reality | Severity |
|---|---|---|
| One token source for all surfaces | `DesignTokens.swift` is generated but has **0 references** anywhere. `DesignTokens.Space`/`.Radius`/`.Color`: **0 uses**. | **P1** |
| Tokens are the source of truth | `design/tokens.json`, `panel.html`, and `HollowiOS` still define legacy `#171C28` surfaces, trailing the new lightened macOS Slate-Blue (`#21283A`) + Pearl-Mist (`#F1F4F9`) + smoked-glass `Palette`. **Confirmed direction:** sync `tokens.json` → `DesignTokens.swift` → `panel.html`/`HollowiOS` *forward* to the macOS palette. | **P1** |
| Sidebar search exists | **No sidebar search at all** — no `SearchField`, no `.searchable` in `CalmProfileSidebar`. The 2026-09-30 checklist lists "sidebar scale (search + keyboard)" as a top **P0 theme**. | **P1** |
| `↑`/`↓` switch sidebar profiles | **0 `onMoveCommand` in the entire repo.** The only arrow-key handling is inside the command palette. Claimed in `USER-GUIDE.md:31`, `USER-GUIDE.md:107`, and `HelpView.swift:89` — three places. | **P1** |
| 70 MCP tools | Marketing says **70** (correct — verified `grep -c '^    #\[tool\]'` = 70). In-app tour says **63**. | **P2** |
| Docs describe current IA | `USER-GUIDE.md:27-38` lists 9 flat sidebar items. Reality is 5 sidebar items (All Profiles, Proxies, Agents, Vault, Settings) + hub sub-tabs (Network & Profiles → Proxies/Identities/Archives; Settings → Preferences/Appearance/Server/Logs/Help). | **P2** |
| Shortcut row in Help | `HelpView.swift:90` documents `⌘K / ⌘⇧K` for the *in-browser* Co-Pilot. In the Mac app `⌘K` opens the command palette. Same chord, opposite meaning, same product. | **P2** |

---

## 3. Accessibility & contrast (measured, not estimated)

Contrast was computed against the **actual** `Palette` component values (not tokens.json) using WCAG 2.1 relative luminance.

### 3.1 macOS — dark mode

| Foreground | Min ratio | Verdict |
|---|---|---|
| `text` | 8.06 | ✅ |
| `textDim` | 6.11 | ✅ |
| `textFaint` | 4.35 | ⚠️ fails AA (4.5) on `elevated` |
| `accent` | **3.43** | ❌ fails AA on `raised` (4.41), `elevated` (3.43), glass top (3.88) |
| `live` | 4.80 | ✅ |
| `starting` | 5.27 | ✅ |
| `failed` | **3.06** | ❌ fails AA on `raised` (3.94), `elevated` (3.06), glass top (3.46) |

### 3.2 macOS — light mode (the serious one)

| Foreground | Min ratio | Verdict |
|---|---|---|
| `live` | **2.33** | ❌ fails **even the 3:1 non-text threshold** on every surface |
| `starting` | **2.03** | ❌ fails 3:1 on every surface |
| `failed` | 3.30 | ❌ fails AA text (passes 3:1 for icons only) |
| `accent` | **3.58** | ❌ fails AA on `panel`, `elevated`, `inset`, `deep` |
| `textFaint` | 4.28 | ⚠️ fails AA on `elevated` |

Because `live`/`starting` are used raw for **status dots and tunnel icons in the light-mode sidebar** (`ContentView.swift:943-951` for iPhone tunnel badge; `CalmSidebarProfileRow`, `ContentView.swift:1040-1055` for `dotColor`), a running profile's green dot measures **2.59:1** against `Palette.deep` and the starting amber measures **2.26:1** — both below the 3:1 required for meaning-bearing non-text UI. Notably, `CalmSidebarProfileRow`'s adjacent `"Live"` and `"Fix"` text labels (`statusWord`, lines 1047-1055) already use `Palette.readableInk(for:scheme:)`, whereas `isBusy` (`starting`) shows no `"Starting"` word alongside the amber dot.

**The fix already exists and is over halfway applied.** `Palette.readableInk(for:scheme:)` (`DesignSystem.swift:170-195`) darkens semantic ink in light mode and is now used **85 times**. However, raw `.foregroundStyle(Palette.live|starting|failed|accent)` still appears **75 times** across macOS Swift files, skipping it.

### 3.3 The web panel does this correctly — copy its approach

`panel.html:166-201` defines explicit light-mode ink tokens:

```
--live-ink: #086F48;  --warn-ink: #8A5200;  --fail-ink: #B42323;  --accent-ink: #294EB3;
```

Measured, these land at **5.0–7.4:1** on every panel surface. The panel keeps the raw status hues for dots/borders (where 3:1 suffices) and uses the `-ink` variants for text — exactly the right separation, and the pattern the macOS app should adopt (it already has the function; it needs the sweep).

### 3.4 Other accessibility findings

| Finding | Evidence | Severity |
|---|---|---|
| **No Dynamic Type / text scaling on macOS.** `Typo` is 11 fixed `Font.system(size:)` values (10–17pt). No `.dynamicTypeSize`, no text-style fonts for body copy. | `DesignSystem.swift:212-227` | **P1** |
| **91 declarations below 11pt**, including `Typo.monoMicro` (at 9.5pt). That is below Apple's 11pt macOS minimum for body text. | measured grep across 54 files | **P1** |
| **No visible keyboard focus ring on custom rows.** The sidebar is hand-built (a deliberate, documented choice) but `focusable`/`focusRing` is absent; only `TextField`s take focus. Tab-through users cannot see where they are. | 0 `focusable` on custom rows; checklist N2 still "Missing" | **P1** |
| **Only 76 `accessibilityLabel` occurrences for interactive controls.** The sidebar row and delete action *are* labelled (good), but coverage is thin on icon-only controls. | measured | P2 |
| **Web panel has no `prefers-reduced-motion`** despite 13 transitions. The Mac app treats Reduce Motion as a first-class concern; the panel ignores it entirely. | `grep -c prefers-reduced-motion` = 0 | **P1** |
| **iOS tap targets below 44pt.** 17 fixed frames under 44×44 (e.g. `24×28`, `28×28`, `34×34`). | measured in `apps/HollowiOS` | P2 |

## 4. Visual system & hierarchy

| Finding | Evidence | Severity |
|---|---|---|
| **The type scale is not enforced.** 629 `Typo.*` token uses vs **565 hardcoded `.system(size:)`** calls across **25+ distinct point sizes** — any typographic rhythm outside core components is coincidental. | measured across 54 files | **P1** |
| **Spacing is ad-hoc.** `spacing:` uses 19 distinct values; only 4/8/16 are token values. `DesignTokens.Space` is never referenced. `spacing: 8`, `10`, `6`, `12`, `5`, `2` — the 10/6/5 family is on no scale. | measured | **P1** |
| **No display size, flat hierarchy.** The largest token is `Typo.title` = 16pt. `CalmHubContainer` uses an unmanaged 18pt for page titles; only ~17 sizes ≥20pt exist in the whole app. A "control room" with 13pt body and 16pt titles has almost no typographic hierarchy to navigate by. | `DesignSystem.swift:212-227`; `ContentView.swift:1244` | **P1** |
| **Width is capped while height is not.** Four screens use `maxWidth: 920` centered but scroll vertically — so on a 1920px display you lose ~390px of margin per side to nothing *and* still scroll unboundedly. | `WorkspaceOverview.swift:6`, `ContentView.swift:623`, measured `maxWidth: 920` ×4 | P2 |
| **`lineLimit(1)` ×115** — heavy truncation. `.help()` appears 94 times across 200+ `Image(systemName:)` uses, so some truncated values and icon buttons lack tooltips. | measured | P2 |
| **112 fixed `.frame(width:)`** values (e.g. `440`, `46`, `26`) — the main breakage risk at accessibility text sizes and narrow windows. | measured | P2 |

---

## 5. Interaction, IA & discoverability

| Finding | Evidence | Severity |
|---|---|---|
| **Three-level navigation with no breadcrumb.** Sidebar (5 items) → hub tabs (5 under Settings) → in-page sections. `CalmHubContainer` shows a title + tab strip, but the sidebar highlight only covers a *group* (`isSystemItem`, `isNetworkHubItem`), so the sidebar cannot tell you which of 5 Settings tabs you're on. | `ContentView.swift:33-66, 636-649` | **P1** |
| **`⌘K` / `⌘I` / `⌘0` are bound twice** — once in the menu bar (`HollowApp.swift:57-69`) and again on hidden zero-size buttons (`ContentView.swift:252-277`). The hidden set also binds `⌘1…⌘5` to inspector lenses *and* to Settings tabs — the same chords mean different things depending on focus. Duplicate registration is fragile. | verified overlap | **P1** |
| **No standard Help menu.** No `CommandGroup(replacing: .help)` anywhere; `HelpView` is reachable only via Settings → Help or a banner action. macOS users expect ⌘? to work. | grep = 0 | P2 |
| **`⌘S` only fires while a profile is focused.** It is attached to the Save button inside `ProfileDetailView:519`, so saving a proxy or identity draft has no keyboard path despite `HelpView.swift:88` promising "Save profile draft". | verified | P2 |
| **22 sheets, 1 popover.** Heavy modal usage; several multi-step flows (create profile, run review, process log) could be inline or inspector-based, which would also help the "where am I" problem. | `grep -c '.sheet('` = 22 | P2 |
| **Schedule/watch run history is surfaced, but `nextRunAt` preview is still absent.** **Resolved for run inspection:** `UnifiedActivityFeedView` (`LightweightAgentUX.swift:728, 833-834, 851`) surfaces Watchers & Schedules under `"Scheduled & Watchers"`, while `UnifiedRunInspectorDrawer` (`LightweightAgentUX.swift:1413, 1854-1865`) and `ScheduleProcessReviewView` (`ProcessLogReviewSheet.swift:1269-1415`) fetch `GET /agent/schedules/{id}/runs`. **Remaining gap:** collapsed schedule rows do not show a `nextRunAt` countdown at a glance. | verified in `LightweightAgentUX.swift` & `ProcessLogReviewSheet.swift` | P2 |
| **Empty/loading/error is implemented but not systematised.** `EmptyState` exists (`DesignSystem.swift:904`) and `WorkspaceOverview` has proper mutually-exclusive stages (`offlineStage`/`syncFailedStage`/`loadingStage`/`emptyStage`/`populatedStage`) — but other screens hand-roll states, producing inconsistent tone and structure. | `WorkspaceOverview.swift:48-60` vs 279 `isEmpty` checks | P2 |

---

## 6. Cross-platform consistency

| Finding | Evidence | Severity |
|---|---|---|
| **macOS leads, panel & iOS lag behind.** The macOS app adopted the lightened Slate-Blue (`#21283A`) + Pearl-Mist (`#F1F4F9`) + smoked-glass palette (`DesignSystem.swift`), leaving `tokens.json`, `DesignTokens.swift`, `panel.html` (`#171C28`), and `HollowiOS` (`#171C28`) behind until synced forward. | measured | **P1** |
| **Three divergent palettes (to unify around macOS).** macOS `Palette` ≠ `tokens.json` ≠ iOS `Palette` ≠ panel CSS for `bg.base` and elevated/glass steps. | measured | **P1** |
| **Motion policy is inconsistent.** Mac: Reduce Motion + Effects pref + pause-when-not-key. Panel: none. iOS: ad-hoc transitions. | grep | P2 |
| **Accessibility floor differs by platform.** Panel: landmarks, `aria-live`, `focus-visible`. iOS: Dynamic Type, 25 labels. macOS: most labels, no scaling, no focus ring. Windows (WPF): `AutomationProperties` used, but no shared token/type system. | measured | P2 |

---

## 7. Prioritised remediation plan

### P0 — Correctness of safety signals (do first)
1. **Sweep the remaining 75 raw semantic foregrounds through `readableInk`.** Replace every raw `.foregroundStyle(Palette.live|starting|failed|accent)` site with `Palette.readableInk(for:scheme:)`. This eliminates the 2.03–3.58:1 failures in light mode.
2. **Fix light-mode status dots & tunnel icon.** `live` measures **2.59:1** and `starting` **2.26:1** on `Palette.deep` — both fail the 3:1 non-text rule. Add darker light-mode dot variants (mirroring `readableInk` / panel `--live-ink` at ≥3.0:1 on `deep`/`inset`) for `CalmSidebarProfileRow.dotColor` and the sidebar iPhone tunnel indicator (`ContentView.swift:943-951`).
3. **Complete non-colour status labels.** `"Live"` and `"Fix"` badges in `CalmSidebarProfileRow` (`ContentView.swift:1047-1055`) already use `readableInk`; add the missing `"Starting"` text label when `isBusy` so starting profiles do not rely solely on amber color.

### P1 — Systemic enforcement
4. **Make tokens authoritative around the canonical macOS palette.** Update `design/tokens.json` and `design/generate.mjs` forward to the macOS lightened Slate-Blue (`#21283A`) + Pearl-Mist (`#F1F4F9`) + smoked-glass tokens, regenerate `DesignTokens.swift`, and wire `DesignSystem.Palette` to read `DesignTokens`.
5. **Sync downstream platforms forward.** Apply the updated `design/tokens.json` surfaces to `panel.html` and `HollowiOS` so macOS, iOS, and the web panel converge on the same palette.
6. **Enforce the type scale.** Add `Typo.display` (~22–24pt) and `Typo.pageTitle`; migrate the 565 hardcoded sizes to tokens, prioritising the 91 sub-11pt declarations. Adopt `.dynamicTypeSize` or relative sizing so text respects accessibility settings — or document the fixed-size decision and justify it against 9–10pt body text.
7. **Add sidebar search/filter.** It is a stated P0 and the profile list is unbounded. Reuse the existing `SearchField` (`DesignSystem.swift:944`).
8. **Add visible keyboard focus indication** to custom sidebar rows and hub tabs (`.focusable()` + focus ring, or `.focusEffect`), and restore arrow-key row navigation — then the `USER-GUIDE`/`HelpView` claims become true instead of aspirational.
9. **De-duplicate shortcut registration.** Own `⌘K/⌘I/⌘0/⌘1…⌘5` in exactly one place (the menu bar), remove the hidden-button layer, and stop overloading `⌘1…⌘5` for two different meanings.
10. **Add `prefers-reduced-motion` to `panel.html`** to match the Mac app's standard.
11. **Add a breadcrumb or make the sidebar reflect hub sub-tab selection** so "where am I" is answerable in ≤1 glance.

### P2 — Polish & truth
12. **Surface `nextRunAt` countdown on collapsed schedule rows** in `UnifiedActivityFeedView` (since `fetchScheduleRuns` in the inspector drawer and `ScheduleProcessReviewView` are already live).
13. Fix doc drift: in-app **63 → 70** MCP tools (`FirstRunTourView.swift:38-40`); rewrite `USER-GUIDE.md` §2 against the real 5-item sidebar + hub tabs; remove `↑/↓` claims or implement them; disambiguate `⌘K`.
14. Add a standard `Help` menu (`CommandGroup(replacing: .help)`) bound to ⌘?.
15. Move `⌘S` to a window-level command so draft saves work outside the profile Overview tab.
16. Audit `lineLimit(1)` ×115 — add `.help()` for every value that can truncate, and cover remaining icon-only buttons with `.accessibilityLabel`.
17. Raise iOS sub-44pt tap targets to 44×44.
18. Consider converting 3–4 of the remaining 22 sheets into inline/inspector flows.

---

## 8. Measurement notes / reproducibility

- Contrast: WCAG 2.1 relative luminance, `L = 0.2126R + 0.7152G + 0.0722B` on linearised sRGB; ratio `(L₁+0.05)/(L₂+0.05)`. Computed against `DesignSystem.swift` `Palette` components (the values actually rendered), and separately against the panel's hex tokens.
- Counts produced with `grep -r`/`awk` over `apps/HollowApp/Sources/HollowApp/*.swift`, `apps/HollowiOS/Hollow/*.swift`, `crates/api/src/panel.html`, `crates/api/src/mcp/mod.rs`.
- MCP tool count verified as `grep -c '^    #\[tool\]' crates/api/src/mcp/mod.rs` = **70**.
- `DesignTokens` reference count verified as **0** outside its own definition.
- The app's own `UIRenderTests.swift` (3,701 lines; 132 tests across 11 suites) renders dark and light snapshots (including `StructuredAgentVerdictView`, `TeamRunLauncherSheet`, and `TeamRunProcessReviewView`), but its only contrast assertion is `filledButtonInkContrasts()`; it does not yet assert **text-on-surface >= 4.5:1**, **light-mode dot-on-rail >= 3.0:1**, **zero raw semantic `.foregroundStyle` regressions**, or Dynamic Type scaling — which is why §3 regressed unnoticed. Adding those automated assertions would prevent recurrence.

---

## 9. Remediation Applied (2026-12-04)

- **P0 (Safety & Contrast):** Added WCAG AA (`>= 4.5:1`) `Palette.accentInk` / `liveInk` / `startingInk` / `failedInk`, extended `Palette.readableInk` to both dark & light schemes, swept all remaining raw semantic `.foregroundStyle` sites (`0` remaining), added `Palette.dotFill(for:scheme:)` (`>= 3.0:1` light-mode dots) inside `StatusDot` and the sidebar tunnel badge, and added the `"Starting"` status label alongside `"Live"` and `"Fix"` in `CalmSidebarProfileRow`.
- **P1 (Systemic Tokens, A11y & Navigation):** Synced `design/tokens.json` → `DesignTokens.swift` / `design_tokens.rs` / `DesignTokens.cs` / `design-tokens.css` forward to the canonical macOS Slate-Blue + Pearl-Mist + smoked-glass palette; wired `DesignSystem.Palette` directly to `DesignTokens.Color`; updated `panel.html` (plus `@media (prefers-reduced-motion: reduce)`) and `HollowiOS/DesignSystem.swift`; added `Typo.display` & `Typo.pageTitle` with sub-11pt token floor; added sidebar profile filter (`Esc` clears), keyboard focus ring, `↑`/`↓` arrow-key profile navigation, sidebar sub-tab sublabels + hub breadcrumb; deduplicated `⌘K`/`⌘I`/`⌘0`/`⌘1–⌘5` exclusively into `HollowApp.swift` menu bar commands.
- **P2 (Polish, Truth & Regression Tests):** Raised iOS browser/swatch tap targets to >= `44×44`pt; added `Help` menu (`⌘?`) and window-level `⌘S` for active Profile/Proxy/Identity drafts; added `ScheduleViewModel.nextRunSummary` onto collapsed schedule rows; synced `FirstRunTourView.swift` (`70` MCP tools), `HelpView.swift`, and `docs/USER-GUIDE.md`; added automated `wcagContrastAndSemanticInkFloorsHoldInDarkAndLight()` test in `UIRenderTests.swift`.
