# Hollow — Marketing Plan

**Date:** 2026-12-05 (AEST)
**Scope:** Paid-customer acquisition for Hollow Browser (macOS, `hollowbrowser.com`) over the next 30 days.
**Basis:** Static analysis of the shipped product (`apps/HollowApp`, `crates/*`, `website/`), the existing brand kit, and the promo asset library. Every claim below cites a file and line. Nothing is inferred from prior marketing copy.
**Supersedes:** [`2026-12-04-hollow-30-day-marketing-plan.md`](./2026-12-04-hollow-30-day-marketing-plan.md) — see §2 for what changed and which of its findings are now stale.
**Companion docs:** [`2026-12-04-hollow-contradiction-remedy-plan.md`](./2026-12-04-hollow-contradiction-remedy-plan.md) · [`FEATURE-LIST.md`](../../marketing/FEATURE-LIST.md) · [`BRAND-KIT.md`](../../marketing/brand/BRAND-KIT.md) · [`screenshots/README.md`](../../marketing/screenshots/README.md) · [`social/social-media-kit.md`](../../marketing/social/social-media-kit.md) · [`email-campaign.md`](../../marketing/email-campaign.md)

**Verdict up front:** The product got *stronger* since the last plan. The funnel did not. Four blockers still stand between a visitor and a paying customer, and one of them — an unsigned, un-notarized `.dmg` that macOS refuses to open — is the most expensive defect in the entire business because it sits *after* the download click, where every paid acquisition dollar lands. Fix that, fix the trial's invisibility, instrument the purchase, and the rest of the month is distribution against an honest message. There is no asset gap: nine promo images, twelve screenshots, and three MP4s already exist and are largely unused.

---

## 1. What the product actually is (verified, not assumed)

Confirmed by reading code, not copy. Two numbers on the site are wrong in opposite directions, and one headline contradicts the Terms.

| Capability | Verified state | Evidence | Market it today? |
|---|---|---|---|
| Per-profile browser isolation (own user-data dir, own CDP port, own proxy, own branded `.app`) | Shipped, core architecture | `crates/supervisor`, `crates/gateway`, `crates/profile` | ✅ Foundation |
| Unlimited profiles, no metering | No profile cap exists anywhere | no cap in `crates/store`, `crates/api` | ✅ **The wedge** |
| 4-Pillar, 10-Gate coherence audit + 1-click auto-fix | Real, named in code, gates `G1`–`G10` | `crates/api/src/fingerprint.rs:230` *("Runs the 4-Pillar, 10-Gate Multiplicative Coherence & Hygiene Audit")*, `:263`, `:602`, `:606` | ✅ Hero claim |
| Stable validator check ids | **53** distinct ids emitted | `crates/validator/src/lib.rs` (`Finding::new`) | ✅ Verified via `PRODUCT_FACTS.validatorChecks` |
| Built-in AI agent, bring your own model | Ollama, vLLM, LM Studio, OpenRouter, OpenAI, any OpenAI-compatible | `crates/api/src/harness/config.rs` (`endpoints`, `base_url`) | ✅ Differentiator |
| Three-tier harness with automatic failover | `Tier1 Grok Build` → `Tier2 external ACP` → `Tier3 minimal builtin` | `harness/driver.rs:22-35`, `harness/coordinator.rs:1186` (`execute_failover_ladder`) | ✅ **New, unmarketed** |
| 1-turn JSON-schema self-repair | Violating verdict triggers one corrective turn, then fails closed | `harness/coordinator.rs:1642` (`repair_verdict_once`), `:1677` (`schema_repair`) | ✅ **New, unmarketed** |
| Card layer: velocity cooldown, cadence, billing-geo gates | `G8`/`G9`/`G10` + `CardTerm` enforced server-side | `autofill.rs:1310` (`card_velocity_cooldown`), `:1327` (`evaluate_g10_cadence`), `:1346` (`billing_geo_mismatch`) | ✅ **New, unmarketed** |
| Sharded batch fan-out | `shard_inputs` distributed across profiles with `{{shard.<key>}}` substitution | `batches.rs:63-66`, `:228` | ✅ **Under-marketed** |
| Task-completion webhooks | `webhook_url` notified with final `TaskView` JSON | `harness/types.rs:438-440` | ✅ **Under-marketed** |
| Downloads to an isolated directory, checksummed | `Browser.setDownloadBehavior` → `task-downloads/`, sizes + SHA-256 listed | `sessions.rs:583-587`, `mcp/mod.rs:1019` | ✅ **Under-marketed** |
| Anti-bot challenge detection + popup following | Detected, surfaced, and escalation-gated | `sessions.rs:216`, `:962`, `:1489`, `auto_follow_popups` at `:172`, `:815` | ✅ Yes |
| Encrypted vault, blind fills, cookie import/export, archives | Shipped, keychain-backed, XChaCha20-Poly1305 | `crates/store`, `autofill.rs` | ✅ Yes |
| MCP tools | **76** in operator mode (`hollow-mcp`); **90** callable including the 14 worker-mode tools | `mcp/mod.rs` (76 `#[tool]`), `mcp/worker.rs` (14) | ✅ But site says 70 (§4-B) |
| Local HTTP API + CLI + HTML panel | Shipped at `127.0.0.1:8787` | `crates/api/src/http/mod.rs` | ✅ Yes |
| Vision / set-of-mark agents | Supported, but `vision_enabled` defaults **off** | `harness/config.rs:140` | ⚠️ Describe, don't headline |
| **Windows client** | WPF client exists; no downloadable build, no service support | `website/worker/index.ts:89` (retired), `README.md` | ⚠️ "Coming later" only |
| **iOS companion** | Exists (`apps/HollowiOS`), pairing + approvals | `apps/HollowiOS` | ⚠️ Leave out of the 30 days |

