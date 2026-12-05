# Hollow — Contradiction Remedy Plan

**Date:** 2026-12-04 (AEST)
**Scope:** Every contradiction found between the shipped app (`apps/HollowApp`, `crates/*`), the billing worker (`website/worker`), the public site (`website/client`, `website/shared`), and the marketing/docs library (`docs/`).
**Basis:** Static analysis only. Every claim below cites a file and line. Nothing here is inferred from marketing copy.
**Companion docs:** [`2026-12-04-hollow-30-day-marketing-plan.md`](./2026-12-04-hollow-30-day-marketing-plan.md) · [`2026-12-04-hollowapp-ui-ux-audit.md`](../research/2026-12-04-hollowapp-ui-ux-audit.md)

---

## Verdict up front

Hollow does not have a marketing problem. It has a **truth problem**, and it is concentrated in exactly one place: the boundary between what the website promises and what the software does.

There are **22 contradictions**, and they are not equal. Four are *transactional* — they can take money and deliver nothing, or lock a paying customer out of the app they just bought. Those four are the only ones that matter this week. The rest are credibility leaks that cost conversions slowly and search rankings permanently.

The single most dangerous finding is this:

> **A customer clicks "Subscribe — US$9.99 / mo" on the homepage. Stripe charges them US$19.99 once. The app then tells them their Access Key must start with `hlw_lic_`, but the key they were emailed starts with `HLW-`.**

That is the entire purchase path, and it is broken at both ends. Nothing else in this document matters until that sentence is no longer true.

| Severity | Count | Meaning |
|---|---|---|
| **P0 — Transactional** | 4 | Money changes hands incorrectly, or a paid customer cannot use the product |
| **P1 — Credibility** | 9 | A verifiable public claim is false; a customer can catch it in one click |
| **P2 — Consistency** | 6 | Two internal sources disagree; only staff or docs readers see it |
| **P3 — Housekeeping** | 3 | Stale artefacts with no live reader |

---

## 1. How to read this document

Each contradiction is written as a **fixed-shape record** so it can be turned into a ticket without interpretation:

| Field | What it means |
|---|---|
| **Claim A / Claim B** | The two mutually exclusive statements, each with a file:line citation |
| **Who sees it** | The real person who hits it, and at what moment |
| **Cost if unfixed** | The concrete damage — refund, chargeback, review, lost sale |
| **Remedy** | The specific fix, with the file to change |
| **Verify** | A command or click-path that proves the fix landed |

**One rule governs all remedies:** the code is the source of truth, and the copy moves to match it. There is exactly one exception — C-01 — where a *business decision* drives the code, because there the copy is right and the billing worker is wrong.

---

## 2. P0 — Transactional contradictions

These four can take money and deliver nothing, or lock a paying customer out. Nothing else on this list matters until these are closed.

### C-01 — The site sells a subscription; the worker charges a one-off licence

**Claim A (site, 11 places):**
> "**Subscribe — US$9.99 / mo**" · "US$9.99 / month" · "cancel anytime"

Evidence: `website/client/src/pages/Home.tsx:2013` (`<strong>US$9.99 / month</strong>`), `:2028` (button label), `website/client/src/pages/Mac.tsx:79`, `website/client/src/pages/Orders.tsx:322,333`, `website/client/src/pages/Terms.tsx:165-168` ("billed in advance on a **recurring** monthly or annual cycle … unless you cancel before the next renewal date"), `website/client/index.html:219`, `website/shared/seo.ts:149,256,265`, `website/shared/macCopy.ts:13,68`.

**Claim B (worker):**
> `ONE_TIME_UNIT_AMOUNT = 1999` · `mode: "payment"` · `interval: null`

Evidence: `website/worker/billing.ts:57` (`/** One-off licence price in cents. Tax-inclusive; Stripe Tax stays off. */`), `:1079` (`mode: "payment"`), `:1082` (`interval: null`), `:1126-1130` (`// One-off payment: a lifetime licence, no subscription and no customer portal.` … `mode: "payment"`), `:55` (`LEGACY_SUBSCRIPTION_PRICE_ID` — the $9.99 price is explicitly **retired**).

**Who sees it:** every buyer, at the moment of highest intent. The button says $9.99/month; Stripe opens with a **$19.99** one-time total.

**Cost if unfixed:** this is the worst possible failure shape. A customer authorised $9.99/month and is charged $19.99. That is a chargeback with a screenshot, and Stripe treats "amount mismatch at checkout" as a serious dispute category. It is also an advertising-integrity problem: the price in the ad will not match the price in the cart.

**Secondary damage:** the analytics fire the wrong value. `Home.tsx:1932` and `:1936` push `value: 9.99` to `dataLayer` and Meta `InitiateCheckout`. Even once checkout is correct, revenue attribution stays wrong until this is fixed alongside C-01.

**Remedy — pick one model and delete the other.** The copy is the right answer; the worker is the outlier. Recommended:

1. Keep **US$9.99/month recurring**. Restore `mode: "subscription"` in `billing.ts:1130`, add `"line_items[0][price]"` pointing at a live recurring price, and restore `interval: "month"` at `:1082`.
2. Delete `ONE_TIME_UNIT_AMOUNT` (`:57`) and the one-off branches, or — if the lifetime licence is genuinely the intended model — change **all 11 site strings** to "US$19.99 once, yours forever" and delete every "cancel anytime" and "renewal" sentence from `Terms.tsx:165-178`.
3. Whichever wins, make `LEGACY_SUBSCRIPTION_PRICE_ID` (`:55`) either the real price or delete it. A constant whose comment says "retired" while the site sells it is the root cause of this whole class of bug.
4. Fix the analytics value at `Home.tsx:1932,1936` to read from `/api/billing/config` instead of a hard-coded `9.99`, so the number can never drift again.

**Verify:**
```bash
grep -rn 'ONE_TIME_UNIT_AMOUNT\|mode: "payment"\|mode: "subscription"' website/worker/billing.ts
grep -rn '9\.99\|19\.99' website/client/src/pages/*.tsx website/shared/*.ts | grep -v test
```
Then click the real button and confirm the Stripe total equals the on-page total.

---

### C-02 — The Access Key the server issues is always rejected by the app

**Claim A (server issues this):**
> `HLW-XXXX-XXXX-XXXX-XXXX`

Evidence: `website/worker/billing.ts:450` (``const plaintext = `HLW-${chars.slice(0, 4)}...` ``), `:72` (`ACCESS_KEY_RE = /^HLW-[2-9A-HJ-NP-Z]{4}-...`), `:1593` ("Access Key format must look like HLW-XXXX-XXXX-XXXX-XXXX."). The app's primary licence path agrees: `apps/HollowApp/Sources/HollowApp/LicenseManager.swift:159` and `:60`.

**Claim B (one UI demands this):**
> `hlw_lic_...`

Evidence: `apps/HollowApp/Sources/HollowApp/PreferencesView.swift:330` (`MonoField(placeholder: "hlw_lic_...")`), `:408` (`guard key.hasPrefix("hlw_lic_"), key.count >= 20 else {`), `:409` ("License keys begin with `hlw_lic_` followed by your subscription token."), `:357` ("Enter a Hollow Pro or Team license key (`hlw_lic_...`)").

**Who sees it:** a customer who paid, opened Preferences, and pasted the key from their receipt. It fails **client-side**, before any network call, so it reads as "your key is invalid" rather than "the app is wrong."

**Cost if unfixed:** a paying customer cannot use the product and cannot diagnose why. That is the single most common refund trigger, and support cannot resolve it without a code change.

**Remedy:** `HLW-` wins — it is what the server generates, what the app's primary validator accepts, and what the receipt email contains. Delete the `hlw_lic_` concept:

- `PreferencesView.swift:330` → placeholder `HLW-XXXX-XXXX-XXXX-XXXX`
- `PreferencesView.swift:408` → `guard key.range(of: #"^HLW-[2-9A-HJ-NP-Z]{4}(-[2-9A-HJ-NP-Z]{4}){3}$"#, options: .regularExpression) != nil else {`
- `PreferencesView.swift:357,409` → rewrite both strings
- Best: delete `verifyLicenseKey()` from `PreferencesView` (see C-04) and call `model.signInWithLicense(email:accessKey:)`, so exactly one key validator exists in the app.

**Verify:**
```bash
grep -rn 'hlw_lic' apps/ website/ docs/ | grep -v node_modules   # must be empty
```

---

### C-03 — The secondary licence flow calls a domain that does not exist

**Claim A (Preferences calls this):**
> `https://hollow.dev/api/license/verify`

Evidence: `apps/HollowApp/Sources/HollowApp/PreferencesView.swift:415` — `ProcessInfo.processInfo.environment["HOLLOW_LICENSE_URL"] ?? "https://hollow.dev/api/license/verify"`. Same file `:463` defaults releases to `https://hollow.dev/api/releases/latest`.

**Claim B (the real service is on `hollowbrowser.com`):**
> `/api/license/verify` and `/api/releases/latest` are served by the worker on `hollowbrowser.com`

Evidence: `website/worker/index.ts:1102` (`/api/license/verify`), `:1011` (`/api/releases/latest`); `website/worker/billing.ts:62` (`DEFAULT_PUBLIC_ORIGIN = "https://hollowbrowser.com"`); `apps/HollowApp/Sources/HollowApp/LicenseManager.swift:136` (`https://hollowbrowser.com/api/license/verify`).

**Who sees it:** anyone who uses the Preferences licence box instead of the activation sheet, and anyone who clicks "Check for updates" in Preferences.

**Cost if unfixed:** `hollow.dev` is not this product's domain. Both calls fail at DNS/TLS, and the user is told the licence server is down. Two features are dead on arrival, and both fail in a way that reads as "Hollow's servers are broken."

**Remedy:** delete the duplicated endpoints rather than repointing them.

- `PreferencesView.swift:415` → reuse `LicenseManager`'s existing `verifyURL`
- `PreferencesView.swift:463` → `https://hollowbrowser.com/api/releases/latest`
- Add a test asserting no Swift source contains `hollow.dev`.

**Verify:**
```bash
grep -rn 'hollow\.dev' apps/ crates/ website/ | grep -v node_modules   # must be empty
```

---

### C-04 — Two licence readers/writers share one file with incompatible schemas

