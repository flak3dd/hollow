# Task Recipes — AI Automation Preset Guide

> **40 things to automate in Hollow**, organized by **8 verb-first families**.
> Every recipe is a plain prompt plus a settings prelude (`closure_tier`, `input_realism`, `requires`, `expect_confirm`, `proofs`) that maps directly onto Hollow's standard `TaskSpec` — no special "recipe mode" to learn or escape. Pick a recipe, edit `{placeholders}`, and run.

---

## How Task Recipes work

1. **Verb-first grammar** — Eight verbs tell you immediately what the agent does: **Fill**, **Watch**, **Keep**, **Verify**, **Buy**, **Publish**, **Tend**, and **Gather**.
2. **Progressive disclosure** — In the app (`Profile → Agent → Recipes`), you only see one level at a time: **8 verb chips → 5 recipes → 1 detail pane**, plus instant search by verb or noun (`"watch prices"`, `"fill forms"`, `"buy checkout"`).
3. **Honest autonomy up front** — Recipes that touch money, credentials, submissions, or public posts display a human-confirm badge (`👤`) and name the exact step they pause on (`expect_confirm`), pairing automatically with `closure_tier: human_gate`.
4. **Degrades to plain text** — Tapping **Use Recipe** drops the prompt into the task box and applies the suggested `TaskSpec` settings. Edit anything freely before pressing **Run**.

| Verb | Family | Hollow features paired |
| --- | --- | --- |
| **Fill** | Data Entry & Form Handling | Staged fields (`StageFills`), `@vault` credentials, `input_realism: natural_seeded` |
| **Watch** | Data Extraction & Monitoring | Recurring schedules, `result_json` proofs, `claim_schema` Read≠Act, Extract decisions |
| **Keep** | Account & Session Management | `@vault` with live TOTP, staged cookie jars, 2FA pause/resume (`human_gate: two_factor`) |
| **Verify** | Testing & Quality Assurance | Completion proofs + self-correction, validator coherence gates |
| **Buy** | E-commerce & Transactions | Risk tiers — HighStakesCommit phrases (`pay now` / `place order`) → `closure_tier: human_gate` |
| **Publish** | Content & Publishing | Upload sandbox (`task-uploads/`), bulk media staging |
| **Tend** | Administrative & Repetitive Workflows | Recurring schedules, idempotency keys, fleet batches |
| **Gather** | Research & Aggregation | `claim_schema` isolation, batch orchestration across profiles, JSON/CSV export |

---

## 1. Fill — Data Entry & Form Handling

*Staged fields (`StageFills`), `@vault` credentials, and `input_realism: natural_seeded`.*

### 1.1 Multi-step web form `👤`
> Fill a multi-page form using natural typing and stop before submit.

- **Prompt:** `Open {url} and fill out the form using these details: {fields}. Use @vault secrets for any personal or contact fields. Pause for my review right before clicking Submit.`
- **Prelude:** `closure_tier: human_gate` · `input_realism: natural_seeded` · `requires: vault:profile` · **Confirms:** the final Submit button · **Proof:** `page_text_excludes:required field`

### 1.2 Job application & resume `👤`
> Complete an ATS application and attach your staged resume PDF.

- **Prompt:** `On {job_url}, complete the application for {role} using @vault:candidate contact details and attach the staged resume file from task-uploads/. Answer screening questions truthfully from {notes} and pause before final submission.`
- **Prelude:** `closure_tier: human_gate` · `input_realism: natural_seeded` · `requires: vault:candidate, uploads` · **Confirms:** submitting the application · **Proof:** `page_text_contains:application`

### 1.3 CRM lead entry
> Enter new contacts into a CRM without creating duplicate records.

- **Prompt:** `In {crm_url}, search first to verify each contact does not already exist, then add these leads: {leads}. Return a JSON summary of created vs skipped records.`
- **Prelude:** `closure_tier: skim` · `input_realism: natural_seeded` · `requires: vault:crm` · **Proof:** `result_json:created,skipped`

### 1.4 Expense & receipt upload `👤`
> Log an expense line item and attach the receipt from uploads.