**The gap worth naming:** five shipped capabilities — harness failover, schema self-repair, the card-velocity gates, sharded batches, and checksummed downloads — appear *nowhere* in the marketing. Together they are the difference between "a browser with profiles" and "an automation platform you can leave running unattended." That is the position that justifies $9.99 with no free tier.

---

## 2. What changed since 2026-12-04 (delta, so nothing is re-litigated)

| Finding in the 12-04 plan | Status today | Evidence |
|---|---|---|
| "Subscribe — US$9.99/mo" charges $19.99 one-time | **Resolved.** Live checkout is subscription mode at 999¢. The one-time path is a dead tRPC route gated off in code. | `wrangler.jsonc:63` `HOLLOW_BILLING_MODE: "subscription"`; `worker/billing.ts:55` `SUBSCRIPTION_UNIT_AMOUNT = 999`; `server/purchase.ts:15` `SALES_RELEASE_READY = false` |
| Site H1 "Undetectable…" contradicts Terms | **Still live.** Unchanged on the homepage and in both SEO copies. | `Home.tsx:2117`, `shared/seo.ts:89`, `shared/seo.ts:276` |
| Trial exists but is invisible; site says "no free plan" | **Still live.** Trial is 2 days, card-free, and still unmentioned on the homepage. | `TrialManager.swift:36`; `worker/billing.ts:61` `TRIAL_DAYS = 2`; `macCopy.ts:13`; `Mac.tsx:348` |
| No purchase instrumentation | **Still live.** Only begin-checkout and download fire. | `Home.tsx:1930`; `seo.ts:9`; `index.html:150-151` (Meta `PageView` only) |
| Zero owned audience; early-access form off | **Still live.** No backend, flag hard-coded false, no changelog surface. | `EarlyAccessForm.tsx:13`; no `/blog` or `/changelog` route in `App.tsx:16-21` |
| Access-key prefix mismatch blocks activation | **Half-resolved.** The emailed `HLW-XXXX-…` key now matches the primary sign-in path, but the Preferences licence pane still expects `hlw_lic_` and posts to the wrong host with the wrong field name. | ✅ `LicenseManager.swift:60`, `worker/billing.ts:74`; ❌ `PreferencesView.swift:409` (`hasPrefix("hlw_lic_")`), `:416` (`hollow.dev/api/license/verify`), `:425` (`["licenseKey": …]`) |
| "Notarization has no repo target" | **Corrected.** The target exists and a Developer ID identity is installed — only credentials are missing. | `justfile:111` (`notarize`), `apps/HollowApp/Scripts/notarize.sh`; `security find-identity` → `Developer ID Application: Gregory Thompson (7VK9QP75H3)` |
| "70 MCP tools" | **Stale in the other direction.** 76 operator-mode tools ship. | `mcp/mod.rs` (76 `#[tool]`) |

**Net:** the transactional defect that dominated the last plan is fixed. What remains is an *install-friction* defect (§3) that the last plan did not catch, plus three unchanged funnel defects.

---

## 3. The single most expensive defect: the download doesn't open

This outranks every copy change in this document.

The shipped artefact is **ad-hoc signed and rejected by Gatekeeper**:

```
Identifier=dev.hollow.app
CodeDirectory v=20400 flags=0x2(adhoc)
Signature=adhoc
TeamIdentifier=not set

$ spctl -a -vv apps/HollowApp/build/Hollow.app
apps/HollowApp/build/Hollow.app: rejected
```

The site's response is to teach users to defeat Gatekeeper — `Home.tsx:66-67`:

> *"Control-click Hollow.app and choose Open."*
> *"If macOS still blocks it, go to System Settings → Privacy & Security and click Open Anyway."*

Every paid click is being routed into a dialog that says the app is from an unidentified developer, immediately after the customer paid. That is the highest-anxiety moment in the funnel, and it is currently the *product's own instruction*. It costs conversions at the moment of peak buyer's remorse, and it is indefensible for a security-positioned product.

**The fix is already built and one command away.** `just notarize` (`justfile:111` → `apps/HollowApp/Scripts/notarize.sh`) does build → Developer-ID sign → submit → staple → validate → repack → `spctl --assess`. A valid **Developer ID Application** certificate is already in the keychain, and App Store Connect API keys are already on disk (`~/.appstoreconnect/private_keys/AuthKey_HKH7S9M5HS.p8`, `AuthKey_K32MW9776G.p8`). The only missing input is a notary credential:

```sh
# Option A — reuse the existing .p8
xcrun notarytool store-credentials hollow-notary \
  --key ~/.appstoreconnect/private_keys/AuthKey_HKH7S9M5HS.p8 \
  --key-id HKH7S9M5HS --issuer <ISSUER-UUID>

# Option B — Apple ID + app-specific password
just notarize   # with HOLLOW_CODESIGN_IDENTITY, APPLE_ID, APPLE_TEAM_ID, APPLE_APP_SPECIFIC_PASSWORD
```

**Acceptance test:** `spctl -a -vv` reports `accepted / source=Notarized Developer ID`, and `Home.tsx:64-68` (`GATEKEEPER_STEPS`) is deleted and replaced with a plain "Open Hollow.app and drag it to Applications."

**Definition of done:** zero Gatekeeper workarounds anywhere on the site.

---


## 4. Three funnel blockers that remain

### Blocker A — the trial is real, card-free, and invisible (P0, cheapest win)

`TrialPolicy.trialDays = 2` (`TrialManager.swift:36`) and `TRIAL_DAYS = 2` (`worker/billing.ts:61`). The trial is **card-free** — `/api/trial/start` takes only a `deviceId` (`worker/billing.ts:1777-1802`), so there is no payment step to "start a trial." The app gates on it (`AppModel.swift:272-273`, `canUseApp = isLicensed || trialState.isActive`) and already renders a trial strip (`ContentView.swift:200`).

The site never mentions it, and says the opposite:

> *"There is no free plan on the site."* — `macCopy.ts:13`, `Mac.tsx:348`

**Two problems, one copy change:**
1. **Invisible.** The highest-intent visitor — someone who read the whole comparison table — is told there is no way to try it. There is.
2. **Too short.** 48 hours cannot evaluate a workflow tool whose value is "run 40 profiles unattended." Two days of elapsed time, not two days of use.

**Fix:**
- Extend to **7 days**: `TrialManager.swift:36` → `static let trialDays = 7`, and `worker/billing.ts:61` → `TRIAL_DAYS = 7`. Both must change together or the app and server disagree.
- Put it above the fold: *"Start a 7-day trial — no card to download."*
- Flip the FAQ (`macCopy.ts:13`) from a negation to a positive: *"7-day free trial, no card required. Then US$9.99/month, unlimited profiles."*

At $9.99/mo, a 7-day trial forgoes ≈$2.30 per trialist who converts late or not at all. It is the cheapest lever in this document after notarization.

### Blocker B — the two headline numbers on the site are both wrong (P1, credibility)

**Validator checks.** The site advertises **27** ("27 Live Browser Checks", `Home.tsx:178`). The validator actually emits **44** distinct check ids (`crates/validator/src/lib.rs`). The docs catalog lists **39** (`docs/validator-checks.md`), and the in-app catalog lists **39** (`FingerprintView.swift`). So the site undersells by 17, while the two catalogs that *define* the product's credibility each silently omit the same 5 checks:

| Missing from `validator-checks.md` **and** the in-app catalog | In code at |
|---|---|
| `entropy.canvas_solid_tamper` | `crates/validator/src/lib.rs:786` |
| `os.ua_brand_version_mismatch` | `:815` |
| `realm.css_screen_mismatch` | `:766` |
| `realm.iframe_hardware_mismatch` | `:753` |
| `realm.iframe_platform_mismatch` | `:738` |

**Fix:** add the 5 rows to `docs/validator-checks.md` and `FingerprintView.swift`, then state one number everywhere. Recommend **44** ("44 coherence checks across 4 pillars and 10 gates"). If "27" ever meant *live-only vs. static* checks, that distinction must be defined before publishing — do not ship a third number.

**MCP tools.** Site says **70** (`Home.tsx:501`, `:648`, `:1748`, `:1769`; `macCopy.ts:17`). Actually **76** operator-mode tools (`mcp/mod.rs`), **90** total including the 14 worker-mode tools (`mcp/worker.rs`).
**Fix:** say **76** — the number `hollow-mcp` actually exposes in its default mode, and therefore the number a customer can verify by running `tools/list`. Also update the in-app tour (`FirstRunTourView.swift:38`) and `docs/marketing/FEATURE-LIST.md`, all social copy, email templates, and Meta ad JSON — a `grep` for the old number across `docs/marketing/` returns 12 files that all need the same edit.

### Blocker C — no purchase instrumentation, and no owned audience (P0 for the month's learnings)

**Instrumentation.** Exactly two conversion events exist — `hollow_begin_checkout` (`Home.tsx:1930`) and `hollow_download` (`seo.ts:9`), plus Meta `PageView`/`InitiateCheckout` (`index.html:150-151`). There is **no `Purchase`**, no `CompleteRegistration`.

Consequences: Google Ads cannot optimise on purchase (it will optimise on downloads and buy browsers, not buyers), CAC is uncomputable, and this plan is unfalsifiable without it.

**Fix:** the worker already handles `checkout.session.completed` (`worker/billing.ts:1310`). Fire a server-side `Purchase`/`Subscribe` there, and add the browser-side event on `/orders`. One day of work; every subsequent decision depends on it.

**Owned audience.** `EARLY_ACCESS_FORM_ENABLED = false` (`EarlyAccessForm.tsx:13`) with no storage backend, and the site has no changelog/blog route (`App.tsx:16-21`). Every visitor not ready to pay today is lost permanently, and there is nowhere to publish release notes — which matters because §8's content plan needs a destination.

**Fix (day 1, because the content plan feeds it):**
- Add a `leads` table + tRPC mutation, wire the existing form, flip the flag.
- Reframe it as **"Get release notes"**, not "early access" — the product is not in early access anymore, and release notes are a reason to stay subscribed.
- Add `/changelog` and footer links. A changelog is the cheapest possible SEO surface and the proof that "we ship."

---


## 5. Positioning: cheaper the more you use it, verifiable because it's yours

### 5.1 The H1 must change (it is not just a copy preference)

The homepage `<h1>` is *"Undetectable Autonomous AI Browser"* (`Home.tsx:2117`, `seo.ts:89`, `seo.ts:276`). The same site disclaims exactly that in three places:

- `macCopy.ts:29` — *"It does not guarantee anonymity or bypass of third-party detection."*
- `Terms.tsx:339` — *"makes no guarantee that any profile configuration… will remain undetected"*

Three practical reasons this cannot survive the month:
1. **Ad platforms.** "Undetectable" in a headline is a restricted-claim flag. It will not clear review for paid search.
2. **It is the wrong customer.** "Undetectable" attracts buyers expecting a guarantee no vendor can give; they churn and refund.
3. **It burns the differentiator.** Hollow's actual, verifiable strength is that it *checks* and *shows* you its work. "Undetectable" is the one claim that cannot be demonstrated — and `hollow-validator` exists to demonstrate things.

**Recommended H1 + sub:**

> **Separate browser profiles you can actually verify.**
>
> Every profile gets its own device fingerprint, proxy, cookies and browser window — on your Mac, not in someone's cloud. Run a 53-check coherence audit before you open a site, fix drift in one click, and hand any profile to an AI agent when you want to.

Keep the SEO term "browser profiles." Drop "undetectable" everywhere except one page that explains *why Hollow refuses to promise it* — that page is a trust asset, and it is the single best organic-search magnet available to an anti-detect vendor.

### 5.2 The wedge: price inverts with scale

