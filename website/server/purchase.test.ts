import { describe, expect, it, vi } from "vitest";
import Stripe from "stripe";
import { buildCheckoutSessionParams, PRODUCT_KEY, purchaseRouter, SALES_RELEASE_READY } from "./purchase";
import { isWellFormedLicenseKey, maskLicenseKey, mintLicenseKey } from "./license";
import { stripeWebhook } from "./stripeWebhook";
import type { TrpcContext } from "./_core/context";
import type { Request, Response } from "express";

vi.mock("./db", () => ({ getDb: vi.fn(async () => null) }));
const user = { id: 42, openId: "buyer", name: "Test buyer", email: "buyer@example.test", loginMethod: "test", role: "user", createdAt: new Date(), updatedAt: new Date(), lastSignedIn: new Date() } as const;
const context = { user, req: {}, res: {} } as unknown as TrpcContext;
function response() { const r = { status: vi.fn(), send: vi.fn(), json: vi.fn() }; r.status.mockReturnValue(r); r.send.mockReturnValue(r); r.json.mockReturnValue(r); return r; }

describe("purchase launch gate", () => {
  it("remains closed even when hypothetical configuration is present", async () => {
    vi.stubEnv("HOLLOW_SALES_ENABLED", "true"); vi.stubEnv("HOLLOW_STRIPE_PRICE_ID", "price_test"); vi.stubEnv("HOLLOW_PUBLIC_ORIGIN", "https://example.test");
    expect(SALES_RELEASE_READY).toBe(false);
    const caller = purchaseRouter.createCaller(context);
    expect((await caller.availability()).available).toBe(false);
    await expect(caller.createCheckout({ browserOrigin: "https://example.test" })).rejects.toThrow("Purchasing is not available yet");
    vi.unstubAllEnvs();
  });
  it("requires an authenticated buyer for checkout and purchase history", async () => {
    const caller = purchaseRouter.createCaller({ ...context, user: null });
    await expect(caller.history()).rejects.toMatchObject({ code: "UNAUTHORIZED" });
    await expect(caller.createCheckout({ browserOrigin: "https://example.test" })).rejects.toMatchObject({ code: "UNAUTHORIZED" });
  });
  it("builds valid Stripe subscription checkout params with 7-day trial under subscription_data", () => {
    const params = buildCheckoutSessionParams(user, "price_test_monthly", "https://example.test");
    expect(params.mode).toBe("subscription");
    expect(params.customer_email).toBe(user.email);
    expect(params.subscription_data?.trial_period_days).toBe(7);
    expect(params.subscription_data?.metadata).toMatchObject({
      user_id: String(user.id),
      product_key: PRODUCT_KEY,
      price_id: "price_test_monthly",
    });
    expect("trial_period_days" in params).toBe(false);
  });
  it("mints and validates hlw_lic_ license keys cleanly", () => {
    const key = mintLicenseKey();
    expect(key.startsWith("hlw_lic_")).toBe(true);
    expect(isWellFormedLicenseKey(key)).toBe(true);
    expect(isWellFormedLicenseKey("invalid_key")).toBe(false);
    expect(maskLicenseKey(key)).toContain("••••••••");
  });
});

describe("Stripe webhook boundary", () => {
  it("rejects an invalid signature before touching the database", async () => {
    vi.stubEnv("STRIPE_SECRET_KEY", "sk_test_example"); vi.stubEnv("STRIPE_WEBHOOK_SECRET", "whsec_example");
    const res = response();
    const req = { body: Buffer.from('{}'), header: () => "not-a-signature" } as unknown as Request;
    await stripeWebhook(req, res as unknown as Response);
    expect(res.status).toHaveBeenCalledWith(400);
    vi.unstubAllEnvs();
  });
  it("does not acknowledge a valid signed event when the database is unavailable", async () => {
    const secret = "whsec_example"; vi.stubEnv("STRIPE_SECRET_KEY", "sk_test_example"); vi.stubEnv("STRIPE_WEBHOOK_SECRET", secret);
    const payload = JSON.stringify({ id: "evt_test", object: "event", type: "payment_intent.payment_failed", data: { object: { id: "pi_test" } } });
    const signature = Stripe.webhooks.generateTestHeaderString({ payload, secret });
    const req = { body: Buffer.from(payload), header: () => signature } as unknown as Request;
    const res = response();
    await stripeWebhook(req, res as unknown as Response);
    expect(res.status).toHaveBeenCalledWith(503);
    vi.unstubAllEnvs();
  });
});