**Claim A — `LicenseSession`, 10 fields:**
> `email, keyPrefix, plan, status, customerEmailMasked, currentPeriodEnd, cancelAtPeriodEnd, lastVerifiedAt`

Evidence: `apps/HollowApp/Sources/HollowApp/LicenseManager.swift:14-27`; written by `LicensePersistence` at `:215` → `<dataRoot>/license-session.json`.

**Claim B — `StoredLicenseSession`, 5 *different* fields:**
> `maskedKey, tier, status, valid, verifiedAt`

Evidence: `apps/HollowApp/Sources/HollowApp/PreferencesView.swift:630-636`; read/written at `:302` → `<dataRoot>/license-session.json` — **the same path**.

**Who sees it:** any user who activates through one surface and opens the other. Both types decode with `try?`, so the mismatch is **silent**: the second reader gets `nil`, renders "COMMUNITY / LOCAL", and the user concludes their licence was lost. Whichever view saves last wins, so the two surfaces overwrite each other.

**Cost if unfixed:** a paying customer intermittently appears unlicensed, with no error. It becomes the "it forgot my licence again" bug, and it gets blamed on the network instead of the schema.

**Remedy:** **delete the Preferences licence section.** It duplicates `LicenseLoginView` (the activation sheet, `ContentView.swift:476`) with a worse schema and a broken endpoint — C-02 and C-03 both live inside it. Removing `licenseSection` (`PreferencesView.swift:266,313-363`) plus `StoredLicenseSession` (`:630`), `loadLicenseSession` (`:387`), `saveLicenseSession` (`:396`) and `verifyLicenseKey` (`:406`) closes three contradictions at once and leaves exactly one licence path: `AppModel.signInWithLicense` → `LicenseKeychain` → `LicensePersistence`.

If the section must stay for support reasons, it must reuse `LicenseSession`/`LicensePersistence` verbatim and read `licenseSession` off `AppModel` instead of keeping private state.

**Verify:**
```bash
grep -rn 'StoredLicenseSession' apps/         # must be empty
grep -rn 'license-session\.json' apps/        # exactly one writer
```

---

## 3. P1 — Credibility contradictions

Each of these is a claim a customer, a journalist, or an ad reviewer can falsify in under a minute.

### C-05 — The H1 says "Undetectable," the Terms say the opposite

**Claim A (headline, 3 surfaces):**
> "**Undetectable** Autonomous AI Browser"

Evidence: `website/client/src/pages/Home.tsx:2117`, `website/shared/seo.ts:89` (fallback `<h1>`), `website/shared/seo.ts:276` (`h1:`).

**Claim B (legal + product copy):**
> "makes no guarantee that any profile configuration … will remain **undetected**"

Evidence: `website/client/src/pages/Terms.tsx:337-341`, `website/shared/macCopy.ts:29` ("We don't sell '100% undetectable' illusions…"), `website/client/src/pages/Mac.tsx:260` ("it does not certify stealth"), `docs/marketing/FEATURE-LIST.md:147` ("'Undetectable' / 'guaranteed bypass' — say 'coherent', 'audited'").

**Who sees it:** ad reviewers first, then every visitor who scrolls to the footer. Google Ads and Meta both reject "undetectable" as an unsupported evasion claim, and the Terms hand a plaintiff a signed admission that the headline is false.

**Cost if unfixed:** paid acquisition becomes impossible (see C-06), the homepage loses the trust the rest of the page spends itself earning, and the contradiction is a standing legal liability that grows with revenue.

**Remedy:** replace the H1 on all three surfaces with the verified wedge:

> **"Separate browser profiles you can actually verify."**

Then let the sub-head carry the 38 checks and the local-first architecture. Delete "Undetectable" everywhere — the app itself never shows that word.

**Verify:**
```bash
grep -rniE 'undetectable|undetected' website/client/src website/shared   # only Terms/FAQ negations may remain
```

---

### C-06 — Sales are disabled in config, but the buy button is always shown

**Claim A (worker refuses checkout):**
> `HOLLOW_SALES_ENABLED: "false"` → `isBillingConfigured()` false → `503`

Evidence: `website/wrangler.jsonc:62`, `website/worker/billing.ts:336-341` (`isSalesEnabled`), `:354` (gated inside `isBillingConfigured`), `:1100-1108` (returns 503 "Checkout isn't open yet. You can download Hollow and use the 2-day free trial in the meantime.").

**Claim B (site always renders a live buy button):**
> "Subscribe — US$9.99 / mo"

Evidence: `website/client/src/pages/Home.tsx:2028`; `Orders.tsx:333`. Neither page reads `/api/billing/config`, which already exposes `salesEnabled` (`billing.ts:1076`).

**Who sees it:** any visitor who clicks the primary CTA. They get a red error instead of Stripe.

**Cost if unfixed:** the highest-intent click on the site ends in an error message, and every ad dollar points at a dead button.

**Remedy:** make the CTA config-driven. Fetch `/api/billing/config` on mount; when `salesEnabled` is false, render a waitlist/disabled state with the trial CTA instead of "Subscribe". Keep the trial path visible in both states.

**Verify:** load the page with `HOLLOW_SALES_ENABLED=false`; the CTA must not say "Subscribe".

