# Hollow companion website

The marketing and billing site for Hollow at https://hollowbrowser.com. It uses real macOS app captures and a custom orbital hero. Product numbers come from `shared/productFacts.ts`, and `server/productFacts.test.ts` checks them against the Rust and Swift sources.

## Pages

- `/` home, `/automation`, `/integrations`, `/self-host`, `/download`, `/pricing`, `/antidetect-browser-for-mac` (SEO landing page), `/terms`, `/privacy`, and `/orders` (noindex purchase history).
- The five product pages render from one data file (`shared/productPages.ts`) through `client/src/pages/ProductPage.tsx`. The same data builds their crawler fallback HTML in `shared/seo.ts`.

## What the site offers today

- **macOS:** `Hollow-macOS.dmg` (with `Hollow-macOS.zip` also kept in the `hollow-downloads` R2 bucket and routed by `worker/index.ts`), built for Apple silicon. It is signed with a Developer ID certificate but **not notarized** (no stapled ticket, checked 5 December 2026), so the site shows the Open Anyway steps.
- **Windows:** developer preview. `apps/HollowWindows` is built from source (`scripts/build-windows.ps1 -IncludeRustBinaries`) and in CI; the site offers no Windows download and the worker does not route `/downloads/Hollow-Windows-x64.zip`. Re-add that route only when a release-tested build exists.
- **iOS:** companion preview. `apps/HollowiOS` pairs with the Mac app or `hollow-node` over an HTTPS tunnel with a scoped `hlw_tok_` token. It is not on the App Store or TestFlight; the site says so.
- **Leads:** the availability card and the site footer collect a name, email, and optional platform interest through `POST /api/leads` (`EARLY_ACCESS_FORM_ENABLED` is on). On viewports 700px and narrower, an "Email me the Mac download link" control posts to the same endpoint (`source: mobile-download`) and the worker emails the DMG link when the `EMAIL` binding is set. Apply `migrations/0003_leads.sql` before deploying (`wrangler d1 migrations apply hollow-billing --remote`). No new secrets.
- **Numbers on the page** must match the product, and the tests enforce it: `hollow-mcp` exposes **76** MCP tools (the `#[tool]` registrations in `crates/api/src/mcp/mod.rs`; the worker mode is a restricted 14-tool view, not extra tools), the hardware catalog ships 48 Chrome 146 blueprints + 30 crowd-blending presets, the validator emits **53** check ids, Coherence Audits enforce 4 pillars / 10 gates, and the trial is **7 days** with no card in the app, the worker and the copy.
- Production builds don't include the dev-only `data-loc` source-path attributes (`jsxLocPlugin` runs only in `vite dev`).

## Development

The website lives in its own directory, separate from the Hollow application. It uses React, Express, tRPC, Drizzle and the Manus-managed database. The managed Preview runs `HOST=127.0.0.1 pnpm dev` on the session's assigned port; `pnpm build` creates the production bundle. `pnpm check` runs TypeScript checks and `pnpm test` runs the tests. Apply committed migrations with `pnpm db:migrate`; development and published instances share the managed database, so review schema changes carefully.

Managed assets use the returned `/manus-storage/` paths. The platform resolves them in Cloud Preview and publication; the existing development-only storage proxy supplies them to local Preview. Public homepage content and metadata are present in the initial HTML, and `/orders` carries a noindex response header.

The website itself uses the genuine Hollow app icon. The Manus project-logo metadata uses an unsigned QuickChart URL that renders a simplified version of its seven-hexagon mark; it depends on that external service and can be replaced with an owner-controlled public HTTPS icon URL in `app.config.ts`.

## Purchase

Live subscription checkout is **on**. `wrangler.jsonc` sets `HOLLOW_SALES_ENABLED=true`, `HOLLOW_STRIPE_LIVE_MODE=true` and `HOLLOW_BILLING_MODE=subscription`; the worker (`worker/billing.ts`) creates Stripe Checkout sessions at US$9.99 a month with automatic tax, verifies webhooks, mints an Access Key, shows it on the confirmation page and emails it from `access@hollowbrowser.com`, and links to the Stripe Billing Portal. The "Subscribe — US$9.99 / mo" buttons on `/`, `/download` and `/pricing` call `POST /api/billing/checkout` through `client/src/lib/checkout.ts`.