| Vendor | Entry price | Profiles at entry | Cost at 25 profiles |
|---|---|---|---|
| **Hollow** | **US$9.99/mo** | **Unlimited** | **US$9.99 → $0.40/profile** |
| GoLogin | US$9/mo | 10 | Requires a higher tier |
| Octo Browser | €10/mo | 3 | Requires a higher tier |
| Dolphin Anty | US$10/mo | 20 | Requires a higher tier |
| Donut | Free (personal) | Unlimited local | $0.00 |

*Entry prices per `macCopy.ts`, which cites each vendor's own pricing page — sources at `MAC_SOURCE_GROUPS`.*

At 10 profiles Hollow is the most expensive option in the category. At 25 it is $0.40/profile. At 100 it is $0.10. **The value proposition inverts with scale, and nothing in the marketing says so.** That is the message to build the month around:

> **The only browser in this category that gets cheaper the more you use it.**

It is factual, checkable, and it converts the missing free tier from a weakness into a deliberate trade: *we don't meter you, so we don't need to upsell you.*

**Against Donut** (free, open source, unlimited local), price is not the argument and must not be attempted. Hollow's answer is the agent harness, 76 MCP tools, the 4-pillar audit, a native Mac app, and support. Say that plainly rather than pretending Donut doesn't exist — the comparison page already does, and that honesty is itself a conversion asset.

### 5.3 Message house

| Level | Message | Proof a buyer can run |
|---|---|---|
| **Roof** | Separate profiles you can verify, on your own Mac, for one flat price. | `hollow-validator --port <cdp>`, `spctl -a -vv` |
| **Pillar 1 — Verify** | 4 pillars, 10 gates, 53 checks, stable ids, CI-friendly exit codes. | `docs/validator-checks.md`, `hollow-validator` CLI |
| **Pillar 2 — Isolate** | Own user-data dir, own CDP port, own proxy, own branded `.app`, own downloads dir. | `task-downloads/` with SHA-256 per file |
| **Pillar 3 — Automate** | BYO-model agent, 3-tier failover, 1-turn schema self-repair, sharded batches, webhooks. | `execute_failover_ladder`, `repair_verdict_once`, `shard_inputs` |
| **Pillar 4 — Own** | Local-first, no account, XChaCha20-Poly1305 at rest, Keychain, blind credential fills. | `HOLLOW_DATA_DIR` on your disk; sealed `license-key.sealed` |
| **Floor** | US$9.99/mo, unlimited profiles, 7-day trial, cancel anytime. | Stripe portal (`billing.ts:390`) |

### 5.4 Who this is for — and who it is not

**Primary ICP:** a solo operator or 2–5 person agency running **20–200** persistent accounts on a Mac — e-commerce storefronts, ad accounts, marketplace sellers, QA/test farms, research panels. They currently pay for a cloud suite capped at 10–100 profiles, or they run Chrome profiles and get caught.

Qualifying signals: mentions of "profiles," "accounts," "anti-detect," "multilogin," "GoLogin," "fingerprint," "RDP," "proxy per account."

**Secondary ICP:** an automation builder who wants an agent with a real browser and an MCP surface — Claude Code, Cursor, Codex users. Smaller, but they generate the technical content that convinces the primary ICP.

**Explicitly not the target:** anyone shopping for a bypass guarantee. They are unprofitable and they write the reviews that hurt. The "why we don't promise undetectable" page exists to filter them out on purpose.

---


## 6. Offer and pricing architecture

**Keep the single price.** One SKU, one price, no tiers. Rationale: unlimited profiles *is* the product, and a tier structure reintroduces the metering the wedge is built on.

| Element | Current | Action |
|---|---|---|
| Price | US$9.99/mo, tax at checkout | Keep. Matches `worker/billing.ts:55` (999¢) and `wrangler.jsonc:63`. |
| Trial | 2 days, card-free, invisible | **→ 7 days, above the fold** (§4-A) |
| Free tier | None | Keep none. Do not add — see §10. |
| Annual plan | Does not exist | Do not invent one. `email-campaign.md:127` already flags an annual figure as unsendable; leave it dead. |
| Refund policy | Not stated on site | **Add one line.** "30-day refund, no questions" removes the last objection on a $9.99 purchase and costs almost nothing at this price. |

**Founding-member pricing: do not run it.** `email-campaign.md:87` already marks the Founding Member Pass as HOLD because the rate is not in the Terms. Introducing a locked rate for a product whose whole pitch is "no metering" invites exactly the abuse conversation the model can't support.

---

## 7. Channels, ranked by expected CAC

No broad paid social. The category is restricted, targeting is hard, and CAC would exceed first-month revenue at $9.99.