---

### C-07 — "There is no free plan," but a 2-day trial ships

**Claim A (site):**
> "**There is no free plan** on the site." · "Anyone looking for a free plan—GoLogin and Dolphin Anty offer…"

Evidence: `website/shared/macCopy.ts:13`, `website/client/src/pages/Mac.tsx:62,348,391`.

**Claim B (product + worker):**
> `canUseApp = isLicensed || trialState.isActive` · `TRIAL_DAYS = 2`

Evidence: `apps/HollowApp/Sources/HollowApp/AppModel.swift:269-274` (`/// The workspace opens for a verified licence or a running free trial.` → `var canUseApp: Bool { isLicensed || trialState.isActive }`), `apps/HollowApp/Sources/HollowApp/TrialManager.swift:37` (`static let trialDays = 2`), `website/worker/billing.ts:59` (`export const TRIAL_DAYS = 2`), `:1104` ("use the **2-day free trial** in the meantime"), `LicenseLoginView.swift:95` ("or start a 2-day free trial").

**Who sees it:** every visitor deciding whether to download. The site's competitor table lists "Free tier" as a differentiator *for competitors*, while the app hands out two free days.

**Cost if unfixed:** the download CTA asks for a commitment with no stated risk reversal. The trial is the strongest conversion asset the product has, and it is actively hidden.

**Remedy:** state the trial in the hero note and purchase card, and rewrite the FAQ answer at `macCopy.ts:12-13`:

> "Hollow is US$9.99 a month after a 7-day free trial. No card required to start."

Then either add "7-day free trial" to Hollow's own column (`macCopy.ts:76-79`) or drop the "Free tier" row, so the table stops contradicting itself.

**Verify:**
```bash
grep -rn 'no free plan' website/    # must be empty
grep -rn 'trial' website/shared/macCopy.ts
```

---

### C-08 — The site promises a Billing Portal that a one-off licence cannot have

**Claim A (site):**
> "you can view invoices or **cancel anytime in the Stripe Billing Portal**"

Evidence: `website/client/src/pages/Home.tsx:670`; also `:2046-2048` ("cancel anytime"), `Orders.tsx:322`, `Terms.tsx:165-178`.

**Claim B (worker):**
> `// Only legacy subscriptions have anything to manage in the portal.` → `portalAvailable: Boolean(sub.stripe_subscription_id && ...)`

Evidence: `website/worker/billing.ts:1366-1372`; `:1481` returns `{ error: "Billing portal is not enabled on this deployment yet." }`.

**Who sees it:** a buyer who wants an invoice, or who wants to cancel — the exact moment a customer decides whether to trust you with a card.

**Cost if unfixed:** an un-cancellable purchase. Under FTC/ACCC click-to-cancel expectations, advertising a cancellation path that does not exist is a compliance problem, not an annoyance.

**Remedy:** resolves automatically once C-01 is fixed in favour of recurring. If the one-off licence is kept, delete every portal/cancel/invoice sentence and describe the real entitlement: "one payment, no renewal, yours to keep." These two must never disagree again — choose the model, then write the copy from the model.

**Verify:** the FAQ answer at `Home.tsx:670` must describe an action the user can actually complete.

---

### C-09 — "Optional Hollow Engine build" is advertised as available; no engine binary ships

**Claim A (site, presented as a normal per-profile choice):**
> "Run profiles on standard Chromium **or switch on the Hollow Engine** Chromium 146 build."

Evidence: `website/client/src/pages/Home.tsx:220`, `:136`, `:142` ("Hollow Engine (Optional)"), `website/shared/seo.ts:92,120,264` ("optional Hollow Engine build"), `:790` ("Opt-in Hollow Engine Chromium 146 native startup fingerprinting").

**Claim B (reality = opt-in and unavailable):**
> The ADR status is **"full Chromium binary soak & Phase 4 rollout pending."**

Evidence: `docs/adr/2026-11-30-hollow-engine-fork.md:4`, `:71` ("**Phase 4:** rollout — opt-in, soak one Chromium release cycle…"); `apps/HollowApp/Resources/` contains no engine binary; `crates/profile/src/engine.rs:59` defines `NoHollowEngine` and `manager.rs:249` raises it; `ProfileDetailView.swift:962-972` offers the picker and only adds the note *"requires Hollow fork."*

**Who sees it:** a user who picks "Hollow Fork (Native)" in the Engine picker and launches. The launch fails or silently falls back to the system browser, because no fork is installed.

**Cost if unfixed:** a headline differentiator fails on first use. Worse, it is the *anti-detection* differentiator — the feature this product is sold on — so the failure reads as "the product doesn't do the thing it's for."

**Remedy:** keep the capability, mark the state honestly.

- In `ProfileDetailView.swift:962`, disable the `.hollow` option when no fork is installed, with the note "Hollow Engine is in development — join the preview."
- On the site, change "or switch on the Hollow Engine build" to "**Hollow Engine — in development, waitlist open**" and stop listing it in `seo.ts` `featureList:790` as a shipped feature.
- Leave the ADR unchanged; it is already accurate.

**Verify:** with no `hollow-engine.json` installed, the `.hollow` option must be visibly disabled rather than selectable-and-failing.