- **Prompt:** `Open {expense_portal}, create a new expense for {merchant} ({amount} on {date}, category {category}), attach the receipt from task-uploads/, and pause before submitting for approval.`
- **Prelude:** `closure_tier: human_gate` · `input_realism: natural_seeded` · `requires: vault:expenses, uploads` · **Confirms:** submitting the expense report · **Proof:** `selector_absent:.error`

### 1.5 Support or refund request
> Open a structured support ticket with order details and evidence.

- **Prompt:** `Go to {support_url}, open a new ticket under {category} for reference {order_or_id}, explain {issue}, attach any staged screenshots from task-uploads/, and return the ticket number.`
- **Prelude:** `closure_tier: skim` · `input_realism: natural_seeded` · `requires: vault:account` · **Proof:** `result_json:ticket_id,status`

---

## 2. Watch — Data Extraction & Monitoring

*Recurring schedules, `result_json` completion proofs, `claim_schema` Read≠Act, and Extract decisions.*

### 2.1 Price & stock tracker
> Check a product page for live price, availability, and seller.

- **Prompt:** `Open {product_url} and extract the exact product title, current price, currency, in-stock status, and seller name. Return structured JSON without adding anything to cart.`
- **Prelude:** `closure_tier: auto` · `input_realism: profile_default` · **Proof:** `result_json:title,price,in_stock`

### 2.2 Pricing page diff
> Capture every plan tier, monthly price, and feature highlight.

- **Prompt:** `Visit {pricing_url}, toggle between monthly and annual billing if present, and extract every plan name, price, and bullet list as structured JSON.`
- **Prelude:** `closure_tier: auto` · `input_realism: profile_default` · **Proof:** `result_json:plans,captured_at`

### 2.3 Appointment slot monitor
> Check a booking calendar for the earliest open time slots.

- **Prompt:** `Open {booking_url}, select service {service} at {location}, inspect the next {days} days of availability, and return every open date and time as JSON. Do not book yet.`
- **Prelude:** `closure_tier: auto` · `input_realism: natural_seeded` · **Proof:** `result_json:slots,checked_range`

### 2.4 Portal KPI snapshot
> Sign in to a dashboard and read today's headline metrics.

- **Prompt:** `Open {dashboard_url}, sign in if needed using @vault:{alias}, wait for charts to finish loading, and extract {metrics} for {date_range} as structured JSON.`
- **Prelude:** `closure_tier: auto` · `input_realism: profile_default` · `requires: vault:login` · **Proof:** `result_json:metrics,as_of`

### 2.5 New listing feed scan
> Scan a filtered search results page for newly posted items.

- **Prompt:** `Open {search_url}, sort by newest first, filter by {criteria}, and extract the top {count} listings with title, price, location, posted time, and direct URL as JSON.`
- **Prelude:** `closure_tier: auto` · `input_realism: profile_default` · **Proof:** `result_json:listings`

---

## 3. Keep — Account & Session Management

*`@vault` with live TOTP, staged cookie jars, and 2FA pause/resume (`human_gate: two_factor`).*

### 3.1 Sign in & keep session alive `👤`
> Authenticate with vault TOTP and confirm the session cookie is live.

- **Prompt:** `Open {login_url}. If signed out, log in using @vault:{alias} (including live TOTP if prompted) and pause if an SMS or email code is required. Confirm the dashboard loads cleanly.`
- **Prelude:** `closure_tier: human_gate` · `input_realism: natural_seeded` · `requires: vault:login, vault:totp` · **Confirms:** SMS/email 2FA or CAPTCHA if prompted · **Proof:** `page_text_excludes:Sign in`

### 3.2 Cookie & login health check
> Verify an account is still authenticated without mutating state.

- **Prompt:** `Navigate to {account_url} and verify whether the profile is currently signed in as {expected_user}. Report active session status and any security prompts as JSON.`
- **Prelude:** `closure_tier: auto` · `input_realism: profile_default` · **Proof:** `result_json:authenticated,account`

### 3.3 Rotate account password `👤`
> Update an account password under human confirmation at save.

- **Prompt:** `Open {security_url}, navigate to password settings, fill the current password from @vault:{alias} and the new password from @vault:{new_alias}, then pause for my confirmation before saving.`
- **Prelude:** `closure_tier: human_gate` · `input_realism: natural_seeded` · `requires: vault:login` · **Confirms:** saving the new password · **Proof:** `page_text_excludes:incorrect`