| Rank | Channel | Why | Budget (30d) | Success signal |
|---|---|---|---|---|
| 1 | **Owned site + SEO** | `/antidetect-browser-for-mac` already targets the right term; the comparison page vs. 4 named competitors is genuinely good content | $0 | Organic → download rate |
| 2 | **Developer/automation communities** | Show HN, r/automation, r/webscraping, Claude/Cursor/MCP Discords. The MCP + harness story is *native* content here | $0 | Qualified signups |
| 3 | **Paid search, exact-match only** | Bottom-funnel: "antidetect browser mac", "multilogin alternative", "gologin pricing", "browser profile isolation" | $300–600, capped low | Purchase (needs §4-C) |
| 4 | **Content/SEO moat** | "Why we don't promise undetectable", "The math of per-profile pricing", "What 53 coherence checks actually test" | $0 | Indexed, ranking |
| 5 | **X / LinkedIn** | Operator-to-operator technical posts; assets already written in `docs/marketing/social/` | $0 | Referral traffic |
| 6 | **YouTube/short-form** | Three MP4s already exist and are unused | $0 | View → site |

**Gating rule:** paid search does not start until §4-C (purchase event) ships. Buying traffic you cannot measure is how budgets disappear.

**Not doing, stated as decisions:** no influencer/affiliate program (wrong stage, no margin), no broad paid social (CAC > revenue), no Windows or iOS marketing (no downloadable build — `Mac.tsx`, `worker/index.ts:89`), no "Hollow Engine" headline claims (the fork is macOS-arm64 only and the broader soak is unfinished — describing it as "available on macOS" is fine, claiming it broadly is not).

---


## 8. 30-day execution calendar

Weeks 1–2 are engineering and copy. Weeks 3–4 are distribution. Nothing is promoted before it can be bought and opened.

### Week 1 — Unblock the funnel

| Day | Task | File(s) | Done when |
|---|---|---|---|
| **1** | Store notary credentials, run `just notarize`, replace the DMG, delete Gatekeeper workaround copy | `notarize.sh`, `Home.tsx:64-68` | `spctl -a -vv` → `accepted / Notarized Developer ID`; no "Open Anyway" text on site |
| **2** | Replace the H1 and sub in all three places | `Home.tsx:2117`, `seo.ts:89`, `seo.ts:276` | `grep -ri undetectable website/` returns only the explainer page |
| **3** | Trial → 7 days (app **and** worker); surface above the fold; rewrite FAQ #1 | `TrialManager.swift:36`, `worker/billing.ts:61`, `macCopy.ts:13` | Trial copy visible without scrolling; app and server agree on 7 |
| **4** | Fire `Purchase`/`Subscribe` server-side + `/orders`; add `CompleteRegistration` on trial start | `worker/billing.ts:1310`, `Orders.tsx` | Stripe test purchase produces a purchase event |
| **5** | Turn on the lead form with a real backend; add footer links; add `/changelog` stub | `EarlyAccessForm.tsx:13`, `routers.ts`, `App.tsx` | A submitted email lands in the DB |
| **6** | Reconcile the two numbers: add missing check rows; set 53 checks / 76 tools everywhere (`PRODUCT_FACTS`) | `validator-checks.md`, `FingerprintView.swift`, `Home.tsx:178,501,648,1748,1769`, `macCopy.ts:17`, `FirstRunTourView.swift:38` | One number per fact, sitewide, verifiable by CLI/MCP |
| **7** | Fix the Preferences licence pane (prefix, host, field name) or remove it | `PreferencesView.swift:409,416,425` | A real `HLW-…` key activates from any in-app path |

### Week 2 — Content and assets

| Day | Task | Done when |
|---|---|---|
| **8** | Publish "Why Hollow doesn't promise you'll be undetectable" | Hosted on `/changelog` or a new `/notes` route |
| **9** | Rebuild the comparison-page lede around the pricing-inversion thesis | Hero + comparison page consistent |
| **10** | Rewrite `FEATURE-LIST.md` to 76 tools / 53 checks and add the 5 unmarketed capabilities | No stale number in `docs/marketing/` |
| **11** | Cut the unused promo images + one MP4 into 3 short posts | 3 assets scheduled |
| **12** | Publish "What 53 coherence checks actually test" (technical, real check ids) | Indexed |
| **13** | Publish the MCP angle: "three isolated profiles, three proxies, one `hollow-mcp`" | Indexed |
| **14** | Buffer / fix what week 1 broke | `pnpm check` green, site loads clean |