---

### C-10 — The site says "27-point inspector"; the app and docs both ship 38

**Claim A (site, 3 places):**
> "A **27-point** live inspector" · "**27-check** fingerprint inspector"

Evidence: `website/client/src/pages/Mac.tsx:252`, `:415`, `website/shared/seo.ts:791`.

**Claim B (app + catalog + docs):**
> **38** stable checks

Evidence: `apps/HollowApp/Sources/HollowApp/FingerprintView.swift:25-26` (`/// Stable catalog aligned with docs/validator-checks.md / hollow_validator.`) — the `FingerprintCheckCatalog.all` array holds **38** unique `check:` ids; `docs/validator-checks.md` lists the same **38** unique ids; `docs/superpowers/plans/2026-12-04-hollow-30-day-marketing-plan.md:60` already uses 38.

**Who sees it:** a technical buyer who counts. The inspector's own UI prints the checks it ran, so the number is self-verifying — and the site is off by 11.

**Cost if unfixed:** the one number that proves the product's central claim is wrong on the page that makes the claim. For a product whose entire pitch is "we verify instead of promising," an unverified count is the worst possible error.

**Remedy:** say **38** in all three places, deriving the number from the catalog rather than hard-coding it:

```bash
grep -c 'check: "' apps/HollowApp/Sources/HollowApp/FingerprintView.swift   # 38
grep -oE '^\\| `[a-z_]+\\.[a-z_]+`' docs/validator-checks.md | sort -u | wc -l   # 38
```

**Verify:** the site number equals both commands' output.

---

### C-11 — "48 Chrome 146 presets" is right; the label that says it is not

**Claim A (site):**
> "Pick from **48** ready-made Chrome 146 setups … (plus **30** common everyday configs)"

Evidence: `website/client/src/pages/Home.tsx:203-204`, `:564` (title "48 Chrome 146 presets."), `:138` (alt text); `website/shared/seo.ts:789` ("48 Chrome 146 hardware blueprints and 30 crowd presets").

**Claim B (code):** **48** featured + **30** common = **78**, which matches. But the picker is labelled "48 presets" while iterating a catalog that is not filtered to 48.

Evidence: `apps/HollowApp/Sources/HollowApp/Models.swift:611` (`catalog` = `all + commonPool`, deduplicated, i.e. up to 78), `:1258` (`commonPool`), `ProfileDetailView.swift:883` (`calmField("Specific model (48 presets)")`).

**Who sees it:** a user who opens the model picker and counts more than 48 entries under a label that says 48.

**Cost if unfixed:** low per-user, but it is the same class as C-10 — a count that does not survive contact with the UI — and two of those in one product is a pattern.

**Remedy:** make the label derive from the collection: `"Specific model (\(HardwareFootprintPreset.catalog.count) presets)"`. The marketing number 48 is correct for *featured blueprints*; the picker should say what it actually shows.

**Verify:** label count equals `catalog.count` at runtime.

---

### C-12 — The app invents "Pro or Team" licence tiers that nobody sells

**Claim A (app):**
> "Enter a Hollow **Pro or Team** license key … to bind **subscription entitlements**"

Evidence: `apps/HollowApp/Sources/HollowApp/PreferencesView.swift:357`, `:321` (`session.tier.uppercased()`), `apps/HollowApp/Sources/HollowApp/LicenseManager.swift:18-20` (`plan`, `status` fields).

**Claim B (site sells exactly one thing, with no tiers):**
> "US$9.99 a month … unlimited profiles and no per-seat limits"

Evidence: `website/shared/macCopy.ts:13,68`; `website/client/src/pages/Home.tsx:2013` (the only purchase card). No Pro plan and no Team plan exists anywhere on the site, in `Terms.tsx`, or in the worker's price configuration. No profile cap exists in `crates/` either, so "unlimited" is accurate — it is the *tier names* that are fiction.

**Who sees it:** a buyer who reads "Pro or Team" in the app, returns to the site looking for those plans, and finds one price. It raises the question "what am I actually buying, and what am I missing?" — the precise doubt a $9.99 impulse purchase cannot survive.

**Cost if unfixed:** invented tiers imply an upsell the user has not been offered, which both devalues the single plan and suggests the pricing page is incomplete.

**Remedy:** remove tier language from the app. `PreferencesView.swift:357` → "Enter your Hollow Access Key to unlock this Mac." Render `tier`/`plan` only when the server actually returns a non-empty value (`:321`). If tiers are planned, they belong on the site first, then in the app.

**Verify:**
```bash
grep -rniE 'Pro or Team|Hollow Pro|Hollow Team' apps/ website/ | grep -v node_modules   # must be empty
```

---

### C-13 — iPhone Face ID approvals are marketed; no iOS build is offered

**Claim A (site, 2 places):**
> "after you approve on your Mac or with **Face ID on your iPhone**" · "Approve every card or address fill on your Mac or **iPhone**"

Evidence: `website/client/src/pages/Home.tsx:340`, `:351` (caption), `:480`.

**Claim B (no iOS download, and the app is macOS-only by platform declaration):**
> `.macOS(.v14)` · `DOWNLOADS` contains macOS + Windows only

