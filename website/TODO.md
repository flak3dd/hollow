# Hollow website outcomes

Status as of 5 December 2026. Goals are written to match what ships; see `README.md` for the facts behind them.

- [x] A distinctive homepage in the Midnight Atlas visual direction (deep navy, electric indigo, orbital forms, editorial layout) that introduces Hollow without unverified security guarantees.
- [x] Lead with what can be verified: the hero is "Separate browser profiles you can actually verify." No "undetectable", guaranteed-anonymity, or guaranteed-evasion claims anywhere on the site; diagnostic checks are described as diagnostics.
- [x] Explain the shipped browser-profile, geo-identity, proxy, cookie, and fingerprint controls accurately, describing only supported cookie operations.
- [x] Product numbers come from one place (`shared/productFacts.ts`: 76 MCP tools, 53 validator checks, 48 + 30 presets, 7-day trial) and are tested against the Rust and Swift sources.
- [x] Pages for automation (four-tier harness, steering, team runs, batches, schedules, approval gates), integrations (MCP, local API, CLI, models, tunnels), self-hosting (`hollow-node`, Docker), download (per-platform status), and pricing.
- [x] Product gallery uses genuine, clearly labelled Hollow macOS screenshots; the unreferenced AI-generated image was removed from `client/public`.
- [x] Windows and iOS are on the site with honest status: Windows is a developer preview built from source with no download; the iOS companion pairs over an HTTPS tunnel and is not on the App Store or TestFlight. Neither is sold separately.
- [x] The macOS download is described as Developer ID signed but not yet notarized, with the Open Anyway steps.
- [x] Live Stripe subscription checkout at US$9.99 a month with automatic tax, Access Key on the confirmation page and by email, Billing Portal cancellation, and a 7-day card-free trial recorded per device.
- [ ] Live webhook end-to-end tests: duplicate and out-of-order deliveries, buyer isolation, rejected and cancelled payments, recovery. The managed webhook does not subscribe to `invoice.paid` / `invoice.payment_failed`, so renewal handling must not assume those events.
- [ ] Refund-state synchronization from Stripe to licences.
- [ ] Notarize the public DMG (`just notarize`) and then drop the Open Anyway steps.
- [ ] New captures for the harness, team runs, MCP installer, `hollow-node status`, iOS pairing, and the Windows preview (the old media mirror `~/hollow-marketing-media-2026-11-28/` is not on disk).
- [ ] Interactive keyboard, VoiceOver, contrast, and real-device testing.
- [ ] Remove the unused Manus tRPC/OAuth server scaffolding once the Cloudflare worker owns every route.
