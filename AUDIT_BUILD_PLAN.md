# Hollow — Audit & Build Plan (Fix / Update / Enhance)

- **Audited:** 2026-12-06 00:16 AEDT, `main` @ `88cf1ac5` (fast-forwarded from `463898fb`; PR #8 conversion events merged 2026-12-06 00:11 AEDT). Working tree clean.
- **Where:** Greg's Mac, `/Users/adminuser/hollow`. Raw logs: `/tmp/hollow-audit/*.log` (not in the repo).
- **Rules used:** every item cites a file:line, a command, or a test result. No invented metrics. Lighthouse figures are a single mobile run against the live site and are labelled as such.
- **Not committed or pushed.** This file is local only until Greg says otherwise.
- **⚠ Repo state changed during the audit, and not by me.** At 2026-12-06 00:18 AEDT another process on this Mac merged PRs #9, #10 and #11 into local `main` (`455b1309`, `acbaca48`, `50db0669`; local `main` is 7 commits ahead of `origin/main`, **not pushed**; on GitHub the PRs still show OPEN). It then started `git merge origin/cursor/buyer-path-and-product-gaps-d2f1` (PR #7), which stopped with **15 conflicted files** (`UU`: `AppModel.swift`, `LicenseLoginView.swift`, `PreferencesView.swift`, `website/worker/billing.ts`, `shared/seo.ts`, `Home.tsx`, `Mac.tsx` and others). I didn't touch that merge. The test results in §0 are from the clean tree at `463898fb`/`88cf1ac5`, before it started. Where an item reads differently at `50db0669`, it's noted.

---

## 0. Check results (what was run, what failed)

| Check | Command | Result |
|---|---|---|
| Rust format | `cargo fmt --all -- --check` | **FAIL**: 8 hunks in 3 files: `crates/api/src/fingerprint.rs:2138`, `crates/gateway/src/overrides.rs:666,826,1373,1815,1839,2703`, `crates/validator/src/lib.rs:2102` |
| Rust lint | `cargo clippy --workspace --all-targets -- -D warnings` | PASS |
| Rust tests | `cargo test --workspace` | PASS: 1,049 passed, 0 failed, 63 ignored (38 test binaries) |
| Parity gate | `./scripts/parity-gate.sh --offline` | PASS: golden_parity 4/4, hollow_parity 2/2, leak_audit 4/4, C++20 fork 1/1 and golden vectors byte-identical. Step 5 (online Gitiles patch check) skipped by `--offline` |
| HollowApp | `cd apps/HollowApp && swift test` | PASS: 136 tests in 13 suites (swift-testing); 0 XCTest |
| HollowKit | `cd packages/HollowKit && swift test` | PASS: 8 XCTest |
| HollowiOS | `xcodebuild test -scheme Hollow -only-testing:HollowTests` (iPhone 17 Pro sim, `CODE_SIGNING_ALLOWED=NO`) | PASS: 12 passed, 0 failed. Swift 6 warnings at 5 sites (see F-12) |
| Windows core | `dotnet run --project apps/HollowWindows/tests/Hollow.Core.Tests` (.NET 10.0.401 on macOS) | PASS: 19 passed, 0 failed |
| Windows client | `apps/HollowWindows/scripts/build-windows.sh` | PASS: `Hollow-Windows-x64-Portable.zip` 61 MB. **No Rust `.exe`s** (they need the Windows `-IncludeRustBinaries` path) |
| Website types | `pnpm run check` | PASS (at `463898fb` and at `88cf1ac5`) |
| Website tests | `pnpm run test` | PASS: 85/85 (12 files) at `463898fb`; 93/93 (13 files) at `88cf1ac5` |
| Website format | `npx prettier --check .` | PASS |
| Website build | `pnpm run build:static` | PASS: JS 456.29 kB (137.34 kB gzip), CSS 152.73 kB (26.24 kB gzip), `dist/public` 10 MB |
| Design tokens | `node design/generate.mjs --check` | PASS ("design tokens up to date") |
| Rust advisories | `cargo audit` on `Cargo.lock` (run on the bot box because `cargo-audit` isn't installed on the Mac) | 0 vulnerabilities. 2 "unmaintained" warnings: `chrono` 0.4.45 (RUSTSEC-2026-0543), `chrono-tz` 0.10.4 (RUSTSEC-2026-0555) |
| Website advisories | `pnpm audit` / `pnpm audit --prod` | All deps: **89** (4 critical, 44 high, 37 moderate, 4 low). Prod only: **6** (1 high, 3 moderate, 2 low) |
| Lighthouse 12 (mobile, live) | `npx lighthouse https://hollowbrowser.com/` and `/pricing` | Home: Perf 68, A11y 100, Best practices 75, SEO 100, LCP 7.1 s. Pricing: 94 / 100 / 75 / 100, LCP 2.5 s |
| GitHub CI | `gh run list` + check-run annotations | **No job has run.** Annotation: "The job was not started because your account is locked due to a billing issue." (e.g. runs 47520952818 and 47520952751 on `main`) |

**Not run, and why:**
- Docker build: the Docker daemon isn't running on the Mac (`docker info` can't reach `~/.docker/run/docker.sock`). I didn't start Docker Desktop.
- Real-browser e2e tier (`just e2e`): not run. The last recorded run is `e2e-live-run.log` from 2026-09-30, all passing.
- Parity gate step 5 (online Chromium patch check): skipped by `--offline`.
- Windows Rust binaries: they need a Windows runner, and CI is locked.
- GHCR image check: the `gh` token lacks `read:packages`.
- Stripe dashboard (webhook endpoint event list, live mode): no access from here.
- Notarization: no `notarytool` profile is stored (`xcrun notarytool history --keychain-profile hollow-notary` → "No Keychain password item found").

---

## 1. In progress (week-one fixes, not new work)

| ID | Item | Status / evidence | Remaining acceptance |
|---|---|---|---|
| **IN-1** | Notarize + staple `Hollow-macOS.dmg`, upload to R2, remove the Gatekeeper copy (`GATEKEEPER_STEPS` in `Home.tsx`, `Mac.tsx`, `productPages.ts`) | **Blocked on Greg** storing the notary profile. The Developer ID cert is valid (`security find-identity`: "Developer ID Application: Gregory Thompson (7VK9QP75H3)"). Live DMG checked: `spctl` → "rejected, source=Unnotarized Developer ID", `stapler validate` → no ticket. `/download` still says "Open Anyway". | `spctl -a -t exec -vv` → accepted, "Notarized Developer ID". `stapler validate` OK on app and DMG. R2 object replaced. No "Open Anyway" left on the live site. |
| **IN-2** | Purchase / StartTrial conversion events | **Merged** as PR #8 (`88cf1ac5`). **Not deployed:** the last Worker deploy was 2026-12-05 23:49 AEDT, before the merge. **Not configured:** Worker secrets are only `STRIPE_SECRET_KEY` and `STRIPE_WEBHOOK_SECRET`, and `wrangler.jsonc` vars have no `HOLLOW_GA4_MEASUREMENT_ID`, `HOLLOW_GA4_API_SECRET`, `HOLLOW_META_PIXEL_ID` or `HOLLOW_META_CAPI_ACCESS_TOKEN` (names read by `worker/conversions.ts:10-19`). | Set the 4 values, then `pnpm cf:deploy`. One test purchase shows one deduplicated Purchase in GA4 and in Meta Events Manager. **Fix F-03 first** (the session id is used as the event id). |
| **IN-3** | PreferencesView licence check via LicenseManager | PR #9: merged locally in `455b1309` (not pushed). The bug is still on main: `PreferencesView.swift:409` (`hasPrefix("hlw_lic_")`), `:416` (`hollow.dev/api/license/verify`). | PR #9 pushed. **Not covered by PR #9:** at `50db0669`, `PreferencesView.swift:493` still defaults to `https://hollow.dev/api/releases/latest`. See F-07. |
| **IN-4** | `/orders` billing-portal lookup + `invoice.paid` / `invoice.payment_failed` / `charge.refunded` webhooks | PR #10: merged locally in `acbaca48` (not pushed). It adds `handleRequestPortalLink` with per-IP and per-email limits (`billing.ts:1757-1855` at `50db0669`). Main already routes these events (`worker/billing.ts:1323-1334`). The gap is subscription refunds: `setOneTimeLicenceStatus` matches on `stripe_payment_intent_id` (`billing.ts:1030-1036`), which subscription checkouts don't store (`billing.ts:684`), so a full refund on a subscription is ignored. PR #10's README says it matches by customer instead. | PR #10 merged. The Stripe live webhook endpoint includes `invoice.paid`, `invoice.payment_failed`, `charge.refunded`, `charge.dispute.*` and `customer.subscription.*` (check in the Stripe dashboard). |
| **IN-5** | Lead capture (D1 `leads`, `POST /api/leads`, forms, mobile CTA) | PR #11: merged locally in `50db0669` (not pushed). It has its own `consumeLeadRateLimit` (`worker/leads.ts:40`). (adds `migrations/0002_leads.sql`, `worker/leads.ts`). Live D1 has no `leads` table: its tables are `access_keys`, `billing_subscriptions`, `processed_stripe_events`, `trials`, and applied migrations are 0000 and 0001 only. TODOs it closes: `client/src/components/EarlyAccessForm.tsx:6`, `client/src/pages/Home.tsx:2137`. | PR #11 merged. `wrangler d1 migrations apply hollow-billing --remote` applies 0002. A test sign-up appears in `leads`. Rate limiting per F-05. |

---

## 2. Fix

| ID | P | Effort | Finding & evidence | Files | Acceptance criteria | Depends |
|---|---|---|---|---|---|---|
| **F-01** | **P0** | S (≤0.5 d, Greg) | **CI hasn't run at all.** Every Actions job ends in 2–4 s with "account is locked due to a billing issue". One job also reports "The configuration 'macos-14-arm64-us-default' is not supported". `windows-release.yml` has never produced an artifact. | GitHub account billing; `.github/workflows/*.yml` | `ci`, `website` and `windows-release` start and go green on `main`. | — |
| **F-02** | **P0** | S (0.1 d) | `cargo fmt --check` fails: 8 hunks in `crates/api/src/fingerprint.rs`, `crates/gateway/src/overrides.rs` and `crates/validator/src/lib.rs` (see §0). CI will go red on this once it runs. | those 3 files | `cargo fmt --all -- --check` exits 0. | — |
| **F-03** | **P1** | M (1–1.5 d) | **The Stripe checkout session id works as a bearer credential and is now shared with third parties.** `/api/billing/portal` opens the customer portal from `sessionId` alone (`worker/billing.ts:1552-1641`). `/api/billing/checkout-status` returns the plaintext Access Key during the 30-minute reveal window (`billing.ts:~1407-1446`). `resend-email` takes it too (`:1457`). Meanwhile the Meta Pixel `PageView` fires on every page, including `/orders?session_id=…` (`client/index.html:150-151`), and PR #8 sends the session id as GA4 `transaction_id`/`event_id` and Meta `event_id`/`order_id` (`worker/conversions.ts:157-158,194,203`). | `worker/conversions.ts`, `client/src/lib/conversion-events.ts`, `client/src/pages/Orders.tsx`, `worker/billing.ts`, `client/index.html` | Event ids are a one-way hash of the session id (dedup still works because browser and server use the same hash). `/orders` strips `session_id` from the URL (`history.replaceState`) before any pixel fires. The portal needs a second factor (billing email link per IN-4, or a short-lived signed token). Tests cover all three. | IN-2, IN-4 |
| **F-04** | P1 | M (0.5–1 d) | **Website dependency advisories.** The only prod **high** is `dompurify` via `streamdown › mermaid`, and `streamdown` isn't imported anywhere in `client/src`, `worker` or `shared`. Dev toolchain criticals: `vitest <3.2.6`, `tinypool`, `tar` (via `@tailwindcss/oxide`); highs include `rollup`, `vite`, `postcss`, `picomatch`. The `pnpm` 10.18.0 devDependency/`packageManager` pin has multiple highs (fixed ≥10.34.5). | `website/package.json`, `pnpm-lock.yaml` | Remove `streamdown`. Upgrade vitest, vite, tailwind and postcss, and bump pnpm. `pnpm audit --prod` → 0 high/critical. `pnpm audit` → 0 critical. tsc, vitest and build stay green. | — |
| **F-05** | P1 | M (1 d) | **No rate limiting on public billing endpoints.** `rg -i "rate.?limit"` in `website/worker/` finds nothing. Unthrottled at `88cf1ac5`: `/api/license/verify` (`billing.ts:1644`), `/api/trial/start` (`:1779`), `/api/billing/resend-email` (`:1457`, which sends email), `/api/billing/portal` (`:1552`). At local `50db0669`, PRs #10/#11 throttle only the new email portal-link route and `/api/leads`. `handleVerifyLicense` (`:1918`), `handleTrialStart` (`:2053`), `handleResendKeyEmail` (`:1551`) and the session-id `handleCreatePortal` (`:1646`) are still unthrottled. | `worker/billing.ts`, `worker/index.ts` (reuse the D1 limiter pattern from PR #10/#11, or a Workers rate-limit binding / WAF rule) | Each listed route returns 429 beyond a set per-IP budget. Tests cover the limiter. | IN-4, IN-5 |
| **F-06** | P1 | M (1–2 d) | **Home page is slow on mobile** (single Lighthouse mobile run, live): Perf 68, LCP 7.1 s. The LCP element is `section.hero > div.hero-backdrop` (CSS background image). Lighthouse also flags render-blocking resources (est. 500 ms) and unused JS (est. 333 KiB). The build is a single 456 kB JS chunk. | `client/src/pages/Home.tsx`, `client/src/index.css`, `vite.config.ts` | Hero uses a preloaded `<img fetchpriority="high">` or a smaller asset. Below-the-fold routes and components are split. Re-run Lighthouse mobile on `/`: LCP < 2.5 s, no regression in A11y/SEO (currently 100/100). | — |
| **F-07** | P1 | S (0.25 d) | **The in-app update check is dead.** `PreferencesView.swift:464` defaults to `https://hollow.dev/api/releases/latest`, which isn't Hollow's domain. The working endpoint is `https://hollowbrowser.com/api/releases/latest` (HTTP 200, `version` "0.1.0"). | `apps/HollowApp/Sources/HollowApp/PreferencesView.swift` | Default URL is hollowbrowser.com. A Swift test asserts no `hollow.dev` in Sources. | IN-3 (not covered by PR #9: still at `:493` in `50db0669`) |
| **F-08** | P2 | S (0.25 d) | **CSP blocks Google Ads regional remarketing.** Lighthouse console error: image from `https://www.google.com.au/pagead/1p-user-list/…` refused. The CSP `img-src` lists only `www.google.com` (`dist/public/_headers:9`, `CSP_POLICY` in `worker/index.ts:157-158`). This is also one of the reasons for Best practices 75. | `worker/index.ts`, `client/public/_headers` | No CSP console errors on `/` in Lighthouse. The tag is either allowed for the needed `google.*` hosts or remarketing is turned off deliberately. | — |
| **F-09** | P2 | S (0.25 d) | **~4.8 MB of unreferenced images ship in `dist`.** None of these are referenced in `client/`, `shared/` or `worker/`: `hollow-promo-hero_112be22d.png` (3.83 MB), `Hollow-workspace-dark-preview_3d1ba8fb.png` (354 kB), `Hollow-create-profile-preview_695a5980.png`, `hollow-icon-master_e4d60f04.png`, `screen-identities_719bb054.png`, `screen-identities-light.webp`, `screen-agents-hub.webp`, `screen-create-profile-light.webp`. | `website/client/public/manus-storage/` | Files removed. Build still passes. `dist/public` shrinks accordingly. | — |
| **F-10** | P2 | S (0.25 d) | **Webhook idempotency isn't atomic.** `processed_stripe_events` is checked at `billing.ts:1302-1309` but only written after the handlers run (`:1339-1345`), so two concurrent deliveries can both run. Handlers mostly upsert (`ON CONFLICT` at `:738`, `INSERT OR IGNORE` at `:793`), which limits the damage. | `worker/billing.ts` | Claim the event first (`INSERT … ON CONFLICT DO NOTHING`, proceed only when a row was inserted), and release it if the handler fails. A test fires the same event twice concurrently and gets one side effect. | IN-4 (same file, so merge PR #10 first) |
| **F-11** | P2 | S (0.5 d) | **Stale numbers in docs.** `docs/CUSTOMER-GUIDE.md:175,258` say 70 MCP tools, but the code has 76 (`#[tool` count in `crates/api/src/mcp/mod.rs` = 76; `PRODUCT_FACTS.mcpTools` = 76). `docs/superpowers/plans/2026-12-05-hollow-marketing-plan.md:53` says 70 tools, and `:204,272,281` say 44 checks against `validatorChecks: 53`. `docs/superpowers/plans/2026-12-04-hollow-contradiction-remedy-plan.md:237` says 2-day trial. | those docs | Same numbers as `website/shared/productFacts.ts`. Optionally extend `server/productFacts.test.ts` to scan `docs/*.md`. | — |
| **F-12** | P2 | S (0.25 d) | **iOS has Swift 6 errors waiting.** "'nonisolated' is not supported on properties with property wrappers; this is an error in the Swift 6 language mode" at `apps/HollowiOS/Hollow/AgentIntents.swift:112,113`, `Hollow/AgentActivity.swift:286`, `StatusWidget/AgentActivityShared.swift:49,64`. | those files | iOS build has 0 of these warnings and HollowTests still pass. | — |
| **F-13** | P2 | S (0.1 d) | **No LICENSE file** while `Cargo.toml` (`license = "MIT"`) and `website/package.json` (`"license": "MIT"`) declare MIT, and the repo is public (`gh api repos/flak3dd/hollow` → `visibility: public`). | `/LICENSE` or the license fields | Greg picks the licence. A LICENSE file matches the declared fields. | Greg decision |
| **F-14** | P2 | S (0.1 d) | **`wrangler` isn't a dependency.** `cf:deploy` calls `wrangler`, which isn't in `website/package.json`. The Mac uses a global `/opt/homebrew/bin/wrangler` 4.105.0, and `npx wrangler` failed with ENOTEMPTY. | `website/package.json` | `wrangler` pinned in devDependencies. `pnpm cf:dry-run` works from a clean clone. | F-04 |

---

## 3. Update

| ID | P | Effort | Finding & evidence | Files | Acceptance criteria | Depends |
|---|---|---|---|---|---|---|
| **U-01** | **P0** | S (≤0.5 d, Greg) | **The public repo has no guardrails.** `security_and_analysis`: Dependabot security updates, secret scanning, push protection and validity checks are all `disabled`. `main` isn't protected ("Branch not protected"). There's no `.github/dependabot.yml`. Tracked files are clean for live-key patterns: the only hits are test fixtures (`AKIA…EXAMPLE` in `crates/api/src/cloud_sync.rs:2267,2274`, `hlw_tok_` in `crates/api/src/node.rs:1249`, `apps/HollowWindows/tests/Hollow.Core.Tests/Program.cs:241`). | GitHub repo settings, `.github/dependabot.yml` | Secret scanning and push protection on. Dependabot for cargo, npm (website), github-actions, nuget. `main` requires PR plus green `ci`/`website`. | F-01 |
| **U-02** | P1 | M (1 d) | **CI doesn't cover HollowKit, iOS or the parity gate.** `ci.yml` runs only `apps/HollowApp` `swift test`. HollowKit's 8 tests, iOS HollowTests' 12 tests and `scripts/parity-gate.sh` aren't wired in. The e2e tier is `workflow_dispatch` only, with its last local log from 2026-09-30. | `.github/workflows/ci.yml` | New jobs: `packages/HollowKit swift test`, `xcodebuild test` for HollowiOS on a simulator, and `parity-gate.sh --offline`. All green. | F-01 |
| **U-03** | P1 | M (1–2 d) | **Releases have no versioning.** Everything is 0.1.0 (`CFBundleShortVersionString` in the live DMG = 0.1.0; `/api/releases/latest` → `version 0.1.0`, `publishedAt 2026-11-29T08:24:05Z` = 19:24 AEDT). The live DMG (31,449,858 bytes) differs from the local `build/dist` DMG (31,735,004 bytes, 4 Dec). The repo has no tags or releases. | `apps/HollowApp/Resources/Info.plist` (or `bundle.sh`), `Cargo.toml` version, `worker/index.ts` releases route | A tag `vX.Y.Z` drives the app version, the DMG name and `/api/releases/latest`. The release notes match the shipped build. | IN-1 |
| **U-04** | P1 | M (1–2 d) | **Windows readiness.** The WPF client cross-builds and its 19 core tests pass (§0), but `hollow-api.exe`, `hollow-mcp.exe` and `hollow.exe` have only ever been built in the Windows workflow, which has never run (F-01). No Authenticode signing: no `signtool` in `apps/HollowWindows/scripts` or `.github/workflows`. The site lists Windows as a source-built developer preview (`shared/productPages.ts:266`). | `.github/workflows/windows-release.yml`, `apps/HollowWindows/scripts/build-windows.ps1` | `windows-release` produces `Hollow-Windows-x64-Portable.zip` with the Rust binaries. A smoke test launches `hollow-api.exe` on the runner. The signing decision is recorded. | F-01 |
| **U-05** | P2 | M (1 d) | **Docker / hollow-node.** There are two diverging Dockerfiles. Root `Dockerfile` (last change `1878b81f`, 2026-12-03) vs `deploy/docker/Dockerfile` (`759c47ac`, 2026-12-03); the latter documents a multi-arch `buildx … ghcr.io/<you>/hollow-node --push`. No workflow builds or pushes an image (`rg ghcr .github/workflows` → none). `ENV CHROME_BIN` in the root Dockerfile is read by no crate; `crates/profile/src/engine.rs:115-116` probes `/usr/bin/chromium` directly. The build wasn't verified because the Docker daemon is down. | `Dockerfile`, `deploy/docker/Dockerfile`, `docker-compose.yml`, new workflow | One Dockerfile. `docker compose up -d` plus `hollow-node status --json` is healthy locally. The CHROME_BIN line is removed or wired up. | F-01 |
| **U-06** | P2 | S (0.5 d) | **Website legacy stack.** A second Stripe webhook implementation, `server/stripeWebhook.ts` (Express + MySQL/drizzle, its own `processedStripeEvents` table in `drizzle/0001_outstanding_wolf_cub.sql`), isn't used by the deployed Worker (`wrangler.jsonc` `main: worker/index.ts`; the worker doesn't import `server/`). `express`, `mysql2`, `axios` and `@aws-sdk/client-s3` aren't imported in `client/src`, `worker` or `shared`. `manus-webdev.json`, `vite.config.ts.bak` and the `/manus-storage/` path naming are leftovers. | `website/server/**`, `website/drizzle/**`, `website/package.json` | Legacy server removed or clearly marked dev-only. Unused deps dropped. Tests and build still green. One webhook implementation. | F-04 |
| **U-07** | P2 | S (0.5 d, Greg confirms deletes) | **Branch sprawl.** `origin` has 24 branches besides `main`. Fully merged (ahead = 0): `atlas/aggregate-trust-integration` (behind 25), `cursor/crawlable-marketing-site-167b`, `cursor/gtm-macos-download-908d`, `cursor/mac-landing-seo-55c7`, `langchain`, `meta-pixel`, `unification/release-1.0`, `ux-redesign-phase2`, `website-release`. Unmerged work worth a decision: `release-1.0-prep` (+65), `ux-followups` (+43), `stress-suite` (+22), `marketing-quick-wins` (+11), `card-autofill` (+10), `agent-workflow` (+7). Also 257 local `refs/cline/checkpoints/*`, a second worktree at `/Users/adminuser/hollow-mnt-20261205-dc7ea7`, and a `fork` remote (`betgroupglobal/hollow-mnt-20261205-dc7ea7`, private). | git refs only | Merged branches deleted. Each unmerged branch merged, PR'd or archived. Cline refs pruned (see U-08). | Greg |
| **U-08** | P2 | S (0.25 d, Greg confirms) | **Sensitive files in local-only history.** `cookies.txt` and `attack_chain.py` (and a `__pycache__/attack_chain.*.pyc`) were committed in ~90 Cline checkpoint commits (e.g. `36d59567`, 2026-11-09), reachable only from local `refs/cline/checkpoints/*`. Not on origin: `git ls-remote origin` shows only `HEAD`, `refs/heads/*` and `refs/pull/*`. Both files are gitignored (`.gitignore:45,48`) and absent from the working tree. Contents weren't opened. | local `.git` | `git for-each-ref refs/cline` deleted, then `git gc --prune=now`. `git log --all -- cookies.txt` returns nothing. Any cookies that were in the file are treated as exposed locally and their sessions rotated. | Greg |
| **U-09** | P2 | S (0.25 d) | **Repo weight.** Blobs reachable from `origin/main` total 148 MB, about 66.6 MB of it media (`.mp4/.png/.webp/.zip/.gif`). The largest are `website/client/public/manus-storage/Gemini_Generated_Image_….png` (3.9 MB, since deleted from the tree but still in history), `hollow-promo-hero_112be22d.png` (3.8 MB) and `docs/marketing/social/reels/*.mp4` (~2 MB each). | git history, `.gitattributes` | Greg decides: leave it, use Git LFS for media from now on, or rewrite history (force-push, so it needs explicit approval). | Greg |
| **U-10** | P2 | S (0.25 d) | **Rust deps.** `chrono` and `chrono-tz` are flagged unmaintained (RUSTSEC-2026-0543/0555, no fixed version). `vendor/` (untracked, gitignored) holds `rusqlite-0.32.1` while the workspace pins `rusqlite = "0.41"` (`Cargo.toml`), so it's a stale local vendor dir. | `Cargo.toml`, local `vendor/` | Decide on `time`/`jiff` replacement or accept with `audit.toml` ignore plus a reason. Delete or refresh the local `vendor/`. | — |

---

## 4. Enhance

| ID | P | Effort | Proposal & evidence | Files | Acceptance criteria | Depends |
|---|---|---|---|---|---|---|
| **E-01** | P1 | M (1 d) | **CI notarization with the App Store Connect API key.** `notarize.sh` only accepts `APPLE_NOTARY_PROFILE` or Apple ID + app-specific password (`Scripts/notarize.sh:30-35`). `notarytool` also accepts `--key/--key-id/--issuer`, and two `.p8` keys exist under `~/.appstoreconnect/private_keys` (mode 0600; the directory itself is 0755). | `apps/HollowApp/Scripts/notarize.sh`, new release workflow | The script accepts `APPLE_API_KEY_PATH`/`APPLE_API_KEY_ID`/`APPLE_API_ISSUER`. A CI job notarizes from GitHub secrets. Keys are never echoed. | IN-1, F-01 |
| **E-02** | P1 | L (3–5 d) | **Real in-app updates.** Today the app has no updater (no Sparkle or `AppUpdater` in `apps/HollowApp/Sources`), only a manual check pointed at a dead host (F-07). | HollowApp, `worker/index.ts` releases route | Signed update feed (Sparkle EdDSA or equivalent) served from R2. An old build updates to a new notarized build end to end. | IN-1, U-03 |
| **E-03** | P2 | L (2–4 d) | **Intel / universal macOS build.** The app is arm64-only: `lipo -info` → "arm64" for `apps/HollowApp/build/Hollow.app`, `/Applications/Hollow.app` and the live DMG. `bundle.sh:29,34,46` build the host arch only. `LSMinimumSystemVersion` is 14.0. | `apps/HollowApp/Scripts/bundle.sh` | `lipo -info` lists `x86_64 arm64` for `Hollow` and the bundled `hollow-api`/`hollow-mcp`/`hollow-node`. Smoke-tested on Intel or Rosetta-off. Site copy updated only after that. | IN-1 |
| **E-04** | P2 | M (1 d) | **Website quality gates in CI.** Lighthouse CI (or axe) on `/`, `/pricing`, `/download`, with budgets based on today's run (§0). Fail on a11y < 100 or SEO < 100. Perf becomes a budget after F-06. | `.github/workflows/website.yml` | The job runs on PRs and posts scores. | F-01, F-06 |
| **E-05** | P2 | M (1–2 d) | **Publish a hollow-node image** to GHCR as multi-arch (the approach is already sketched in `deploy/docker/Dockerfile` header). | new workflow | `docker pull ghcr.io/flak3dd/hollow-node:<tag>` works for amd64 and arm64. README updated. | U-05 |
| **E-06** | P2 | L (3–5 d) | **iOS distribution path.** `DEVELOPMENT_TEAM = ""` in `Hollow.xcodeproj/project.pbxproj:402,466,495,535`. The README says there's no App Store/TestFlight path. | Xcode project | Greg decides on TestFlight. If yes, set the team, then an archive and upload. | Greg |
| **E-07** | P2 | M (2 d) | **Windows installer and signing.** MSIX or a signed installer instead of the portable zip. | `apps/HollowWindows/scripts` | Signed installer artifact from CI. SmartScreen behaviour documented. | U-04 |

---

## 5. Platform & legal risk — Greg to decide

These aren't plan items. I'm not recommending building, extending or marketing any of them. Each describes exposure only.

| Topic | Evidence | Exposure |
|---|---|---|
| **Card-layer gates G8–G10** (billing–egress geo alignment, attempt velocity/cooldown, "human cadence") | `crates/store/src/card_layer.rs:1-3` (module doc names G8/G9/G10), `:16` (`MIN_HUMAN_CADENCE_MS = 1_500`), `:94` `effective_failed_attempts_for_g9`, `:105` `evaluate_g10_cadence`. Landed on public `main` in `0e46e4f1` (2026-12-05 23:29 AEDT). Related unmerged branch: `card-autofill` (+10, "e2e: card fill into cross-origin provider frames"). | Tooling that paces card attempts or matches billing geography to make automated payments look human can be read as card-testing or fraud facilitation. That's a risk under Stripe's restricted-business and acceptable-use terms (Stripe is Hollow's own payment processor), Apple's Developer Program terms and notarization, and Google Ads and Meta advertising policies on enabling dishonest behaviour. It also sits in a public repo. |
| **WAF cookie purge** | `crates/api/src/cookies.rs:293` `purge_waf_tokens`, `:606` `purge_stale_waf_on_route_rotation`, `crates/api/src/cloud_sync.rs:47` `is_stale_waf_cookie_name`. Advertised in `apps/HollowWindows/README.md` ("WAF Cookie Purge"). | Clearing bot-management tokens when the route rotates can read as circumventing site security controls. Same Stripe, Apple, Google Ads and Meta exposure, plus site-ToS risk for users. |
| **"Anti-detect" positioning** | Route `/antidetect-browser-for-mac` (`client/src/App.tsx:22`), title "Anti-detect browser for Mac \| Hollow" (`shared/seo.ts:279`), H1 (`shared/seo.ts:285`, `client/src/pages/Mac.tsx:57-59`), nav links (`client/src/components/SiteChrome.tsx:66,83`). The page does carry no-guarantee disclaimers (`Mac.tsx:266,417,428`). | Ad platforms (Google Ads, Meta) may restrict ads or landing pages built around "anti-detect" terms. Payment and app-review exposure as above. Disclaimers don't change how the category is classified. |
| **Fingerprint blueprints / crowd-blending presets** quoted on the site | `PRODUCT_FACTS.blueprints: 48`, `crowdPresets: 30` (`website/shared/productFacts.ts`). | Marketing these counts brings the product closer to the detection-evasion category for ad and payment reviewers. |
| **Local `attack_chain.py` / `cookies.txt`** | See U-08 (local refs only, not pushed). | If pushed, a public repo would expose them. Keep them off origin. |

---

## 6. Phased order

**Phase 0: unblock (today, mostly Greg)**
0. Resolve or abort the in-progress local merge of PR #7 (15 conflicted files), and push or reset the 7 local-only merge commits. Whoever started it should finish it. Nothing else should land on `main` until the tree is clean.
1. F-01: clear the GitHub billing lock so CI runs.
2. IN-1: Greg stores the notary profile (`xcrun notarytool store-credentials hollow-notary --apple-id <id> --team-id 7VK9QP75H3`). Then notarize, staple, upload, and remove the Gatekeeper copy.
3. U-01: turn on secret scanning, push protection and Dependabot. Protect `main`.

**Phase 1: make main green and ship week one (days 1–3)**
4. F-02: `cargo fmt`.
5. F-03: hash event ids, strip `session_id`, harden the portal. This must land **before** IN-2 is deployed with real secrets.
6. Push IN-3 (PR #9) and do F-07. Push IN-4 (PR #10), then F-10. Push IN-5 (PR #11), then apply the D1 migrations. At `50db0669` there are **two files numbered 0002**: `0002_billing_portal_rate_limits.sql` and `0002_leads.sql`. Wrangler applies both because their names differ, but renumber one to `0003` so the order is explicit.
7. IN-2: set the GA4/Meta secrets, deploy, test one purchase.
8. F-05: rate limits (with IN-5 live).

**Phase 2: hygiene and security (days 3–6)**
9. F-04 and F-14: website deps and pinned wrangler.
10. U-02: CI for HollowKit, iOS and the parity gate.
11. F-08, F-09, F-11, F-12, F-13.
12. U-07 and U-08: branches and Cline refs (Greg confirms the deletes).

**Phase 3: release pipeline (week 2)**
13. U-03 versioning, then E-01 CI notarization, then E-02 updater.
14. F-06 home-page performance, then E-04 Lighthouse gate.
15. U-04 Windows CI artifact, U-05 one Dockerfile, U-06 legacy website stack.

**Phase 4: reach (week 3+)**
16. E-03 universal build, E-05 GHCR image, E-07 Windows installer, E-06 TestFlight (Greg decision).
17. U-09 repo weight and U-10 Rust deps.

The §5 risk items are outside this order until Greg decides.