Evidence: `apps/HollowApp/Package.swift:7`, `website/client/src/pages/Home.tsx:44-59`, `:2017`. An iOS app does exist (`apps/HollowiOS`) but is **not distributed** — no TestFlight link, no App Store listing, no download on the site.

**Who sees it:** a visitor who reads "Face ID on your iPhone," owns an iPhone, and looks for the app. There is nothing to download.

**Cost if unfixed:** a promised cross-device capability with no acquisition path. It reads as either vaporware or an oversight, and it dilutes the macOS-only focus the rest of the page is careful to maintain.

**Remedy:** either (a) remove the iPhone references from `Home.tsx:340,351,480` and keep approvals macOS-only, or (b) ship a TestFlight link and add it to `DOWNLOADS`. Recommend (a) for the next 30 days — it is a one-line deletion, and shipping TestFlight is a project.

**Verify:**
```bash
grep -rniE 'iphone|face id' website/client/src website/shared   # empty, or a live download link exists
```

---

## 4. P2 — Consistency contradictions

Internal disagreements. Staff and documentation readers see them; most customers will not — which is exactly why they persist.

### C-14 — The app ships two independent licence systems

Already covered structurally as C-02, C-03 and C-04, but worth naming as its own finding.

**Claim A — correct flow:** `LicenseLoginView` (activation sheet, `ContentView.swift:476`) uses the real endpoint (`LicenseManager.swift:136`), the real key format (`:159`), Keychain storage, offline grace, and shared `AppModel` state.

**Claim B — wrong flow:** `PreferencesView.licenseSection` (`:313`) uses a nonexistent host (C-03), an impossible prefix (C-02), a colliding file schema (C-04), and private state.

**Who sees it:** the user who activates through one surface and checks the other; the support engineer reading two different stories.

**Cost if unfixed:** *every* P0 in this document except C-01 lives in the duplicate. Leaving it in place guarantees these bugs regrow.

**Remedy:** the P0 fixes remove the duplicate. Then make it stay removed — add a CI assertion that exactly one type decodes `license-session.json` and exactly one source file contains `/api/license/verify`.

---

### C-15 — `USER-GUIDE.md` documents a sidebar that is not the shipped sidebar

**Claim A (guide):**
> Six flat sidebar items: Profiles & Filter, All Profiles (⌘0), Proxies, Agents, Vault, Settings

Evidence: `docs/USER-GUIDE.md:30-35`.

**Claim B (app):**
> Five footer hubs: All Profiles, Proxies, Agents, Vault, Settings

Evidence: `apps/HollowApp/Sources/HollowApp/ContentView.swift:986,993,1008,1017,1041`. "Profiles & Filter" is not a sidebar item — it is the profile list region above the footer.

**Who sees it:** a new customer following the guide to set up their first profile.

**Cost if unfixed:** the first-run documentation does not match the first screen, which is the fastest way to lose a new user's confidence.

**Remedy:** rewrite `USER-GUIDE.md` §2 from `ContentView.swift:980-1050`. Describe five hubs plus the profile list, and keep hub sub-tabs (Identities/Archives under Proxies; Activity/Routines/Setup under Agents) at the second level they actually occupy.

**Verify:** every sidebar noun in the guide appears in `grep -n 'title: "' apps/HollowApp/Sources/HollowApp/ContentView.swift`.

---

### C-16 — Marketing docs still sell 63 MCP tools, a 40% partner deal, and a $99 tier

**Claim A (live product and live site):**
> **70** MCP tools; one US$9.99 price; no partner program; no enterprise tier

Evidence: `grep -c '^    #\[tool\]' crates/api/src/mcp/mod.rs` = **70**; `apps/HollowApp/Sources/HollowApp/FirstRunTourView.swift:38,40` already says 70; `website/shared/seo.ts:796` (`"70 native stdio MCP tools"`).

**Claim B (stale marketing docs):**
> "Plus **63** native local MCP tools" · "Partner invite: … (**40% recurring**)" · "**$99+/mo** enterprise tier"

Evidence: `docs/marketing/social/reels/REELS-PLAYBOOK.md:53`; `docs/marketing/email-campaign.md:30` (40% recurring), `:181` (`Automation & API | $99+/mo enterprise tier`), `:456,516,621`; plus the "free developer preview" framing at `:3,18,21,72`, which is now false (a $9.99 price exists).

**Who sees it:** whoever schedules the next campaign — or a partner who reads a published doc and asks for the 40%.

**Cost if unfixed:** six paste-ready campaigns that would each ship a false number, an unauthorised commission offer, or a fake competitor tier. `email-campaign.md` is marked "HOLD" in places but not consistently.

**Remedy:** replace 63 → 70 throughout `docs/marketing/`; delete the partner-program and $99-tier rows; replace "free developer preview" with the real state. Add a header banner to `email-campaign.md` requiring pricing claims be reconciled against `website/worker/billing.ts` before sending.

**Verify:**
```bash
grep -rn '\b63\b' docs/marketing/ | grep -i 'mcp\|tool'      # must be empty
grep -rn '40% recurring\|99+/mo enterprise' docs/           # must be empty
```

---

### C-17 — `website/TODO.md` describes a checkout state that no longer exists