### 3.4 Sync notification settings
> Standardize email and alert toggles on an account preferences page.

- **Prompt:** `Open {prefs_url}, enable {enable_alerts}, disable {disable_alerts}, save preferences, and confirm the saved toggles match.`
- **Prelude:** `closure_tier: skim` · `input_realism: natural_seeded` · `requires: vault:login` · **Proof:** `page_text_excludes:error`

### 3.5 Organic browsing warmup
> Browse a shortlist of everyday sites naturally to season profile cookies.

- **Prompt:** `Visit {sites} one by one, scroll naturally through a couple of articles or listings on each site, accept standard cookie banners, and leave the profile on {final_url}.`
- **Prelude:** `closure_tier: auto` · `input_realism: natural_seeded` · **Proof:** `page_text_excludes:Access Denied`

---

## 4. Verify — Testing & Quality Assurance

*Completion proofs + self-correction, and Hollow's validator coherence gates.*

### 4.1 Fingerprint & egress check
> Confirm proxy IP, timezone, UA, and WebGL renderer agree.

- **Prompt:** `Open https://ipinfo.io/json to record the egress IP, country, and timezone, then open https://amiunique.org/fingerprint and report platform, user agent, languages, and WebGL renderer as JSON.`
- **Prelude:** `closure_tier: auto` · `input_realism: profile_default` · **Proof:** `result_json:ip,timezone,webgl_renderer`

### 4.2 End-to-end signup QA
> Walk a staging signup flow and catch console or UI failures.

- **Prompt:** `Open {staging_url}, complete the signup flow with test identity {test_email}, verify the onboarding screen renders without error banners, and return pass/fail per step as JSON.`
- **Prelude:** `closure_tier: auto` · `input_realism: natural_seeded` · **Proofs:** `selector_absent:.error`, `result_json:passed,steps`

### 4.3 Checkout flow dry run `👤`
> Test cart, shipping, and promo codes up to payment without paying.

- **Prompt:** `On {staging_store_url}, add {sku} to cart, apply promo code {code}, verify tax and shipping totals match {expected_total}, and stop right before the payment submit button.`
- **Prelude:** `closure_tier: human_gate` · `input_realism: profile_default` · **Confirms:** stopping before any real payment · **Proof:** `result_json:subtotal,discount,total`

### 4.4 Broken links & page audit
> Check every primary navigation link and CTA for 404s or blank pages.

- **Prompt:** `Open {site_url}, collect the main header and footer links, visit up to {limit} pages, and report any HTTP errors, empty states, or broken images as JSON.`
- **Prelude:** `closure_tier: auto` · `input_realism: instant` · **Proof:** `result_json:checked,broken`

### 4.5 Geo currency & locale QA
> Verify a storefront renders the expected language and local currency.

- **Prompt:** `Open {site_url} and verify the detected country, displayed currency symbol, language, and shipping notice match {expected_region}. Return observed values and any mismatches as JSON.`
- **Prelude:** `closure_tier: auto` · `input_realism: profile_default` · **Proof:** `result_json:region,currency,matches`

---

## 5. Buy — E-commerce & Transactions

*Risk tiers — HighStakesCommit phrases (`pay now` / `place order`) paired with `closure_tier: human_gate`.*

### 5.1 Cart & checkout `👤`
> Add items and check out — you confirm the payment step.

- **Prompt:** `On {site}, add {items} to the cart and proceed to checkout. Fill delivery and payment from @vault:payment secrets. Pause for my confirmation before submitting the payment.`
- **Prelude:** `closure_tier: human_gate` · `input_realism: natural_seeded` · `requires: vault:payment` · **Confirms:** the final Pay button · **Proof:** `url_matches:*order-confirmed*`

### 5.2 Restock grab & checkout `👤`
> Check item stock, select size/variant, and pause right at Place Order.

- **Prompt:** `Open {product_url}, select variant {variant} if in stock, proceed straight to checkout with @vault:shipping and @vault:payment, verify total is under {max_price}, and pause before placing the order.`
- **Prelude:** `closure_tier: human_gate` · `input_realism: natural_seeded` · `requires: vault:shipping, vault:payment` · **Confirms:** the Place Order button · **Proof:** `page_text_excludes:Out of stock`

