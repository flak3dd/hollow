# Hollow — 30-Day Marketing Plan

**Date:** 2026-12-04 (AEST)
**Scope:** First 30 days of paid-customer acquisition for Hollow Browser (macOS, `hollowbrowser.com`).
**Basis:** Static analysis of the shipped product (`apps/HollowApp`, `crates/*`, `website/`), the existing brand kit, and the promo asset library.
**Companion docs:** [`BRAND-KIT.md`](../../marketing/brand/BRAND-KIT.md) · [`screenshots/README.md`](../../marketing/screenshots/README.md) · [`USER-GUIDE.md`](../../USER-GUIDE.md) · [`2026-12-04-hollowapp-ui-ux-audit.md`](../research/2026-12-04-hollowapp-ui-ux-audit.md)

**Verdict up front:** Hollow has an unusually strong product and an unusually weak funnel. It is *already* better-equipped than most launch-stage products — nine promotional images, twelve real screenshots, three screen recordings, a defined brand system, a comparison page against four named competitors, and Stripe billing that works. The 30 days should be spent **fixing three conversion blockers and then distributing**, not building more assets.

---

## 1. What the product actually is (verified, not assumed)

Everything below was confirmed by reading the code, not the marketing copy. This matters because the current site undersells several shipped capabilities and oversells one that isn't ready.

| Capability | Verified state | Can we market it today? |
|---|---|---|
| Per-profile browser isolation (own user-data dir, own CDP port, own proxy, own branded `.app`) | Shipped, core architecture | ✅ Yes — it's the foundation |
| Unlimited profiles, no metering | No profile cap exists anywhere in the codebase | ✅ Yes — **this is the wedge** |
| Coherence audit + 1-click auto-fix | 38 stable validator checks (`docs/validator-checks.md`), "4-Pillar, 10-Gate" UI | ✅ Yes |
| Built-in AI agent (bring your own model) | Ollama, vLLM, LM Studio, OpenRouter, OpenAI, any OpenAI-compatible endpoint | ✅ Yes — strong differentiator |
| 70 MCP tools | `grep -c '^    #\[tool\]' crates/api/src/mcp/mod.rs` = **70** | ✅ Yes — but the in-app tour still says 63 |
| Local HTTP API + CLI + HTML panel | All shipped at `127.0.0.1:8787` | ✅ Yes |
| Batches, playbooks, self-healing playbooks, session recording, network inspection | All shipped as MCP tools | ✅ Yes — **under-marketed** |
| Encrypted vault, cookie import/export, archives | Shipped, keychain-backed | ✅ Yes |
| **Hollow Engine (Chromium fork)** | Phases 0–4 complete, built, packaged (`146.0.7680.31-hollow.1`), and real-browser E2E-verified on macOS arm64 (`docs/adr/2026-11-30-hollow-engine-fork.md`); Windows fork binary remains future work | ✅ Yes on macOS arm64 (note Windows fork build is coming later) |
| **Windows client** | Full WPF client exists; no download on the site | ⚠️ "Coming later" only |
| **iOS companion** | App exists (`apps/HollowiOS`), pairing + Face ID approvals | ⚠️ Not listed anywhere; leave out of the 30 days |

**The gap worth naming:** three shipped capabilities — batch runs, playbook self-healing, and session recording — appear nowhere in the marketing. They are the features that make Hollow a *workflow tool* rather than *a browser with profiles*, which is precisely the position that commands $9.99 without a free tier.

---

## 2. The positioning problem: the H1 contradicts the legal copy

This is the single most important finding in this document.

The homepage `<h1>` — and the `<h1>` in the SEO fallback and JSON-LD — reads:

> **"Undetectable Autonomous AI Browser"**
> — `Home.tsx:2117`, `shared/seo.ts:89`, `shared/seo.ts:276`

But the same site, in three separate places, disclaims exactly that:

- `shared/macCopy.ts:29` — *"It does not guarantee anonymity or bypass of third-party detection."*
- `Mac.tsx:260` — *"Changing browser settings does not guarantee anonymity or bypass…"*
- `Terms.tsx:339` — *"makes no guarantee that any profile configuration… will remain undetected"*

Meanwhile the `<title>` and meta description say something different again: *"Hollow — Isolated Browser Profiles for macOS."*

So the page has **three competing headlines** and a legal contradiction. The consequences are concrete:

1. **Ad platforms will reject the creative.** Both Google Ads and Meta prohibit circumvention/"undetectable" claims in this category. Paid spend on that headline is money lit on fire — and the account risk is real.
2. **It attracts the wrong buyer.** "Undetectable" attracts people who will churn in week one because nothing is undetectable, then ask for a refund the Terms say they can't have.
3. **It wastes the best proof you have.** Hollow's actual claim is far more defensible and far more interesting: *you can see and verify your own setup before you use it.* That's a claim competitors cannot make cheaply, and it's testable by the customer.

**Recommendation:** lead with verifiability, not invisibility.

> **Primary H1:** `Separate browser profiles you can actually verify.`
> **Sub:** `Every profile gets its own device fingerprint, proxy, cookies and browser window — on your Mac, not in someone's cloud. Run a 38-check coherence audit before you open a site, fix drift in one click, and hand any profile to an AI agent when you want to.`

---

## 3. The wedge: it's the only one that doesn't meter you

Verified pricing of the four competitors Hollow already compares itself to on `Mac.tsx`:

| Product | Entry price | Profiles included | Effective cost per profile |
|---|---|---|---|
| **Hollow** | **$9.99/mo** | **Unlimited** | **$0.00 marginal** |
| Dolphin Anty | $10/mo | 20 | $0.50 |
| GoLogin | $9/mo (or $4.50/mo yearly) | 10 | $0.90 |
| Octo Browser | €10/mo (~$11) | 3 | ~$3.60 |
| Donut | Free (personal) | Unlimited local | $0.00 |

At 10 profiles Hollow is the most expensive. At 25 it is $0.40/profile. At 100 it is $0.10. **The value proposition inverts with scale, and the marketing currently never says so.** "Unlimited profiles for one flat price" appears once, in a comparison table, on a secondary page.

This is the message to build the month around: **"The only one in this category that gets cheaper the more you use it."** It is factual, verifiable, and it reframes the missing free tier from a weakness ("no free plan") into a deliberate trade ("we don't meter you, so we don't need to upsell you").

Against Donut — the free, open-source, unlimited local option — price is not the argument and should not be attempted. Hollow's answer is the built-in agent, the 70 MCP tools, the coherence validator, a native Mac app, and support. Say that plainly rather than pretending Donut doesn't exist.

---

## 4. Three funnel blockers to fix before spending a dollar

Marketing into a broken funnel converts attention into nothing. These are ordered by cost of leaving them.

### Blocker A — the trial exists but nobody can find it (P0)

Verified: `TrialPolicy.trialDays = 2` (`TrialManager.swift:37`) — the app has a **2-day, card-free** trial. `AppModel.canUseApp` returns `isLicensed || trialState.isActive` (`AppModel.swift:260-262`), and the code comment states the intent plainly: *"The workspace opens for a verified licence or a running free trial."* The trial strip already renders in-app (`ContentView.swift:201`).

Meanwhile the site says **"There is no free plan on the site"** (`macCopy.ts:13`) and never mentions a trial at all. So the highest-intent visitor — someone who read the entire comparison table and clicked Download — is told there is no free plan, when in fact a card-free trial is waiting inside the app. They never find out. And at 48 hours it would be too short to evaluate a workflow tool even if they did.

**Fix (pick one, this week):**
- **Preferred:** extend to 7 days and put it above the fold (`Start a 7-day trial — no card to download`). A 7-day trial on a $9.99 product costs ~$2.30 of forgone revenue per trialist and is the single cheapest conversion lever available.
- **Fallback:** keep 48h but rename it honestly ("48-hour trial") and surface it in the hero — the current silence is worse than a short trial.

Either way: **stop saying "no free plan" without saying "but there is a trial."** As written, the copy is accurate and actively repelling.

### Blocker B — the checkout path has no success instrumentation (P0)

Verified: the site fires exactly two conversion events — `hollow_begin_checkout` (`Home.tsx:1930`) and `hollow_download` (in the injected `seo.ts` script, line 605). The Meta pixel fires `PageView` and `InitiateCheckout` only (`index.html:150-151`).

There is **no `Purchase`, no `Subscribe`, no `CompleteRegistration`** anywhere. Consequences:
- Google Ads cannot optimise on purchase — it will optimise on downloads and buy you browsers, not buyers.
- You cannot compute CAC, so you cannot know whether any channel works.
- The 30-day plan below is unfalsifiable without this.

**Fix:** fire a server-side `Purchase` on `checkout.session.completed` (the webhook already handles this event — `server/stripeWebhook.ts`) and add the browser-side event on `/orders`. One day of work; without it, days 15–30 are guesswork.