The app's 7-day card-free trial is recorded per device by `POST /api/trial/start` in the `hollow-billing` D1 database, so reinstalling does not restart it.

## Conversion measurement

Purchase and trial events are sent only when the matching Worker values are set. A blank or missing value skips that platform. Checkout, licensing, and trials still succeed. Set secrets with `wrangler secret put` (or as Worker secrets in the Cloudflare dashboard). Do not commit them. No D1 migration is required for this.

| Name                            | Kind              | Used for                                                                                                                                                   |
| ------------------------------- | ----------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `HOLLOW_GA4_MEASUREMENT_ID`     | public id (`G-…`) | GA4 Measurement Protocol, and the browser purchase event on `/orders`                                                                                      |
| `HOLLOW_GA4_API_SECRET`         | secret            | GA4 Measurement Protocol                                                                                                                                   |
| `HOLLOW_META_PIXEL_ID`          | public pixel id   | Meta Conversions API. Must be the same pixel as `META_PIXEL_ID` in `shared/seo.ts` (the pixel already on the site) so the browser and server events dedupe |
| `HOLLOW_META_CAPI_ACCESS_TOKEN` | secret            | Meta Conversions API                                                                                                                                       |
| `HOLLOW_ANALYTICS_EVENT_SECRET` | secret            | HMAC key for Purchase event ids. When unset, ids are still a SHA-256. The checkout session id is never sent.                                               |

When `checkout.session.completed` provisions a Hollow order, the worker sends Purchase to each configured platform. `event_id` is `analyticsEventId` (HMAC of the Stripe Checkout session id when `HOLLOW_ANALYTICS_EVENT_SECRET` is set, otherwise SHA-256). The value is the session `amount_total` in major units and its currency when Stripe sent both, otherwise US$9.99. The confirmation page fires that Purchase once in the browser with the same id (`fbq` `eventID`, and `gtag` when the measurement id is present) so Meta and GA4 can drop the duplicate. A script at the top of `<head>` removes `session_id` from `/orders` before the pixel or Google tag records PageView.

Showing the Access Key or opening the Billing Portal from a checkout return also requires the billing email. The session id in the return URL is not enough.

`POST /api/trial/start` sends Meta `StartTrial` and GA4 `start_trial` only the first time a Mac is recorded. The event id is the stored device hash, not the raw device id.

The older Manus tRPC one-time checkout in `server/purchase.ts` is a separate, unused path: `SALES_RELEASE_READY` stays hard-coded to `false` there. Do not confuse it with the live worker checkout.

The worker handles `invoice.paid` (extends the current period and clears a past-due flag), `invoice.payment_failed` (marks the subscription past due without revoking the key), and `charge.refunded` (revokes the licence on a full refund, including a subscription charge matched by Stripe customer when no payment intent was stored). Handling is idempotent on the Stripe event id in `processed_stripe_events`. The Stripe webhook endpoint must include those event types or they never arrive.

`/orders` has "Email me a billing portal link". The buyer enters their purchase email; the worker looks up the Stripe customer and, when it finds a subscription, emails a Billing Portal session with the existing `EMAIL` binding (`access@hollowbrowser.com`). The HTTP response is the same whether or not that email is on file, and the lookup is rate-limited per IP and per email. Apply `migrations/0002_billing_portal_rate_limits.sql` before deploying (`wrangler d1 migrations apply hollow-billing --remote`). No new secrets: this uses `STRIPE_SECRET_KEY`, `HOLLOW_STRIPE_PORTAL_CONFIG_ID`, and the `EMAIL` binding already used for Access Key mail.

Still open (see `TODO.md`): end-to-end tests of the live webhook against Stripe itself (duplicate and out-of-order deliveries).

The existing Hollow production-readiness assessment lists security and distribution blockers that a website or a checkout integration does not resolve. Do not market this revision as production-ready until those gates are addressed.