### 5.3 Flight or hotel booking `👤`
> Select itinerary, fill passenger details, and hold at payment.

- **Prompt:** `On {travel_site}, search {route_or_hotel} for {dates}, pick the best option under {budget} with {preferences}, fill traveler details from @vault:traveler, and pause before paying.`
- **Prelude:** `closure_tier: human_gate` · `input_realism: natural_seeded` · `requires: vault:traveler, vault:payment` · **Confirms:** final booking & card charge · **Proof:** `result_json:itinerary,total_price`

### 5.4 Cart total & coupon test
> Test promo codes in the cart and keep whichever gives the lowest total.

- **Prompt:** `On {site}, add {items} to the cart, open the cart summary, try promo codes {codes}, keep the code with the lowest total, and report the final breakdown without checking out.`
- **Prelude:** `closure_tier: skim` · `input_realism: natural_seeded` · **Proof:** `result_json:best_code,final_total`

### 5.5 Upgrade or cancel plan `👤`
> Navigate billing settings to switch or cancel a plan — you confirm.

- **Prompt:** `Open {billing_url}, sign in via @vault:{alias} if needed, navigate to plan management, select {target_action}, review any proration or end date, and pause for my confirmation before applying.`
- **Prelude:** `closure_tier: human_gate` · `input_realism: natural_seeded` · `requires: vault:login` · **Confirms:** confirming the billing change · **Proof:** `page_text_excludes:payment failed`

---

## 6. Publish — Content & Publishing

*Upload sandbox (`task-uploads/`) and bulk media staging.*

### 6.1 Draft & publish social post `👤`
> Compose a post with staged media and confirm right before publishing.

- **Prompt:** `Open {platform_url}, create a new post with copy: "{copy}", attach staged media from task-uploads/, add alt text "{alt_text}", and pause for my review before clicking Post.`
- **Prelude:** `closure_tier: human_gate` · `input_realism: natural_seeded` · `requires: vault:social, uploads` · **Confirms:** clicking Post / Publish · **Proof:** `page_text_excludes:failed to upload`

### 6.2 CMS draft & SEO metadata
> Paste a Markdown article into a CMS with cover image and meta tags.

- **Prompt:** `Open {cms_url}, create a new draft titled "{title}", populate body content from {body_or_summary}, upload the cover image from task-uploads/, set slug "{slug}" and meta description "{meta}", and save as draft.`
- **Prelude:** `closure_tier: skim` · `input_realism: natural_seeded` · `requires: vault:cms, uploads` · **Proof:** `page_text_contains:Draft`

### 6.3 Marketplace product listing `👤`
> Upload product photos, specs, and price — you approve going live.

- **Prompt:** `On {marketplace_url}, start a new listing for "{item_title}" priced at {price} in category {category}, upload photos from task-uploads/, fill description "{description}", and pause before publishing live.`
- **Prelude:** `closure_tier: human_gate` · `input_realism: natural_seeded` · `requires: vault:seller, uploads` · **Confirms:** publishing the listing live · **Proof:** `selector_absent:.upload-error`

### 6.4 Video upload & chapters
> Upload a staged video with title, thumbnail, and visibility set to Unlisted.

- **Prompt:** `Open {studio_url}, upload the video and thumbnail from task-uploads/, set title "{title}", description "{description}", visibility Unlisted, wait for processing to start, and return the draft video URL.`
- **Prelude:** `closure_tier: skim` · `input_realism: profile_default` · `requires: vault:creator, uploads` · **Proof:** `result_json:video_url,visibility`

### 6.5 Release notes & asset upload `👤`
> Draft a release entry with changelog notes and staged binaries.

- **Prompt:** `Open {releases_url}, create a draft release for tag {version} with notes "{changelog}", attach staged release files from task-uploads/, and pause before clicking Publish release.`
- **Prelude:** `closure_tier: human_gate` · `input_realism: profile_default` · `requires: vault:git, uploads` · **Confirms:** clicking Publish release · **Proof:** `page_text_contains:draft`

---

## 7. Tend — Administrative & Repetitive Workflows

*Recurring schedules, idempotency keys, and fleet batches.*

### 7.1 Monthly invoice collector
> Open a billing portal and gather every invoice for a date range.

