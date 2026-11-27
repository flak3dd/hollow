# The Atlas Browser — Fully Dynamic Structure Build

**Status:** conceptual · **Audience:** operators, engineers, red-team planners  
**Companion surfaces:** `footprint-antidetect-capabilities.md` (the capability map), Phase 3/5/6 Atlas phase docs, Project Atlas integration map.  
**Thesis:** nothing about a profile's identity is baked into the browser binary. The identity, the footprint surface, and the trust posture are **built dynamically, per profile, at launch, and kept coherent for the life of the session** — from a stock engine to a fully-constituted Atlas browser in seven stages.

---

## 1. What "dynamically built" means here

A conventional anti-detect browser ships as a pre-built binary with the spoofing compiled in: one browser, one baked fingerprint posture, updated by shipping a new binary. The Atlas browser inverts this. The engine is **stock** (discovered system Chrome or a pinned vendored build), and everything that makes it *this profile's* browser is constructed at launch time from profile data:

- The **bundle identity** (name, icon, menu-bar presence) is a per-profile copy built on demand.
- The **network egress** (proxy, DNS resolution, geo) is attached per launch.
- The **identity surface** (UA, client hints, platform, locale, timezone, geolocation) is applied after attach, per target.
- The **continuity guarantee** (every future tab and iframe gets the same surface) is a live watcher, not a compiled-in property.
- The **trust posture** (coherence score, gates, bands) is computed against the live built profile and can feed back into it.

The binary is never the product. The **build pipeline** is the product. This is what makes the structure composable, auditable, and disposable: a profile is data, the browser is a function of that data evaluated at launch.

---

## 2. The seven-stage dynamic build pipeline

Each stage is evaluated per launch, in order. Each consumes the output of the previous one.

### Stage 0 — Engine resolution (stock base)

The build starts from a stock engine: either a system-installed Chromium-family browser discovered by preference (Chrome → Chromium → Brave → Edge), or a pinned vendored binary under the data root. Nothing about the engine is modified at this stage — the fingerprint baseline is a real, up-to-date browser, which is the crowd every profile wants to blend into. **Engine drift is a feature**: a stock Chrome that tracks the user's normal update cadence stays in the crowd; a frozen binary falls out of it. *(crates/profile `Engine`, `EngineKind`.)*

### Stage 1 — Dynamic bundle build (branding)

A per-profile copy of the engine bundle is built on demand: `<Profile Name>.app`, the profile's icon installed if found. The copy is **reused, not rebuilt, when it is still valid** — a `BrandStamp` beside the bundle records source bundle, source `Info.plist` mtime, profile name, and icon mtime; a copy is reused only when every field still matches, so a Chrome update or an icon change rebuilds rather than leaving a profile wearing last month's browser. *(crates/profile `branding.rs`, `BrandStamp`, `Branded`.)*

This is the first sense in which the browser itself is dynamically built: the artifact the operator sees in the menu bar does not exist between launches except as a cached derivation of profile data plus the current engine.

### Stage 2 — Launch-time composition (session scoping)

The branded engine is launched with a per-profile user-data-dir (isolated jar, isolated storage, isolated history), the profile's proxy attached (SOCKS5h or HTTP CONNECT with encrypted credentials — DNS resolves at the exit, not the host), and the launch flags the profile configures. Singleton locks are cleared so a stale host Chrome cannot capture the session. *(crates/api `launch.rs`; crates/proxy.)*

### Stage 3 — Post-launch override application (identity surface)

After the browser answers on its debugging port (with a grace period, because the process exists before the port does), the identity surface is applied. These are **not launch flags** — a UA on the command line is visible in the process table, and `--lang` was measured to do nothing — they are CDP commands: `Emulation.setLocaleOverride` **before** `Network.setUserAgentOverride`, each failure attributed, because a locale override that silently did not apply leaves the browser reporting the host's language while the profile claims another. *(crates/gateway `overrides.rs` — the ordering rule.)*