**Claim A (TODO):**
> "Display the **planned** US$9.99 monthly subscription and **planned** access-key delivery **without implying checkout … is ready**."

Evidence: `website/TODO.md:9`; also `:10` — "The sandbox and one-time-payment scaffold exist; subscription lifecycle, a frontend checkout action, key issuance and delivery … remain open."

**Claim B (shipped):** a checkout handler exists (`billing.ts:1089` `handleCreateCheckout`), key issuance exists (`:450`), delivery exists (`EMAIL` binding + `email_sent_at`), and the frontend action exists (`Home.tsx:1939` `POST /api/billing/checkout`).

**Who sees it:** anyone planning work from the TODO, who will re-scope four completed items.

**Cost if unfixed:** wasted engineering time — and worse, the file's "planned / not ready" framing makes the team believe the funnel is unimplemented when it is implemented *and wrong* (C-01). That misdiagnosis is very likely how C-01 survived this long.

**Remedy:** mark `:9` done, rewrite `:10` to match reality, and add a pointer to this document for the open contradictions.

---

### C-18 — The marketing plan asserts "Stripe billing that works"

**Claim A (plan):**
> "…and **Stripe billing that works**."

Evidence: `docs/superpowers/plans/2026-12-04-hollow-30-day-marketing-plan.md:8` (Verdict up front: "…and **Stripe billing that works**.").

**Claim B (this document):** billing charges the wrong amount (C-01), the issued key is rejected by one UI (C-02), and sales are disabled in config (C-06).

**Cost if unfixed:** the 30-day plan schedules instrumentation for Day 4 and paid search for Day 22. A purchase event that records $9.99 while Stripe takes $19.99 corrupts every CAC number the plan is built to produce.

**Remedy:** amend that sentence to reference this document, and gate the plan's Day 4 and Day 22 steps on C-01→C-04 being closed.

---

### C-19 — The internal copy rule already bans the live H1, and nothing enforces it

**Claim A (internal rule):**
> "'Undetectable' / 'guaranteed bypass' — say 'coherent', 'audited'"

Evidence: `docs/marketing/FEATURE-LIST.md:144,147`.

**Claim B (shipped H1):** "**Undetectable** Autonomous AI Browser" (`Home.tsx:2117`).

**Cost if unfixed:** the rule exists and was ignored, which means it will be ignored again after C-05 is fixed by hand.

**Remedy:** C-05 fixes the instance; this fixes the class. Turn `FEATURE-LIST.md:147` into a test — fail CI when `undetectable` appears in `website/client/src` or `website/shared` outside the Terms negation.

---

## 5. P3 — Housekeeping

| ID | Contradiction | Evidence | Remedy |
|---|---|---|---|
| **C-20** | `website/dist/` is a stale build served to nobody, but the "Undetectable" headline is still in it | `website/dist/public/index.html:159`, `document-shell.html:160`; `git ls-files website/dist` → 0 files (untracked, gitignored) | Delete the directory, or add it to `.gitignore` explicitly and never read it as truth. It is not deployed from git, so it only misleads greps. |
| **C-21** | `docs/marketing/social/reels/stark-groove-README.md` uses "63" for a *timing* value in a shot table | `:12` (`\| 00 \| 0.00–2.10 \| intro brand card \| 63 \|`) | Not a tool count — leave it, but add a comment so the next global 63→70 sweep does not corrupt a timestamp. This is a caution, not a defect. |
| **C-22** | Two website implementations with the same job | `website/worker/billing.ts` (1999, `mode: payment`) and `website/server/purchase.ts:13,80` ("one-time card checkout is scaffolded; **subscriptions are not implemented**", `mode: "payment"`) | Confirm which one serves `hollowbrowser.com` and delete the other, so C-01 cannot be "fixed" in the file that is not deployed. |

---

## 6. Remediation sequence

The order is not arbitrary. Each step removes a contradiction that would otherwise invalidate the verification of the next.

| Step | Fix | Why it must be this early | Effort |
|---|---|---|---|
| **1** | **C-01** — decide subscription vs one-off, and make worker + site agree | Every downstream number (CAC, LTV, analytics, Terms) is computed from this decision. Deciding late means redoing all of it. | 2–4 h + a Stripe dashboard change |
| **2** | **C-06** — make the buy button read `salesEnabled` | Until the CTA is honest, step 1 cannot be tested end-to-end without editing config. | 1–2 h |
| **3** | **C-02 + C-04** — delete the duplicated Preferences licence flow | Closes three contradictions at once (C-02, C-03, C-04) and leaves one code path to test. | 2–3 h |
| **4** | **C-03** — remove `hollow.dev` | Trivial once step 3 lands, because the strings leave with the section. | 15 min |
| **5** | End-to-end purchase test: pay → email → activate → verify | The only proof steps 1–4 worked. Real card in test mode, real inbox, clean profile. | 1 h |
| **6** | **C-05** — replace the H1 on all three surfaces | Blocks paid acquisition entirely; must land before any ad spend. | 30 min + a copy decision |
| **7** | **C-07 + C-08** — state the trial; make cancellation claims true | Together these turn the pricing page from a liability into the funnel's strongest step. | 1 h |
| **8** | **C-10 + C-11 + C-12** — fix every published count and invented tier | All three are one grep each, and all three are what a technical buyer checks first. | 45 min |
| **9** | **C-09 + C-13** — mark the Engine in-development; remove iPhone claims | Honesty about what is not shipped is the cheapest credibility available. | 45 min |
| **10** | **C-15 → C-22** — docs, TODO, dead code, stale build | Cleanup last, so the docs are written against a fixed target. | 2 h |
| **11** | Add the CI lints (C-14, C-19) | The only step that stops this document being needed again in three months. | 2 h |

