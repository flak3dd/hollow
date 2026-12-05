/**
 * Product numbers the website quotes. Each one is checked against the repo by
 * `server/productFacts.test.ts`, so a change in the Rust or Swift sources
 * fails the website tests until the copy is updated.
 */
export const PRODUCT_FACTS = {
  /** `#[tool]` registrations in `crates/api/src/mcp/mod.rs` (what `hollow-mcp` exposes). */
  mcpTools: 76,
  /** Restricted worker view in `crates/api/src/mcp/worker.rs` (10 names shared with the operator server). */
  mcpWorkerTools: 14,
  /** Distinct `Finding::new` check ids in `crates/validator/src`. */
  validatorChecks: 53,
  /** Chrome 146 hardware blueprints in the catalog. */
  blueprints: 48,
  /** Crowd-blending presets in the catalog. */
  crowdPresets: 30,
  /** Card-free trial length. Must match `TRIAL_DAYS` in the worker and `TrialPolicy.trialDays` in the app. */
  trialDays: 7,
  /** Monthly subscription in US cents. Must match `SUBSCRIPTION_UNIT_AMOUNT` in the worker. */
  priceCents: 999,
  priceLabel: "US$9.99",
  loopbackApi: "127.0.0.1:8787",
} as const;

export const GITHUB_REPO_URL = "https://github.com/flak3dd/hollow";
export const GITHUB_DOCS_URL = `${GITHUB_REPO_URL}/tree/main/docs`;
export const X_URL = "https://x.com/hollowbrowser";