The override set is resolved by a three-step precedence:

1. An attached **GeoIdentity** wins for timezone, locale/Accept-Language, and geolocation.
2. Else **proxy-geo auto-adjust** fills timezone and Accept-Language from the exit's country.
3. Else free-form **BrowserSettings** apply unchanged — and always supply what neither identity nor proxy geo owns (today: user-agent).

Hollow never invents a locale from an unknown country: if the toggle is on but the country is unmapped, step 2 is a no-op and existing values stand. *(crates/api `launch.rs` `post_launch_overrides_for`; crates/core `resolve_post_launch_overrides`.)*

### Stage 4 — Dynamic supervision (the structure follows targets)

A CDP override is per-target. Sent once to the page that existed at launch, they would leave every later tab reporting the host's real identity while the first page claims the profile's — a browser that contradicts itself across tabs is exactly what a fingerprinting page looks for. So the build installs a **browser-level watcher**: every new target (page, iframe) is attached with `waitForDebuggerOnStart`, receives the same override set **before its first navigation**, and is released once they land. The watcher lives exactly as long as the browser does. The same attach installs the in-page agent bar — two watchers on one browser would be two auto-attach clients waiting on each other's release, so there is one. *(crates/gateway `overrides.rs` `supervise`, `OverrideWatch`.)*

This is the stage that makes the structure *fully* dynamic rather than launch-time-only: the identity surface is not applied once, it **follows the browser's topology for the life of the session**.

### Stage 5 — Dynamic trust evaluation (the matrix)

The built profile is then **graded against itself**: the diagnostic plane collects ~27 live browser signals and computes the Aggregate Trust Matrix — `(0.30·L1 + 0.20·L2 + 0.25·L3 + 0.25·L4) × ∏(G1..G10) × CardTerm` over four pillars (static coherence, jar/storage forensics, proxy/geo trust, storage maturity) with multiplicative veto gates (workspace IP collision, stale WAF token replay, CGNAT, DBSC cross-host, card gates). The score lands in one of three bands — ready / caution / veto — with remediation reason codes. *(crates/validator `coherence.rs`, `collect.rs`; ships today with G1–G7.)*

Crucially, this is dynamic in both directions: the matrix scores the browser *as built*, and **auto-fix feeds back into the build** — proxy lock, automation concealment, geo/locale sync, OS-matched UA/WebGL parity, entropy seed, and WAF token purge are applied to the profile and re-scored. The structure is not built once and trusted; it is built, measured, corrected, and rebuilt. *(crates/api `auto_fix_coherence`.)*

### Stage 6 — Passive observation (the fork layer, Atlas Phase 5)

Where the shipped product observes through CDP, the Phase 5 browser-core fork makes the browser itself a passive observer: `WebContentsObserver` + `URLLoaderNetworkServiceObserver` capture cross-origin WAF headers invisible to page JS; `CookieManager::AddGlobalChangeListener` sees HttpOnly/WAF token state flips without touching `document.cookie`; DBSC observers track session registration. The fork's constraint is rebase-tax discipline — minimal, additive, browser-process-only patches — so the dynamic structure stays cheap to carry across 26 Chromium trains a year. The fork **never** uses `Runtime.enable`/`Console.enable` in live navigation (V8 serialization + timing side channel, r² 0.35–0.80), so observation does not itself become footprint. *(docs/atlas Phase 5.)*

---

## 3. The reactivity model — what the structure responds to

A fully dynamic structure is defined by its triggers. The Atlas browser's build responds to:

| Trigger | Response | Stage |
|---|---|---|
| New tab / iframe appears | Overrides applied before first navigation; agent bar reinstalled | 4 |
| Engine update (new `Info.plist`) | Branded copy rebuilt from the new stock engine on next launch | 1 |
| Profile rename / icon change | Bundle rebuilt (`BrandStamp` mismatch) | 1 |
| Identity attached / detached | Override set re-resolved by precedence | 3 |
| Proxy rotated | Geo coherence re-derived (or kept when unknown — never invented); WAF tokens purged when stale | 2, 3, 5 |
| Trust score falls in caution/veto band | Remediation codes; auto-fix rewrites profile settings; re-score | 5 |
| WAF challenge observed in-flight | Passive observers record it; HUD surfaces it (fork layer) | 6 |
| Stale singleton from a host Chrome | Locks cleared before spawn | 2 |

