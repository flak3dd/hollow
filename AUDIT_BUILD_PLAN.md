# Hollow — Audit & Build Plan (Fix / Update / Enhance)

- **Originally audited:** 2026-12-06 00:16 AEDT, `main` @ `88cf1ac5`.
- **Remediated & re-verified:** 2026-12-06 02:53 AEDT, `main` @ `e0d0410` (pushed to `origin/main`), live `hollow-website` Worker deployed at version `804d2585-bb48-434b-91f8-34311e6cfc47`.
- **Where:** Greg's Mac, `/Users/adminuser/hollow`. Raw logs: `/tmp/hollow-audit/*.log` and `/tmp/hollow-audit/lh-*.json` (not in the repo).
- **Rules used:** every item cites a `file:line`, a commit SHA, a command, or a test result. No invented metrics. Lighthouse figures are mobile runs against live `https://hollowbrowser.com`.
- **Not committed or pushed.** Keep post-remediation updates to this file local until Greg says otherwise (note: `e5eb2ba` previously tracked the initial draft on `main`; either commit this updated status or `git rm --cached AUDIT_BUILD_PLAN.md` per Greg's preference).

---

## 0. Check results (post-remediation @ `e0d0410` vs baseline @ `88cf1ac5`)

| Check | Command | Baseline (`88cf1ac5`) | Post-remediation (`e0d0410`) |
|---|---|---|---|
| Rust format | `cargo fmt --all -- --check` | **FAIL** (8 hunks in 3 files) | **PASS** (0 diffs; fixed in `9d1b3cf`) |
| Rust lint | `cargo clippy --workspace --all-targets -- -D warnings` | PASS | **PASS** (0 warnings) |
| Rust tests | `cargo test --workspace` | PASS: 1,049 passed | **PASS**: 1,057 passed, 0 failed, 63 ignored (38 test binaries) |
| Parity gate | `./scripts/parity-gate.sh --offline` | PASS | **PASS**: `golden_parity` 4/4, `hollow_parity` 2/2, `leak_audit` 4/4, C++20 fork 1/1 & golden vectors byte-identical |
| HollowApp | `cd apps/HollowApp && swift test` | PASS: 136 tests (13 suites) | **PASS**: 139 tests in 14 suites (swift-testing) |
| HollowKit | `cd packages/HollowKit && swift test` | PASS: 8 XCTest | **PASS**: 8 XCTest, 0 failures |
| HollowiOS | `xcodebuild test -scheme Hollow -only-testing:HollowTests` (iPhone 17 Pro sim, `CODE_SIGNING_ALLOWED=NO`) | PASS: 12/12 (5 Swift 6 warnings) | **PASS**: 12/12 passed, **0 Swift 6 `nonisolated` warnings** (`e4f264f`) |
| Windows core | `dotnet run --project apps/HollowWindows/tests/Hollow.Core.Tests` | PASS: 19/19 | **PASS**: 19/19 passed |
| Website types | `pnpm run check` | PASS | **PASS** (`tsc --noEmit` exits 0) |
| Website tests | `pnpm test` | PASS: 93/93 (13 files) | **PASS**: **103/103** across 16 test files |
| Website format | `pnpm exec prettier --check .` | PASS | **PASS** |
| Website build | `pnpm run build:static` | JS 456.29 kB (137.34 kB gzip), `dist/public` 10 MB | **PASS**: entry `index-*.js` **230.09 kB (74.80 kB gzip)** (`-49.6%`), split chunks (`Home` 63.80 kB, `Orders` 108.04 kB, `Privacy` 18.49 kB, `Mac` 18.07 kB, `Terms` 15.04 kB, `ProductPage` 4.03 kB), `dist/public` **5.1 MB** (`-49%`) |
| Worker dry-run | `pnpm cf:dry-run` | N/A (`wrangler` missing from `package.json`) | **PASS**: `wrangler 4.54.0` from `devDependencies`, 155.94 KiB / 38.21 KiB gzip |
| Design tokens | `node design/generate.mjs --check` | PASS | **PASS** ("design tokens up to date") |
| Rust advisories | `audit.toml` + `Cargo.lock` | 0 vulns; 2 unmaintained (`chrono`, `chrono-tz`) | **Documented** in `/audit.toml` (`e4f264f`), 0 vulnerabilities |
| Website advisories | `pnpm audit --prod` / `pnpm audit` | Prod: **6** (1 high, 3 mod, 2 low). All: **89** (4 critical) | **Prod: 0 vulnerabilities (`No known vulnerabilities found`)**. All (dev-only): **0 critical** (52 dev-only inside `wrangler`/`miniflare` & `vite`, down from 89; `1f28243`, `0095b39`) |
| Lighthouse 12 (mobile, live) | `npx lighthouse@12 https://hollowbrowser.com/` and `/pricing` | Home: Perf **68**, A11y 100, BP 75, SEO 100, LCP **7.1 s** (CSP error). Pricing: Perf **94**, LCP **2.5 s** | **Home (`/`):** Perf **97**, A11y **100**, BP **79**, SEO **100**, LCP **2.3 s** (FCP 1.7 s, TBT 30 ms, CLS 0, **0 console errors**). **Pricing (`/pricing`):** Perf **98**, A11y **100**, BP **79**, SEO **100**, LCP **2.0 s** (**0 console errors**) (`0166534`, `e8b078c`, `e0d0410`) |
| Remote D1 migrations | `pnpm exec wrangler d1 migrations list hollow-billing --remote` | 0000 & 0001 applied; 0002/leads missing | **PASS**: `No migrations to apply!` (`0000`, `0001`, `0002_billing_portal_rate_limits.sql`, `0003_leads.sql` all applied on remote `hollow-billing`) |
| GitHub CI | `gh run list --repo flak3dd/hollow` | Blocked by GitHub account billing lock | **Still blocked on Greg**: "The job was not started because your account is locked due to a billing issue." |

---

## 1. In progress (week-one fixes)

| ID | Item | Status / evidence | Remaining acceptance |
|---|---|---|---|
| **IN-1** | Notarize + staple `Hollow-macOS.dmg`, upload to R2, remove the Gatekeeper copy (`GATEKEEPER_STEPS` in `Home.tsx`, `Mac.tsx`, `productPages.ts`) | **Blocked on Greg** storing the notary profile or App Store Connect Issuer UUID (`notarize.sh` now supports `APPLE_API_KEY_PATH`/`APPLE_API_KEY_ID`/`APPLE_API_ISSUER` per `E-01` in `0e54561`, and submits + staples the DMG in `e5eb2ba`). | Store notary credentials, run `notarize.sh`, verify `spctl -a -t exec -vv` + `stapler validate`, upload DMG to R2, and remove `GATEKEEPER_STEPS`. |
| **IN-2** | Purchase / StartTrial conversion events | **Code hardened & deployed (`804d2585`)**: `F-03` event-ID SHA-256 hashing + URL `session_id` stripping landed in `8c34989`. **Awaiting Greg's ad secrets**: `HOLLOW_GA4_MEASUREMENT_ID`, `HOLLOW_GA4_API_SECRET`, `HOLLOW_META_PIXEL_ID`, `HOLLOW_META_CAPI_ACCESS_TOKEN` are not yet set on the Worker. | Set the 4 Worker vars/secrets when ready for live ad measurement, then run one test purchase to confirm deduplicated `Purchase` in GA4 and Meta Events Manager. |
| **IN-3** | `PreferencesView` licence check via `LicenseManager` | **DONE** (`455b130` / PR #9 + `9d37205` / PR #15, pushed to `origin/main`). `PreferencesLicenseTests.swift` passes (`139/139` HollowApp tests). | Complete. |
| **IN-4** | `/orders` billing-portal lookup + `invoice.paid` / `invoice.payment_failed` / `charge.refunded` webhooks | **DONE & DEPLOYED** (`acbaca4` / PR #10 + `8c34989` / PR #12 + `cc32520` / PR #13, live on `804d2585`; migration `0002_billing_portal_rate_limits.sql` applied on remote D1). | Verify in Stripe dashboard that live webhook endpoint subscribes to `invoice.paid`, `invoice.payment_failed`, `charge.refunded`, `charge.dispute.*`, and `customer.subscription.*`. |
| **IN-5** | Lead capture (D1 `leads`, `POST /api/leads`, forms, mobile CTA) | **DONE & DEPLOYED** (`50db066` / PR #11 + `0e54561` / PR #17, live on `804d2585`; migration `0003_leads.sql` applied on remote D1). | Complete. |

---

## 2. Fix

| ID | P | Status | Resolution & evidence |
|---|---|---|---|
| **F-01** | **P0** | **Blocked on Greg** | GitHub Actions jobs still fail in 2–4 s with `"The job was not started because your account is locked due to a billing issue."` Clear the GitHub billing lock on `flak3dd/hollow` so `ci.yml`, `website.yml`, `release.yml`, `hollow-node-image.yml`, and `windows-release.yml` can execute. |
| **F-02** | **P0** | **DONE** (`9d1b3cf`) | `cargo fmt --all -- --check` exits 0 across the workspace. |
| **F-03** | **P1** | **DONE & DEPLOYED** (`8c34989`, `804d2585`) | Browser and Worker derive a one-way SHA-256 hash (`hlw_ev_…`) for GA4/Meta event IDs (`worker/conversions.ts`, `client/src/lib/conversion-events.ts`); `client/index.html` stashes `session_id` to `sessionStorage` and strips the query string via `history.replaceState` before pixels run; `/api/billing/portal` requires an HMAC-signed `portalToken` or email portal link (`worker/billing.ts`). Covered by `conversions.test.ts` & `billing.test.ts`. |
| **F-04** | P1 | **DONE** (`1f28243`, `0095b39`) | Removed unused `streamdown`, `@aws-sdk/*`, `axios`, `drizzle-orm`, `mysql2`, `drizzle-kit`, `@types/google.maps`, and `add`; upgraded `vitest` (`3.2.7`) and `pnpm` (`10.34.5`). `pnpm audit --prod` → **0 vulnerabilities** (`No known vulnerabilities found`); `pnpm audit` → **0 critical**; `tsc`, `vitest` (`103/103`), and `build:static` green. |
| **F-05** | P1 | **DONE & DEPLOYED** (`cc32520`, `804d2585`) | Per-IP D1 rate limiting enforced on `/api/license/verify`, `/api/trial/start`, `/api/billing/resend-email`, and `/api/billing/portal` alongside `/api/billing/portal-link` and `/api/leads` (`server/billingRateLimit.test.ts`). |
| **F-06** | P1 | **DONE & DEPLOYED** (`0166534`, `e8b078c`, `e0d0410`, `804d2585`) | Replaced CSS hero background with preloaded `<img fetchPriority="high">` + `22 KB` `960w` mobile `srcSet` (`hollow-hero-stack-960.webp`), deduplicated `@font-face` rules in `index.css`, switched prerendered routes from `createRoot` to in-place `hydrateRoot`, and code-split `Home` + `/orders` tRPC (`index-*.js` down from `456.29 kB` to `230.09 kB`). Live mobile Lighthouse 12 on `/`: **Perf 97, LCP 2.3 s (< 2.5 s), A11y 100, SEO 100**. |
| **F-07** | P1 | **DONE** (`9d37205`) | `PreferencesView.swift` update check defaults to `https://hollowbrowser.com/api/releases/latest`; verified by Swift test asserting no `hollow.dev` references in `Sources/`. |
| **F-08** | P2 | **DONE & DEPLOYED** (`0166534`, `804d2585`) | Updated `CSP_POLICY` in `worker/index.ts` and `client/public/_headers` for Google Ads regional remarketing; `Privacy.tsx` updated (`0095b39`) to disclose GTM/Google Ads alongside Meta Pixel. Live Lighthouse shows **0 console errors** on `/` and `/pricing` (Best Practices up from 75 to 79). |
| **F-09** | P2 | **DONE & DEPLOYED** (`0e54561`, `804d2585`) | Deleted the 8 unreferenced `website/client/public/manus-storage/*` assets (~4.8 MB). `website/dist/public` shrank from `10 MB` to **`5.1 MB`**. |
| **F-10** | P2 | **DONE & DEPLOYED** (`cc32520`, `804d2585`) | `worker/billing.ts` atomically claims `processed_stripe_events` via `INSERT … ON CONFLICT DO NOTHING` prior to running handlers and releases the claim if a handler throws. Covered by concurrent delivery test. |
| **F-11** | P2 | **DONE** (`0e54561`, `0095b39`) | Synced `docs/CUSTOMER-GUIDE.md`, `docs/superpowers/plans/2026-12-05-hollow-marketing-plan.md` (`53` validator checks, `76` MCP tools), and `docs/superpowers/plans/2026-12-04-hollow-contradiction-remedy-plan.md` (`7-day` trial) with `website/shared/productFacts.ts`. |
| **F-12** | P2 | **DONE** (`e4f264f`) | Removed invalid `nonisolated` modifiers on wrapped properties in `apps/HollowiOS/Hollow/AgentIntents.swift`, `Hollow/AgentActivity.swift`, and `StatusWidget/AgentActivityShared.swift`. `xcodebuild test` passes `12/12` with **0** Swift 6 `nonisolated` warnings. |
| **F-13** | P2 | **DONE** (`0e54561`) | Added root MIT `/LICENSE` matching `Cargo.toml` and `website/package.json`. |
| **F-14** | P2 | **DONE** (`1f28243`) | Pinned `wrangler` (`4.54.0`) in `website/package.json` `devDependencies`; `pnpm cf:dry-run` verified green. |

---

## 3. Update

| ID | P | Status | Resolution / remaining items |
|---|---|---|---|
| **U-01** | **P0** | **Partial (`0e54561`) — GitHub settings on Greg** | `.github/dependabot.yml` landed (`0e54561`) and Dependabot opened PRs `#20`–`#30`. **Remaining on Greg** in GitHub Settings: enable secret scanning + push protection, and protect `main` (require PR + green `ci` / `website` once `F-01` is unlocked). |
| **U-02** | P1 | **DONE** (`0e54561`) | Wired `packages/HollowKit` (`swift test`), `apps/HollowiOS` (`xcodebuild test`), and `./scripts/parity-gate.sh --offline` into `.github/workflows/ci.yml` (will execute on GitHub once `F-01` billing lock clears; all three verified green locally). |
| **U-03** | P1 | **Partial (`0e54561`)** | `.github/workflows/release.yml` added for tag-driven `vX.Y.Z` releases; awaits `F-01` + `IN-1` to cut the first notarized tagged release (`v0.2.0` / `v1.0.0`) and update `/api/releases/latest`. |
| **U-04** | P1 | **Pending `F-01`** | WPF client + `Hollow.Core.Tests` (`19/19`) pass locally; `windows-release.yml` awaits GitHub Actions billing unlock (`F-01`) + Authenticode signing decision. |
| **U-05** | P2 | **DONE** (`0e54561`) | Unified on root `Dockerfile` (deleted `deploy/docker/Dockerfile` and unused `ENV CHROME_BIN`; added `.github/workflows/hollow-node-image.yml`). Local runtime smoke test awaits starting Docker Desktop. |
| **U-06** | P2 | **DONE & DEPLOYED** (`0095b39`, `804d2585`) | Deleted `website/server/stripeWebhook.ts` (single webhook implementation in `worker/billing.ts`), `website/drizzle/`, `drizzle.config.ts`, `manus-webdev.json`, `.manus-starter-init.json`, `template.json`, `vite.config.ts.bak`, `website/Dockerfile`, and unused `server/_core/{dataApi,heartbeat,map,voiceTranscription}.ts`. Replaced `server/db.ts` & `server/purchase.ts` with pure TS dev-only stubs (`-331` lockfile packages). |
| **U-07** | P2 | **Merged branches deleted — unmerged on Greg** | Deleted all **23** merged branches on `origin` (`atlas/aggregate-trust-integration`, `langchain`, `meta-pixel`, `unification/release-1.0`, `ux-redesign-phase2`, `website-release`, and 17 merged `cursor/*` PR branches `#1`–`#19`). **Remaining on `origin` for Greg's review**: 9 unmerged feature branches (`release-1.0-prep`, `ux-followups`, `stress-suite`, `marketing-quick-wins`, `card-autofill`, `agent-workflow`, `stripe-checkout`, `marketing/meta-advantage-promo-suite`, `antidetect-mac-page`) + 11 open `dependabot/*` PRs (`#20`–`#30`). |
| **U-08** | P2 | **DONE** (local `.git`) | Deleted all 257 local `refs/cline/*` refs, ran `git reflog expire --expire=now --all && git gc --prune=now`, and verified `git for-each-ref refs/cline` = `0` and `git log --all --oneline -- cookies.txt attack_chain.py` = `0` hits. Treat any historical local session cookies that were in `cookies.txt` as rotated/expired. |
| **U-09** | P2 | **Greg decision** | Working tree media trimmed (`-4.8 MB` in `0e54561`), leaving historical git object weight (~148 MB) for Greg's decision (leave as-is, adopt Git LFS going forward, or history rewrite). |
| **U-10** | P2 | **DONE** (`e4f264f` + local cleanup) | Added `/audit.toml` documenting `RUSTSEC-2026-0543` (`chrono`) & `RUSTSEC-2026-0555` (`chrono-tz`), and deleted the stale untracked `/Users/adminuser/hollow/vendor/` (`rusqlite-0.32.1`) directory. |

---

## 4. Enhance

| ID | P | Status | Notes |
|---|---|---|---|
| **E-01** | P1 | **DONE** (`0e54561`) | `apps/HollowApp/Scripts/notarize.sh` accepts `APPLE_API_KEY_PATH` / `APPLE_API_KEY_ID` / `APPLE_API_ISSUER` without echoing secrets, wired into `.github/workflows/release.yml`. Ready once `IN-1` & `F-01` are unlocked. |
| **E-02** | P1 | Open (Phase 3) | Signed Sparkle EdDSA (or equivalent) auto-update feed from R2 after `IN-1` + `U-03`. |
| **E-03** | P2 | Open (Phase 4) | Universal (`x86_64` + `arm64`) macOS build in `apps/HollowApp/Scripts/bundle.sh`. |
| **E-04** | P2 | Open (Phase 3) | Add Lighthouse/axe budget check to `.github/workflows/website.yml` once `F-01` runs CI (baseline now Perf 97–98, A11y 100, SEO 100). |
| **E-05** | P2 | **Workflow landed** (`0e54561`) | `.github/workflows/hollow-node-image.yml` added for multi-arch `ghcr.io/flak3dd/hollow-node`; awaits `F-01` CI unlock for first published image. |
| **E-06** | P2 | Open (Greg decision) | TestFlight / `DEVELOPMENT_TEAM` decision for `apps/HollowiOS`. |
| **E-07** | P2 | Open (Phase 4) | Signed Windows MSIX/installer (`apps/HollowWindows/scripts`) after `U-04`. |

---

## 5. Platform & legal risk — Greg to decide

Unchanged exposure summary — requires owner positioning decisions before changing product surface or marketing claims:

| Topic | Evidence | Exposure |
|---|---|---|
| **Card-layer gates G8–G10** | `crates/store/src/card_layer.rs:1-3,16,94,105` | Pacing card attempts or matching billing/egress geo can read as fraud/card-testing facilitation under Stripe, Apple notarization, Google Ads, and Meta policies. |
| **WAF cookie purge** | `crates/api/src/cookies.rs:293,606`, `crates/api/src/cloud_sync.rs:47` | Clearing bot-management tokens on route rotation can read as circumventing site security controls. |
| **"Anti-detect" positioning** | `/antidetect-browser-for-mac` (`App.tsx`, `shared/seo.ts`, `Mac.tsx`, `SiteChrome.tsx`) | Google Ads, Meta, payment processors, and app reviewers may restrict "anti-detect" landing pages regardless of disclaimers. |
| **Blueprint / crowd-preset counts on site** | `PRODUCT_FACTS.blueprints: 48`, `crowdPresets: 30` (`website/shared/productFacts.ts`) | Brings marketing copy closer to detection-evasion classification. |
| **Local `attack_chain.py` / `cookies.txt`** | **Remediated locally (`U-08`)**: all `refs/cline/*` pruned and garbage-collected (`0` commits reachable). | Rotate any sessions that ever appeared in historical local `cookies.txt`. |

---

## 6. Remaining owner actions (next up)

1. **`F-01` + `U-01` (GitHub account & repo settings):** Clear the GitHub Actions billing lock so `ci.yml`, `website.yml`, `release.yml`, `hollow-node-image.yml`, and Dependabot PRs `#20`–`#30` run; enable secret scanning, push protection, and `main` branch protection.
2. **`IN-1` (macOS notarization):** Store the `notarytool` profile (`xcrun notarytool store-credentials hollow-notary --apple-id <id> --team-id 7VK9QP75H3`) or pass `APPLE_API_KEY_ISSUER` with the existing `~/.appstoreconnect/private_keys/*.p8` key, run `apps/HollowApp/Scripts/notarize.sh`, upload the stapled `Hollow-macOS.dmg` to R2, and remove `GATEKEEPER_STEPS`.
3. **`IN-2` (Ad conversion secrets):** Populate `HOLLOW_GA4_MEASUREMENT_ID`, `HOLLOW_GA4_API_SECRET`, `HOLLOW_META_PIXEL_ID`, and `HOLLOW_META_CAPI_ACCESS_TOKEN` on `hollow-website` when ready to turn on deduplicated server-side conversion measurement.
4. **`U-07` (Unmerged branches) & `§5` (Positioning):** Decide which of the 9 remaining unmerged feature branches to PR, archive, or drop, and review the §5 platform/payment/ad-policy items.