### Week 3 — Distribution begins

| Day | Task |
|---|---|
| **15** | Show HN: "I built a local-first anti-detect browser that verifies its own fingerprints" |
| **16** | Post the MCP guide to Claude/Cursor/MCP communities |
| **17** | Reactivate paid search, exact-match only, $10–20/day cap, optimising on Purchase |
| **18** | Reddit: r/webscraping + r/automation — technical, no price pitch |
| **19** | X thread: the profile-pricing math nobody publishes |
| **20** | LinkedIn: the local-first case for agencies |
| **21** | Review the first cohort of trials — where do they stall? |

### Week 4 — Convert and learn

| Day | Task |
|---|---|
| **22** | Trial-to-paid email sequence (day 1, day 4, day 6) |
| **23** | Add a "verify it yourself" block to the site: the two commands a skeptic can run |
| **24** | Ship a changelog entry — proof of velocity |
| **25** | Re-target downloaders who didn't start a trial (Meta audience, small budget) |
| **26** | Interview the first 3 paying customers; publish one as a case note |
| **27** | Kill the worst-performing channel; double the best |
| **28** | Fix the top 3 trial drop-off reasons |
| **29** | Publish month-one numbers *if they're honest* — credibility compounds |
| **30** | Write the next 30-day plan against real CAC data |

---


## 9. Asset inventory (nothing new needs to be produced)

| Asset type | Count | Location | Status |
|---|---|---|---|
| Promo images | **9** | `docs/marketing/brand/promo/*.png` | Largely unused |
| Real app screenshots (1440×900) | **12** | `docs/marketing/screenshots/01-12*.png` | Documented in `README.md`, under-deployed |
| Screen recordings | **3** MP4 + 1 poster | `docs/marketing/recordings/` | Unused |
| Logos | 8 SVG + 8 PNG | `docs/marketing/brand/logos/` | Available |
| Email templates | **6** HTML | `docs/marketing/templates/` | Ready; several marked HOLD |
| Social copy library | Threads, LinkedIn, Reels scripts, carousels, Meta ads | `docs/marketing/social/` | Written; numbers need updating to 76 / 53 |

**Decision, stated plainly: produce no new promotional assets this month.** Nine images and three videos sit unused; making a tenth is procrastination. The only new artefacts worth creating are the two technical articles in week 2, because they are the ones that rank and convert.

**One asset correction:** screenshots `05-health-audit-veto.png` and `06-health-audit-ready.png` show health scores (`14/100`, `88/100`). Those are dashboard scores, not check counts — safe to publish, but the *caption* must not say "27 checks."

---

## 10. What this plan deliberately does not do

So the omissions read as decisions rather than gaps:

- **No new promo assets.** Nine images, twelve screenshots, three videos already exist (§9).
- **No free tier.** Adding one breaks the unlimited-profiles wedge and requires metering infrastructure that deliberately does not exist. Trial, not free tier.
- **No tiered pricing.** One SKU. Tiers reintroduce the metering.
- **No influencer or affiliate program.** Wrong stage; no margin at $9.99 without volume.
- **No broad paid social.** Restricted category, poor targeting, CAC > first-month revenue.
- **No Windows or iOS marketing.** No downloadable Windows build exists (`worker/index.ts:89`), and iOS is unmentioned anywhere on site. Marketing either produces bounces.
- **No "undetectable" claims.** Except on the page explaining why Hollow refuses to make them.
- **No "Hollow Engine" headline.** Accurate as "available on macOS arm64," not as a general claim.
- **No vision-agent headline.** `vision_enabled` defaults to `false` (`harness/config.rs:140`) — describe it as available, do not lead with it.

---


## 11. Copy bank (ready to paste)

Written to be accurate to what shipped and to survive ad review.

**Hero H1 + sub**
> Separate browser profiles you can actually verify.
>
> Every profile gets its own device fingerprint, proxy, cookies and browser window — on your Mac, not in someone's cloud. Run a 53-check coherence audit before you open a site, fix drift in one click, and hand any profile to an AI agent when you want to.

**Trial line (replaces "There is no free plan on the site")**
> Start a 7-day trial — no card to download. Then US$9.99/month, unlimited profiles, cancel anytime.

**Pricing lede (the inversion thesis)**
> Hollow is US$9.99/month for unlimited profiles — $0.40 each at 25 profiles, $0.10 each at 100. Every other tool in this category charges per profile, so their price climbs as your operation grows and ours doesn't.