The invariant that holds across all of them: **the browser never contradicts itself across targets, and the profile data is always the single source of truth the browser is derived from.**

---

## 4. Where the dynamic structure lives (crate/phase map)

| Build concern | Lives in | Notes |
|---|---|---|
| Engine discovery / vendoring | `crates/profile` `engine.rs` | Stock base; drift is a feature |
| Per-profile bundle build + reuse stamp | `crates/profile` `branding.rs` | The browser artifact is a cache, not a product |
| Session scoping, proxy attach, launch | `crates/api` `launch.rs`, `crates/proxy` | Per-launch composition |
| Override precedence + application | `crates/core` + `crates/gateway` `overrides.rs` | Locale-before-UA ordering rule |
| Target supervision | `crates/gateway` `overrides.rs` `supervise` | One watcher per browser, for its lifetime |
| Identity defaults (OS parity, entropy seed) | `crates/core` `identity.rs` | `ClaimedOs` canonical strings |
| Trust matrix + auto-fix loop | `crates/validator` `coherence.rs`, `crates/api` | Ships G1–G7; G8–G10 + CardTerm are the card layer |
| Passive observers / HUD | Phase 5 fork (design) | Browser-process-only, additive |
| IP intelligence waterfall / echo probes | Phase 4 (design) | Stage 0 local veto → cache → commercial |

---

## 5. Failure modes unique to a dynamic build

- **Partial application.** The classic dynamic-build failure is a stage that half-applies: locale applied but UA not, overrides on the launch page but not tab two. The ordering rule, per-failure attribution, and the supervision watcher exist precisely because partial application *creates* the contradiction the build was meant to prevent.
- **Cache staleness.** The branded bundle is a cache keyed by `BrandStamp`; a cache that outlives its inputs (engine updated, profile renamed) is a profile wearing last month's browser. The stamp comparison is field-by-field for this reason.
- **Invented values.** Every precedence step is allowed to *keep* what exists; none is allowed to *invent* (unknown proxy country → no locale invention). A dynamic structure that fabricates coherence inputs is worse than one that leaves them blank, because fabricated inputs score as clean.
- **Observation becoming footprint.** Stage 6's observers are constrained to passive mechanisms because an observer that perturbs the observed (CDP runtime domains, page-context injection) turns the diagnostic into a signal. The fork's test bar is zero page-visible leaks at r² < 0.1.
- **Two watchers on one browser.** The supervision attach also carries the agent bar; a second auto-attach client would deadlock against the first's `waitForDebuggerOnStart` release. One watcher per browser is a structural rule, not a preference.

---

## 6. What the Phase 5 fork adds to the dynamic structure

The shipped product builds the structure **around** a stock browser (CDP-level: stages 0–5). The fork moves the deepest layers **into** the browser: native stealth masking, passive-observer cross-tab consistency, memory-only mode, verified match to live Chrome internal state. The division of labor stays the same as the daemon's: ≥ 60% of diagnostics out-of-process; the fork carries only what must live in-browser. The dynamic build does not change shape when the fork lands — stages 3–4 gain native depth, stage 6 gains the observers — which is the point: the pipeline is the architecture, and the engine is swappable beneath it.

---

## 7. Summary

The Atlas browser is best understood as a **function, not an artifact**: `browser = build(engine, profile, identity, proxy, trust_policy)` evaluated per launch, supervised per target, measured per session, and corrected by feedback. Every stage is dynamic, every stage is grounded in an existing crate or a phase doc, and the whole holds together on two invariants — the profile data is the single source of truth, and the browser never contradicts itself across targets.