- **Prompt:** `Open {billing_url}, sign in via @vault:{alias} if required, open billing history for {month_or_range}, download each PDF invoice, and return a JSON table of invoice IDs, dates, and totals.`
- **Prelude:** `closure_tier: auto` · `input_realism: profile_default` · `requires: vault:login` · **Proof:** `result_json:invoices`

### 7.2 Inbox or queue triage
> Label, categorize, and summarize unread items without deleting anything.

- **Prompt:** `Open {queue_url}, inspect the top {count} unread threads, apply labels based on {rules}, and return a prioritized summary JSON. Do not delete or send replies.`
- **Prelude:** `closure_tier: skim` · `input_realism: natural_seeded` · `requires: vault:login` · **Proof:** `result_json:triaged,urgent`

### 7.3 Daily status or timesheet check-in
> Log a recurring check-in or timesheet entry and verify confirmation.

- **Prompt:** `Open {portal_url}, navigate to {section}, record today's entry ({entry_details}), pause for confirmation if already submitted or editable, and confirm the saved status.`
- **Prelude:** `closure_tier: skim` · `input_realism: natural_seeded` · `requires: vault:login` · **Proof:** `page_text_excludes:failed`

### 7.4 Scheduled portal CSV export
> Trigger a filtered report export from a SaaS admin panel.

- **Prompt:** `Open {admin_url}, filter {report_name} for {date_range}, trigger the CSV/JSON export, wait for download readiness, and report the exported row count and filename.`
- **Prelude:** `closure_tier: auto` · `input_realism: profile_default` · `requires: vault:admin` · **Proof:** `result_json:report,rows`

### 7.5 Approve & renew pending items `👤`
> Review pending requests or expiring items and confirm before actioning.

- **Prompt:** `Open {portal_url}, list all pending or expiring items matching {filter}, prepare renewal or approval actions for each, and pause for my confirmation before executing writes.`
- **Prelude:** `closure_tier: human_gate` · `input_realism: natural_seeded` · `requires: vault:admin` · **Confirms:** approving or renewing items · **Proof:** `result_json:pending_count,items`

---

## 8. Gather — Research & Aggregation

*`claim_schema` isolation, batch orchestration across profiles, and JSON/CSV export.*

### 8.1 Multi-site comparison matrix
> Compare specs, pricing, and ratings across several URLs into JSON.

- **Prompt:** `Visit each of these URLs: {urls}. For every item, extract {attributes} cleanly and return a single normalized JSON comparison table plus a 3-bullet verdict.`
- **Prelude:** `closure_tier: auto` · `input_realism: profile_default` · **Proof:** `result_json:items,verdict`

### 8.2 Company & lead brief
> Collect website positioning, team, pricing, and public contact channels.

- **Prompt:** `Research {company_url} (home, about, pricing, blog/careers). Extract company summary, target audience, pricing model, recent announcements, and public contact links as JSON.`
- **Prelude:** `closure_tier: auto` · `input_realism: profile_default` · **Proof:** `result_json:company,summary,links`

### 8.3 Customer review digest
> Aggregate recent reviews into top pros, cons, and recurring complaints.

- **Prompt:** `Open {reviews_url}, read the most recent {count} customer reviews, and return structured JSON with average rating, top 5 praised themes, top 5 pain points, and representative quotes.`
- **Prelude:** `closure_tier: auto` · `input_realism: profile_default` · **Proof:** `result_json:rating,pros,cons`

### 8.4 Directory & catalog scrape
> Paginate a public directory and collect structured entries cleanly.

- **Prompt:** `Open {directory_url}, paginate up to {max_pages} pages for query {query}, and extract each entry's name, category, location, website, and rating into a deduplicated JSON array.`
- **Prelude:** `closure_tier: auto` · `input_realism: natural_seeded` · **Proof:** `result_json:entries,pages_scanned`

### 8.5 Page summary & link index
> Summarize the active page and index every outbound reference link.

- **Prompt:** `On {url_or_active_page}, summarize the core argument in 5 crisp bullets and extract all primary links with anchor text and absolute URLs as JSON.`
- **Prelude:** `closure_tier: auto` · `input_realism: profile_default` · **Proof:** `result_json:summary,links`