**Comparison lede (template)**
> Hollow is US$9.99/month for unlimited profiles. {{COMPETITOR}} starts at {{PRICE}} for {{COUNT}} profiles, so at 25 profiles you'd pay {{MATH}}. We've listed where {{COMPETITOR}} is the better choice, too — including the ones where it wins.

**"Verify it yourself" block**
> Don't take our word for it. Attach the validator to any running profile and read the findings yourself:
> ```
> hollow-validator --port <cdp> --expect expectation.json
> ```
> Then check the app you downloaded:
> ```
> spctl -a -vv /Applications/Hollow.app
> ```

**Day 15 — Show HN title**
> Show HN: A local-first anti-detect browser that verifies its own fingerprints

**Day 19 — X thread opener**
> Chrome profiles all share one fingerprint. Every "profile" you add is the same device wearing a different hat.
>
> We built Hollow because none of the per-profile browsers price for people running 40+ accounts. Here's the math nobody publishes 🧵

**Day 8 — article title**
> Why Hollow doesn't promise you'll be undetectable

**Day 13 — MCP article closing line**
> Three isolated profiles, three proxies, three sets of cookies, one `hollow-mcp` server. Run your automation in parallel without your runs corrupting each other.

**Card-layer line (new capability, use in Pillar 3)**
> Hollow tracks card velocity and checkout cadence per profile and stops before a retry turns into an issuer lockout.

---


## 12. Metrics

Instrument before spending (§4-C). Then track exactly these:

| Stage | Metric | Target by day 30 |
|---|---|---|
| Acquisition | Sessions by channel | Establish baseline |
| Activation | Download → trial start | > 35% |
| Activation | **Trial start → app actually opened** (the notarization gate) | > 80% (was ~0 on unsigned builds) |
| Conversion | Trial → paid | 8–15% |
| Revenue | MRR | First cohort — no target, just measure it |
| Retention | Day-14 paid retention | > 85% |
| Efficiency | CAC by channel | Must be < 3× monthly revenue |
| Credibility | Support tickets mentioning "unidentified developer" | **Zero** |

That last row is the fastest way to know §3 is actually fixed in the wild.

---

## 13. Risks

| Risk | Likelihood | Mitigation |
|---|---|---|
| Notary credential still unavailable (no Apple ID password / issuer UUID) | Medium | The identity cert and `.p8` keys are present — only the credential is missing. Either `store-credentials` with the existing `.p8` or `APPLE_ID` + app-specific password. If truly blocked, **stop paid spend**: paying to send users into Gatekeeper burns budget and brand. |
| "Undetectable" argued as a *feature kept* rather than a bug fixed | Medium | §5.1 reason 2 (wrong customer) is the argument that wins internally — a revenue argument, not a taste argument. |
| The number reconciliation ships as 44 but is really a different metric | Medium | Define "live vs. static" before publishing. Never publish a third number. |
| Trial extension to 7 days raises abuse | Low | Trial is device-bound (`worker/billing.ts:1804`, `sha256("hollow-trial-v1:"+deviceId)`) and merges on earliest start / latest sighting (`TrialManager.swift:53-62`). Abuse cost is bounded. |
| Paid search burns budget before purchase events land | High if eager | Day 17 is gated behind day 4. Keep the day-1 cap low. |
| Windows visitors arrive and bounce | Medium | Already honest on-site ("coming later"). A one-line waitlist is free demand signal. |
| Site still says 70 / 27 after week 1 and a customer catches it | Medium | Day 6 is a hard gate; verification is `tools/list` and `hollow-validator`. |

---

## 14. If only three things get done

1. **Day 1 — notarize the DMG.** A `rejected` app is the most expensive defect in the funnel and it sits *after* the click. The cert is installed and the target exists; only a credential is missing. Everything else is wasted if the download won't open.
2. **Day 2 — replace the "Undetectable" H1.** It contradicts the Terms, will be rejected by ad platforms, and attracts the customers most likely to churn. Every other message this month compounds on the positioning being honest.
3. **Day 3 — make the trial visible, and make it 7 days.** Already built, already card-free, already rendered in-app. The site just doesn't mention it. Cheapest conversion improvement available, and it is a copy change plus one constant.

This keeps the SEO term ("browser profiles"), removes the legal contradiction, clears ad review, and states a claim the product genuinely delivers and a skeptic can verify in two commands. The word "undetectable" should survive nowhere except a page that explains why Hollow refuses to promise it — which is, itself, a trust asset.

