# Hollow companion website

A promotional website for Hollow's macOS browser workspace. It uses real, offline-state macOS app captures and a custom orbital hero. The site describes the product as **in early access**.

## What the site offers today

- **macOS:** Developer ID signed macOS disk image (`/downloads/Hollow-macOS.dmg`, with `/downloads/Hollow-macOS.zip` also retained in the `hollow-downloads` R2 bucket and routed by `worker/index.ts`), built for Apple silicon.
- **Windows:** "coming later". The Windows client (`apps/HollowWindows`) can't run the Hollow service yet, so the page offers no Windows download and the worker no longer routes `/downloads/Hollow-Windows-x64.zip` (it returns 404 after the next deploy). The archive itself may still be in R2; removing it is an owner decision.
- **Early access:** `client/src/components/EarlyAccessForm.tsx` is a name-and-email form, switched off with `EARLY_ACCESS_FORM_ENABLED = false` until a backend for sign-ups is chosen (see the TODO in that file).
- **Numbers on the page** (MCP tools, blueprints, checks) must match the product. The operator MCP server exposes 70 tools. In-profile agents (Grok Build, Claude, Codex, OpenCode) use the 12-tool worker and do not receive the operator catalog. The hardware catalog ships 48 Chrome 146 blueprints + 30 crowd-blending presets (78 total), and Coherence Audits enforce 4 pillars / 10 gates.
- Production builds don't include the dev-only `data-loc` source-path attributes (`jsxLocPlugin` runs only in `vite dev`).

## Development

The website lives in its own directory, separate from the Hollow application. It uses React, Express, tRPC, Drizzle and the Manus-managed database. The managed Preview runs `HOST=127.0.0.1 pnpm dev` on the session's assigned port; `pnpm build` creates the production bundle. `pnpm check` runs TypeScript checks and `pnpm test` runs the tests. Apply committed migrations with `pnpm db:migrate`; development and published instances share the managed database, so review schema changes carefully.

Managed assets use the returned `/manus-storage/` paths. The platform resolves them in Cloud Preview and publication; the existing development-only storage proxy supplies them to local Preview. Public homepage content and metadata are present in the initial HTML, and `/orders` carries a noindex response header.

The website itself uses the genuine Hollow app icon. The Manus project-logo metadata uses an unsigned QuickChart URL that renders a simplified version of its seven-hexagon mark; it depends on that external service and can be replaced with an owner-controlled public HTTPS icon URL in `app.config.ts`.

## Purchase and release boundary

Purchase is intentionally **unavailable**. The owner has specified a planned subscription of **US$9.99 per month** and an access key after purchase, but subscription checkout and key issuance, delivery and enforcement are not implemented. Release date, distribution, cancellation and other terms remain unconfirmed. The client does not provide an active checkout button. `SALES_RELEASE_READY` is hard-coded to `false` in `server/purchase.ts`, independently of environment configuration.

The Stripe test integration is enabled but unclaimed. A managed test webhook was connected to a temporary Cloud Preview and an invalid signature was rejected, but no genuine Stripe event or end-to-end checkout was tested; local development does not itself receive that webhook. The code includes a server-side one-time Checkout-session scaffold, a signature-verified webhook endpoint, a buyer-linked purchase table, a processed-event table, and a private purchase-history view. The webhook records confirmed payments with **fulfilment pending**; it does not deliver a download, access key or entitlement. Checkout is not ready for a real buyer. Subscription checkout, recurring access management and refund-state synchronization are not implemented. The managed webhook does not subscribe to `invoice.paid` or `invoice.payment_failed`, so subscription design must account for that limitation rather than assume those events are received.

Before accepting payments, the owner and developer must:

1. Confirm the release readiness of Hollow, legal and cancellation terms, distribution and the access-key issuance, delivery, enforcement and rotation method; implement and test fulfilment before any sale.
2. Implement and test subscription Checkout and recurring entitlement lifecycle, including the managed webhook event limitation; finish the front-end initiation and show accurate terms. Implement refund-state synchronization and validate the Stripe currency's minor-unit rules.
3. Claim the Stripe sandbox in the website's Integrations settings. When testing resumes, verify the managed test webhook is connected to the current approved Cloud Preview through the supported integration flow; do not manually enter a signing secret.
4. Run controlled end-to-end test payments, signature checks, duplicate and out-of-order event deliveries, buyer isolation, rejected and cancelled payments, fulfillment, recovery and purchase-history tests. Local unit tests do not replace those checks.
5. Set a real public origin and confirmed Stripe Price ID through the appropriate protected configuration, review the sales gate in code, configure live Stripe credentials through the owner's Dashboard, and complete the platform's publication and webhook steps. Do not enable sales merely by changing an environment variable.

The existing Hollow production-readiness assessment lists security and distribution blockers that a website or a checkout integration does not resolve. Do not market this revision as production-ready until those gates are addressed.