**Total: roughly two days of work.** One of those days is C-01, and it is a decision before it is code.

---

## 7. Definition of done

The contradiction set is closed when all of the following hold. Each is a command or a click, not a judgement call.

```bash
# 1. One price model everywhere
grep -rn 'ONE_TIME_UNIT_AMOUNT' website/ | grep -v test      # empty, or every site string says "once"
grep -rn 'mode: "payment"' website/ | grep -v test           # empty if subscriptions win

# 2. One key format
grep -rn 'hlw_lic' apps/ website/ docs/ | grep -v node_modules   # empty

# 3. No phantom host
grep -rn 'hollow\.dev' apps/ crates/ website/ | grep -v node_modules   # empty

# 4. One licence persistence path
grep -rn 'StoredLicenseSession' apps/                        # empty

# 5. No banned claims
grep -rniE 'undetectable|undetected' website/client/src website/shared  # only Terms/FAQ negations
grep -rniE 'Pro or Team|Hollow Pro' apps/ website/ | grep -v node_modules   # empty

# 6. No phantom trial denial
grep -rn 'no free plan' website/                             # empty

# 7. Counts that match the code
grep -c 'check: "' apps/HollowApp/Sources/HollowApp/FingerprintView.swift   # equals the site's number: 38
grep -c '^    #\[tool\]' crates/api/src/mcp/mod.rs                          # equals the site's number: 70

# 8. Stale marketing copy purged
grep -rn '\b63\b' docs/marketing/ | grep -i 'mcp\|tool'      # empty
grep -rn '40% recurring\|99+/mo enterprise' docs/            # empty
```

**Plus one human check no grep can replace:** buy the product with a real card in test mode from a clean Mac profile. Compare the amount on the site to the amount on the Stripe page to the amount on the receipt. Confirm the emailed key activates the app on first paste, and that the licence survives a restart, a relaunch, and a Preferences visit. If that holds, this document is done.

---

## 8. Index

| ID | Severity | Contradiction | One-line remedy |
|---|---|---|---|
| C-01 | **P0** | Site sells $9.99/mo; worker charges $19.99 once | Pick one model, delete the other, fix the analytics value |
| C-02 | **P0** | Server issues `HLW-`; one UI demands `hlw_lic_` | Delete the `hlw_lic_` path |
| C-03 | **P0** | Preferences calls `hollow.dev`, not the product's domain | Delete the duplicate endpoint |
| C-04 | **P0** | Two schemas share `license-session.json` | Delete `StoredLicenseSession` and the Preferences section |
| C-05 | P1 | H1 says "Undetectable"; the Terms deny it | New H1 on all 3 surfaces |
| C-06 | P1 | Sales disabled in config; buy button always shown | CTA reads `/api/billing/config` |
| C-07 | P1 | "No free plan"; a 2-day trial ships | Say the trial |
| C-08 | P1 | Advertises a Billing Portal a one-off licence cannot have | Resolved by C-01, or delete the claims |
| C-09 | P1 | Hollow Engine sold as available; no binary ships | Mark in-development, disable the option |
| C-10 | P1 | "27-point inspector"; app and docs ship 38 | Say 38, derive the number |
| C-11 | P1 | "48 presets" label over a 78-item catalog | Label from `catalog.count` |
| C-12 | P1 | App invents "Pro or Team" tiers nobody sells | Delete the tier names |
| C-13 | P1 | iPhone Face ID marketed; no iOS download | Remove, or ship TestFlight |
| C-14 | P2 | Two licence systems in one app | Root cause of C-02/03/04; add a CI lint |
| C-15 | P2 | `USER-GUIDE.md` documents the wrong sidebar | Rewrite §2 from `ContentView.swift` |
| C-16 | P2 | Marketing docs sell 63 tools, a 40% partner deal, a $99 tier | Purge and re-baseline |
| C-17 | P2 | `website/TODO.md` says checkout is unbuilt | It is built — and wrong; update |
| C-18 | P2 | Marketing plan claims "Stripe billing that works" | Gate the plan on C-01→C-04 |
| C-19 | P2 | Internal copy rule bans the live H1; unenforced | Turn the rule into a test |
| C-20 | P3 | Stale `website/dist/` still carries "Undetectable" | Delete; never read it as truth |
| C-21 | P3 | "63" in a reels shot table is a timestamp, not a tool count | Leave it; annotate |
| C-22 | P3 | Two website implementations, both one-off | Confirm the deployed one; delete the other |

---

**The short version:** fix C-01 through C-04 before spending a dollar on acquisition. A funnel that charges the wrong amount and issues a key the app rejects is not a marketing problem, and none of the 30-day plan's distribution work will survive it.