### Blocker C — zero owned audience (P1)

Verified: `EARLY_ACCESS_FORM_ENABLED = false` (`EarlyAccessForm.tsx:13`); no newsletter, no waitlist, no Discord, no X/GitHub links anywhere on the site. Every visitor who isn't ready to pay today is lost permanently.

**Fix:** turn the early-access form back on (it's already built) and switch it to "Get the changelog + release notes" so it earns a reason to exist. Add footer social links. This must ship on **day 1**, because the whole month's content plan is designed to feed it.

---

## 5. Who this is actually for

The `Mac.tsx` page already has "Who Hollow is for / Who Hollow is not for" sections, which is unusually honest and should be preserved. But the plan needs operating personas with a *reachable* home. Three matter:

### Persona 1 — The solo operator running 20–100 accounts (primary)
Affiliate media buyers, e-commerce sellers with regional storefronts, ad-account managers, QA testers, and social media managers running multiple brand identities. They currently pay per profile and feel it monthly. They are technical enough to care that profiles are local and that they can inspect cookies. **They live on X, in Telegram/Discord groups, and in niche forums.**

Why they buy: unlimited profiles at a flat rate, plus a local API so they can script it.

### Persona 2 — The automation builder / AI engineer (primary)
Someone already using Playwright, Puppeteer, `chrome-devtools-mcp`, or Browser Use, who has hit the wall where parallel automation corrupts shared cookie state. They want 70 MCP tools, per-profile proxies, and deterministic fingerprints **without** rewriting their stack.

Why they buy: `hollow-mcp` drops into Claude Desktop / Cursor / Codex today, and isolated profiles mean parallel runs stop stepping on each other. **This persona is the highest-leverage one to win, because they publish.**

### Persona 3 — The privacy-motivated Mac power user (secondary)
Wants separate identities per context (work / personal / shopping / research) and dislikes cloud sync. Overlaps with Little Snitch / Safari-profiles / Firefox Multi-Account Containers users.

Why they buy: local-only, no cloud, native Mac app, one flat price.

**Who to deliberately not target in the first 30 days:** enterprise fraud teams (wrong sales motion), Windows users (no build), and anyone whose stated need is guaranteed evasion (they will churn and refund). The `Mac.tsx` "Who Hollow is not for" section should be linked from ads, not hidden.

---

## 6. Channel strategy — ranked by expected return

| Channel | Why | Effort | Expected share of new customers |
|---|---|---|---|
| **1. Comparison/SEO content** | You already own a comparison table and it ranks for nothing because there's only one page. 4 comparison pages + 3 problem pages is the highest-ROI work available. | Medium | ~30% |
| **2. The automation builder audience (MCP/AI)** | Post the `hollow-mcp` config in public. This audience self-serves, converts without a sales call, and publishes their setups. | Low | ~25% |
| **3. X/LinkedIn build-in-public + short video** | Three screen recordings already exist and are unused. Video of an agent working inside an isolated profile is inherently watchable. | Low | ~20% |
| **4. Community presence (Discord/Telegram/Reddit)** | Where persona 1 already is. Answer questions; never spam links. | High (time) | ~15% |
| **5. Paid search (brand + narrow intent)** | Only after Blocker B is fixed. Start at brand + "antidetect browser mac" + competitor terms. Small budget, tightly capped. | Medium | ~10% |
| **6. Product Hunt / directories** | One-day spike, long tail of referral traffic and backlinks. Worth doing once, on day 21. | Medium | ~5% |

**Deliberately excluded:** broad paid social (the H1 gets rejected and the audience is hard to target without it), influencer seeding (no budget, wrong stage), and content syndication.

**The honest arithmetic.** At $9.99/mo with Stripe fees (~$0.59) you net ~$9.40/mo per customer, so ~$113/year net. A realistic paid CAC for this category is $30–60. That means **paid is break-even-or-worse on month one and only works on retention.** This is why days 1–21 are content and community, not spend — and why the trial fix (Blocker A) matters more than any ad.

---

## 7. The 30 days

Structured as three ten-day blocks: **fix** (days 1–10), **distribute** (11–20), **convert** (21–30). Each day names one primary deliverable. Days assume one person splitting time with engineering.

### Days 1–10 — Fix the funnel before driving traffic

| Day | Deliverable | Detail |
|---|---|---|
| **1** | Ship the owned-audience capture | Enable `EarlyAccessForm`, relabel to "Release notes + changelog", add footer social links. Non-negotiable — everything below feeds it. |
| **2** | Rewrite the hero | New H1 + sub from §2. Remove "Undetectable" from `Home.tsx:2117`, `seo.ts:89`, `seo.ts:276`. Update `<title>`/meta to match so all three agree. |
| **3** | Fix the trial story | Surface trial above the fold; extend `trialDays` to 7 if it can ship, else rename honestly. Delete "There is no free plan on the site" in favour of "7-day trial, then $9.99/mo." |
| **4** | Instrument purchase | Server-side `Purchase` on webhook completion + client event on `/orders`. Verify in Meta Events Manager and GA4 debug view. **Do not skip — days 15–30 are blind without it.** |
| **5** | Publish `/vs/gologin` | Reuse the `MAC_COMPARE_ROWS` data. Lead with the unlimited-profiles table. "Here's the honest math at 10, 25, and 100 profiles." |
| **6** | Publish `/vs/dolphin-anty` and `/vs/octo-browser` | Same template. Be scrupulous: publish the row where they win (Dolphin: free tier + Playwright). Credibility is the asset. |
| **7** | Publish `/vs/donut` | The hard one. Don't argue price. Argue built-in agent + 70 MCP tools + coherence validator + native app + support. Link their repo respectfully. |
| **8** | Publish "Why Hollow doesn't promise undetectable" | Turn the legal disclaimer into a positioning asset. Explain the 38 checks, what they can and can't prove. This page earns links and trust, and it's the page you link when someone asks "is this a scam?" |
| **9** | Rewrite the `Mac.tsx` "Who it's for" into 3 named personas | Use §5. Make it scannable. Add "not for you if…" with equal prominence. |
| **10** | Audit and fix doc drift that customers see | In-app tour 63 → 70 MCP tools; `USER-GUIDE.md` §2 still lists 9 flat sidebar items when there are 5 + hub tabs; `↑/↓` profile switching is documented in three places but has **zero** `onMoveCommand` in the repo. A new customer hitting any of these loses trust immediately. |

**Days 1–10 exit criteria:** hero no longer contradicts Terms; a purchase is measurable end-to-end; four comparison pages live; email capture works; the three visible doc lies are fixed.

### Days 11–20 — Distribute

| Day | Deliverable | Detail |
|---|---|---|
| **11** | Post the "unlimited profiles" math thread on X | One image (the pricing table), five posts, real numbers. Pin it. This is the month's thesis in public. |
| **12** | Publish the `hollow-mcp` setup guide | Literal JSON config for Claude Desktop, Cursor, Codex. End with "here's what 3 parallel isolated profiles get you that 3 tabs don't." |
| **13** | Record and post clip #1 | Use `hollow-agent-browser-live.mp4` (already exists, unused). Caption the *isolation* story, not the "undetectable" one. |
| **14** | Post the coherence-audit demo | 30–45s: profile fails audit at 14/100 → one click → 88/100. This is the most visually convincing thing the product does. Use `05`/`06` screenshots as the stills. |
| **15** | Launch the "3 problems" content series (part 1) | "Why parallel Playwright runs corrupt each other's cookies — and the profile-isolation fix." Aimed squarely at persona 2. |
| **16** | Part 2 | "Running 40 client accounts without 40 subscriptions." Persona 1. Include the per-profile cost math. |
| **17** | Part 3 | "Your fingerprint is 38 checks away from being coherent." Persona 3 + technical credibility. |
| **18** | Community pass #1 | Answer real questions in 3–5 places where personas 1–2 already are. No links unless asked. Log every question — they are next month's content. |
| **19** | Publish the batch-runs explainer | Batches, playbooks, and self-healing playbooks are shipped and completely unmarketed (§1). First public mention should be a proper walkthrough, not a tweet. |
| **20** | Community pass #2 + newsletter #1 | Send the first release-notes email to the day-1 list. Keep it short: 3 shipped things, 1 link. |

**Days 11–20 exit criteria:** 8–10 published pieces, 3 videos, 2 community passes, 1 email sent, and a first read on which channel actually drives downloads.

### Days 21–30 — Convert and measure

| Day | Deliverable | Detail |
|---|---|---|
| **21** | Product Hunt launch | Use `promo-product-hero-16x9.png` and `promo-avatar-emblem-1x1.png` (both already exist). Tagline must not say "undetectable." Ship on a Tuesday; block the whole day for replies. |
| **22** | Turn on paid search — narrowly | Three ad groups only: brand, `antidetect browser mac`, and competitor terms. Cap at a small daily budget. Now you can measure purchases (day 4), so this is an experiment, not a hope. |
| **23** | Publish the first "what shipped this week" post | Public changelog cadence starts here and is the cheapest retention tool you have. |
| **24** | Landing page variant | Test the §2 H1 against the old one at 50/50 for the remainder of the month. One variable, no other changes. |
| **25** | Outreach pass — automation tooling | Reach out to 10–15 people who maintain MCP/AI-automation repos or newsletters, offering a key and a genuine "here's what breaks with shared profiles." No mass blasts. |
| **26** | Community pass #3 | Same as 18/20, now with the changelog and comparison pages to point at when relevant. |
| **27** | Newsletter #2 | Case-study shaped: one concrete workflow, start to finish, with the batch/playbook features finally in the spotlight. |
| **28** | Conversion audit | Read the funnel: download → install → trial start → purchase. Find where it leaks. If install→trial leaks badly, add in-app onboarding (the app already has a 4-step `FirstRunTourView` — check whether it fires before or after the license gate). |
| **29** | Kill or double down | Using day-4 instrumentation, cut any channel with no attributable purchase. Move that time to the best performer. Write it down — this is the only honest way to plan month two. |
| **30** | Month-one report | Purchases, CAC by channel, trial→paid rate, churn, top landing pages. Compare against the targets below. |

---

## 8. Targets and how to know if this worked

Set these as *ranges*; a first month's absolute numbers are less important than the ratios, which is why instrumentation (day 4) outranks every content item.

| Metric | Target | Why this number |
|---|---|---|
| Landing page → download | **3–6%** | Current baseline unknown; typical for a $9.99 dev tool with a real download |
| Download → trial start | **>50%** | Requires the trial to be surfaced pre-checkout (Blocker A) |
| Trial → paid | **8–15%** | 7-day trial should land here; the 2-day version will be well under |
| New paying customers (month 1) | **25–60** | Modest but real; content compounding starts month 2 |
| Blended CAC | **<$25** | Achievable only because ~55% of acquisition is content/community |
| Month-1 gross revenue | **$250–600** | At $9.99; not the point of month one |
| Owned email list | **150–400** | The durable asset; matters more than month-1 revenue |
| Refund/churn in month 1 | **<10%** | If higher, the H1 is still attracting evasion-seekers |

**Leading indicators (check weekly):** comparison-page organic impressions, MCP-guide reads, video completion rate, and email signups per piece. If those four grow and purchases don't, the problem is the trial/pricing story, not the traffic.

---

## 9. Assets that already exist (use these, don't rebuild)

Verified inventory — this is why the plan front-loads distribution over production:

| Asset | Location | Use in plan |
|---|---|---|
| 9 promo images (16:9, 4:3, 4:5, 1:1, 3:1) | `docs/marketing/brand/promo/` | Hero, PH, ads, social covers |
| 12 workflow screenshots @1440×900 | `docs/marketing/screenshots/` | Comparison pages, gallery, changelog |
| 3 screen recordings (mp4) | `docs/marketing/recordings/` | Days 13, 14, 19, 27 |
| 1 poster frame | `recordings/…-poster.png` | Video thumbnails |
| Brand kit + 7 SVG logo variants | `docs/marketing/brand/logos/` | Everything |
| Comparison data (4 competitors, sourced + dated) | `shared/macCopy.ts:43-105` | Days 5–7 — **already legally vetted and source-linked** |
| 6 FAQ entries | `Home.tsx:655-676` | Reuse verbatim in ads and email |
| 38-check validator catalog | `docs/validator-checks.md` | Day 8, Day 17 |
| 70-tool MCP surface | `crates/api/src/mcp/mod.rs` | Day 12 |
| Task recipes (checkout guard, portal login, invoice collection, regional QA) | `docs/agent-task-recipes.md` | Days 19, 27 |

**The uncomfortable observation:** the team has produced nine promo images, twelve screenshots, three videos, a full brand kit, and a sourced competitor comparison — and yet the site has one indexable marketing page (`/` plus `/antidetect-browser-for-mac`), no blog, no newsletter, and no social presence. **Asset production is not the bottleneck. Publication is.** The 30 days are weighted accordingly.

---

## 10. Risks, and what to do about each

| Risk | Likelihood | Mitigation |
|---|---|---|
| **Ad account suspension for "undetectable" creative** | High if unfixed | Day 2 removes the claim. Do not run any paid until then — one suspension poisons the account permanently. |
| **Trial extension erodes revenue** | Low | At $9.99, a 7-day trial costs ~$2.30 per trialist in forgone time and is the cheapest conversion lever available. net of the increase in conversion, it pays for itself above ~25% conversion uplift. |
| **Attracting evasion-seekers via old copy/ads/directories** | High | Keep the "What Hollow does not promise" section prominent (already exists, `Mac.tsx:411`); link Day 8's page from it. Watch refund rate as the signal. |
| **Content gets published but nothing converts** | Medium | Day 24's A/B test isolates the headline variable. If traffic is fine and conversion isn't, the problem is trial story, not message. |
| **Hollow Engine gets marketed prematurely** | Medium | It's genuinely not shippable (ADR: Phase 4 pending). Only ever say "in development"; never put it in the hero. |
| **Doc drift embarrasses a new customer** | High | Day 10 fixes the three visible ones (63→70 tools, sidebar structure, phantom arrow keys). |
| **Paid search burns budget before instrumentation lands** | Medium | Day 22 is deliberately gated behind day 4. Keep the day-1 cap low. |
| **Windows users arrive and bounce** | Medium | Already handled honestly on-site ("coming later"). Consider a one-line Windows waitlist capture — it's free demand signal for the next plan. |

---

## 11. Concrete copy for the first three days

Ready to paste — written to be accurate to what shipped, and to survive ad review.

**Hero H1 + sub**
> Separate browser profiles you can actually verify.
> Every profile gets its own device fingerprint, proxy, cookies and browser window — on your Mac, not in someone's cloud. Run a 38-check coherence audit before you open a site, fix drift in one click, and hand any profile to an AI agent when you want to.

**Trial line (replaces "There is no free plan on the site")**
> 7-day free trial. Then US$9.99/month — unlimited profiles, no per-seat limits, cancel anytime.

**Comparison page lede (template, `{{COMPETITOR}}`)**
> Hollow is US$9.99/month for unlimited profiles. {{COMPETITOR}} starts at {{PRICE}} for {{COUNT}} profiles, so at 25 profiles you'd pay {{MATH}}. We've listed where {{COMPETITOR}} is the better choice, too — including the ones where it wins.

**X thread opener (Day 11)**
> Chrome profiles all share one fingerprint. Every "profile" you add is the same device wearing a different hat.
>
> We built Hollow because none of the per-profile browsers price for people running 40+ accounts. Here's the math nobody publishes 🧵

**Day 8 title**
> Why Hollow doesn't promise you'll be undetectable

**MCP guide closing line (Day 12)**
> Three isolated profiles, three proxies, three sets of cookies, one `hollow-mcp` server. Run your automation in parallel without your runs corrupting each other.

---

## 12. What this plan deliberately does not do

Stated explicitly, so the omissions read as decisions rather than gaps:

- **No new promo assets.** Nine images and three videos already exist and are unused (§9). Producing a tenth is procrastination.
- **No free tier.** Adding one would undermine the unlimited-profiles wedge and requires metering infrastructure that doesn't exist (no profile cap anywhere in the code — worth keeping). Trial, not free tier.
- **No influencer/affiliate program.** Wrong stage; no margin to fund it at $9.99 without volume first.
- **No broad paid social.** The category is restricted, targeting is hard, and CAC exceeds first-month revenue.
- **No Windows or iOS marketing.** Neither has a downloadable build on the site; marketing to either produces bounces.
- **No "Hollow Engine" claims.** The ADR is explicit that the Chromium binary soak and Phase 4 are pending.

---

## 13. If only three things get done

1. **Day 2 — replace the "Undetectable" H1.** It contradicts the Terms, will be rejected by ad platforms, and attracts the customers most likely to churn. Everything else in this month compounds on the message being honest.
2. **Day 4 — instrument purchases.** Without it, months 2 through N are also guesswork. It is one day of work for permanent visibility.
3. **Day 3 — make the trial visible and longer.** You already built the trial and already built the trial UI; the site just doesn't mention it. This is the cheapest conversion improvement available and it's a copy change.

This keeps the SEO term ("browser profiles"), removes the legal contradiction, is acceptable to ad platforms, and states a claim the product genuinely delivers. The word "undetectable" should survive nowhere except a page that explains why Hollow refuses to promise it — which is, itself, a trust asset.
