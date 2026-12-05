import Stripe from "stripe";
import { afterEach, describe, expect, it, vi } from "vitest";
import worker, { type Env, type WorkerExecutionContext } from "../worker/index";
import {
  HOLLOW_PRODUCT_KEY,
  type EmailMessageBuilder,
  handleCheckoutStatus,
  handleTrialStart,
  TRIAL_DAYS,
  TRIAL_MS,
} from "../worker/billing";
import { createSqliteD1, tableView } from "./testD1";

// Every Stripe call in this file is mocked; nothing reaches api.stripe.com.
const PRICE = "price_test_onetime_1999";
const WEBHOOK_SECRET = "whsec_test_onetime_secret";
const ctx: WorkerExecutionContext = { waitUntil() {} };

function setup(overrides?: Partial<Env>) {
  const { db, sqlite } = createSqliteD1();
  const sentEmails: EmailMessageBuilder[] = [];
  const env: Env = {
    BILLING_DB: db,
    EMAIL: {
      async send(message: EmailMessageBuilder) {
        sentEmails.push(message);
        return { messageId: `msg_${sentEmails.length}` };
      },
    },
    STRIPE_SECRET_KEY: "sk_test_mock_key",
    STRIPE_WEBHOOK_SECRET: WEBHOOK_SECRET,
    HOLLOW_SALES_ENABLED: "true",
    HOLLOW_BILLING_MODE: "payment",
    HOLLOW_STRIPE_PRICE_ID: PRICE,
    HOLLOW_PUBLIC_ORIGIN: "https://hollowbrowser.com",
    ...overrides,
  };
  return {
    env,
    sqlite,
    sentEmails,
    subs: tableView<Record<string, unknown>>(
      sqlite,
      "billing_subscriptions",
      "id"
    ),
    keys: tableView<Record<string, unknown>>(sqlite, "access_keys", "id"),
  };
}

function checkoutRequest(body: unknown = {}) {
  return new Request("https://hollowbrowser.com/api/billing/checkout", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
}

/** Signed with Stripe's own test helper, exactly as Stripe would sign it. */
function webhookRequest(
  event: Record<string, unknown>,
  secret = WEBHOOK_SECRET
) {
  const payload = JSON.stringify(event);
  const signature = Stripe.webhooks.generateTestHeaderString({
    payload,
    secret,
  });
  return new Request("https://hollowbrowser.com/api/stripe/webhook", {
    method: "POST",
    headers: {
      "stripe-signature": signature,
      "Content-Type": "application/json",
    },
    body: payload,
  });
}

function completedSession(overrides: Record<string, unknown> = {}) {
  return {
    id: "cs_test_onetime1",
    object: "checkout.session",
    mode: "payment",
    status: "complete",
    payment_status: "paid",
    payment_intent: "pi_test_onetime1",
    customer: "cus_test_1",
    customer_details: { email: "Buyer@Example.com", name: "Test Buyer" },
    amount_total: 1999,
    currency: "usd",
    total_details: { amount_tax: 0 },
    metadata: {
      product_key: HOLLOW_PRODUCT_KEY,
      app: "hollow",
      price_id: PRICE,
    },
    ...overrides,
  };
}

async function verify(env: Env, email: string, accessKey: string) {
  const res = await worker.fetch(
    new Request("https://hollowbrowser.com/api/license/verify", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ email, accessKey }),
    }),
    env,
    ctx
  );
  return (await res.json()) as Record<string, unknown>;
}

function issuedKey(sentEmails: EmailMessageBuilder[]): string {
  const match = String(sentEmails.at(-1)?.text).match(
    /HLW-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}/
  );
  if (!match) throw new Error("no Access Key in email");
  return match[0];
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe("one-off US$19.99 checkout", () => {
  it("creates a mode=payment session for the configured price with no subscription or Stripe Tax", async () => {
    const { env } = setup();
    let url = "";
    let body = "";
    let auth = "";
    vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
      url = String(input);
      body = String(init?.body ?? "");
      auth = (init?.headers as Record<string, string>).Authorization;
      return Response.json({
        id: "cs_test_abc123",
        url: "https://checkout.stripe.com/c/pay/cs_test_abc123",
      });
    });

    const res = await worker.fetch(
      checkoutRequest({ customerEmail: "User@Example.com" }),
      env,
      ctx
    );
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({
      url: "https://checkout.stripe.com/c/pay/cs_test_abc123",
      sessionId: "cs_test_abc123",
    });
    expect(url).toBe("https://api.stripe.com/v1/checkout/sessions");
    expect(auth).toBe("Bearer sk_test_mock_key");
    const form = new URLSearchParams(body);
    expect(form.get("mode")).toBe("payment");
    expect(form.get("line_items[0][price]")).toBe(PRICE);
    expect(form.get("line_items[0][quantity]")).toBe("1");
    expect(form.get("automatic_tax[enabled]")).toBe("false");
    expect(form.get("metadata[product_key]")).toBe(HOLLOW_PRODUCT_KEY);
    expect(form.get("metadata[price_id]")).toBe(PRICE);
    expect(form.get("payment_intent_data[metadata][product_key]")).toBe(
      HOLLOW_PRODUCT_KEY
    );
    expect(form.get("customer_email")).toBe("user@example.com");
    expect([...form.keys()].some(k => k.startsWith("subscription_data"))).toBe(
      false
    );
    expect(form.get("success_url")).toBe(
      "https://hollowbrowser.com/orders?checkout=success&session_id={CHECKOUT_SESSION_ID}"
    );
  });

  it.each([
    ["sales flag off", { HOLLOW_SALES_ENABLED: "false" }],
    ["sales flag missing", { HOLLOW_SALES_ENABLED: undefined }],
    ["no price id", { HOLLOW_STRIPE_PRICE_ID: "" }],
    ["live key without live mode", { STRIPE_SECRET_KEY: "sk_live_mock" }],
    ["unrecognised key", { STRIPE_SECRET_KEY: "not-a-key" }],
  ])(
    "stays closed (503, no Stripe call) with %s",
    async (_label, overrides) => {
      const { env } = setup(overrides as Partial<Env>);
      const fetchSpy = vi.spyOn(globalThis, "fetch");
      const res = await worker.fetch(checkoutRequest(), env, ctx);
      expect(res.status).toBe(503);
      expect(((await res.json()) as { error: string }).error).toMatch(
        /7-day free trial/
      );
      expect(fetchSpy).not.toHaveBeenCalled();

      const config = await worker.fetch(
        new Request("https://hollowbrowser.com/api/billing/config"),
        env,
        ctx
      );
      expect(((await config.json()) as { enabled: boolean }).enabled).toBe(
        false
      );
    }
  );

  it("allows a live key only when HOLLOW_STRIPE_LIVE_MODE is true", async () => {
    const { env } = setup({
      STRIPE_SECRET_KEY: "sk_live_mock",
      HOLLOW_STRIPE_LIVE_MODE: "true",
    });
    vi.spyOn(globalThis, "fetch").mockResolvedValue(
      Response.json({ id: "cs_live_x1", url: "https://checkout.stripe.com/x" })
    );
    const res = await worker.fetch(checkoutRequest(), env, ctx);
    expect(res.status).toBe(200);
  });
});

describe("one-off fulfilment webhook", () => {
  it("rejects unsigned, forged and wrong-secret events before touching the ledger", async () => {
    const { env, subs } = setup();
    const event = {
      id: "evt_forged",
      type: "checkout.session.completed",
      data: { object: completedSession() },
    };
    const forged = await worker.fetch(
      webhookRequest(event, "whsec_wrong"),
      env,
      ctx
    );
    expect(forged.status).toBe(400);
    const unsigned = await worker.fetch(
      new Request("https://hollowbrowser.com/api/stripe/webhook", {
        method: "POST",
        body: JSON.stringify(event),
      }),
      env,
      ctx
    );
    expect(unsigned.status).toBe(400);
    expect(subs.size).toBe(0);
  });

  it("issues one lifetime Access Key per paid session, idempotently, and the app can activate it", async () => {
    const { env, subs, keys, sentEmails } = setup();
    const fetchSpy = vi.spyOn(globalThis, "fetch");
    const event = {
      id: "evt_paid_1",
      type: "checkout.session.completed",
      data: { object: completedSession() },
    };
    const first = await worker.fetch(webhookRequest(event), env, ctx);
    expect(first.status).toBe(200);
    expect(await first.json()).toEqual({ received: true, ignored: false });

    // Stripe retries the same event and also sends a second event for the
    // same session: still one licence, one key, one email.
    const dup = await worker.fetch(webhookRequest(event), env, ctx);
    expect(await dup.json()).toEqual({ received: true, duplicate: true });
    await worker.fetch(
      webhookRequest({ ...event, id: "evt_paid_1_again" }),
      env,
      ctx
    );
    expect(subs.size).toBe(1);
    expect(keys.size).toBe(1);
    expect(sentEmails).toHaveLength(1);
    expect(fetchSpy).not.toHaveBeenCalled();

    const [row] = subs.values();
    expect(row).toMatchObject({
      status: "paid",
      stripe_subscription_id: null,
      stripe_payment_intent_id: "pi_test_onetime1",
      current_period_end: null,
      price_id: PRICE,
      amount_total: 1999,
      customer_email: "Buyer@Example.com",
    });

    const email = sentEmails[0];
    expect(email.to).toBe("Buyer@Example.com");
    expect(email.text).toContain("one-off licence");
    expect(email.text).not.toMatch(/subscri/i);

    const key = issuedKey(sentEmails);
    const ok = await verify(env, "buyer@example.com", key);
    // "active" keeps already-shipped app builds (which accept active/trialing) working.
    expect(ok).toMatchObject({
      valid: true,
      status: "active",
      licenceType: "lifetime",
      currentPeriodEnd: null,
    });
    expect(await verify(env, "someone@else.com", key)).toMatchObject({
      valid: false,
      status: "email_mismatch",
    });
  });

  it("ignores unpaid sessions and other apps' sessions on the same Stripe account", async () => {
    const { env, subs } = setup();
    await worker.fetch(
      webhookRequest({
        id: "evt_unpaid",
        type: "checkout.session.completed",
        data: { object: completedSession({ payment_status: "unpaid" }) },
      }),
      env,
      ctx
    );
    const other = await worker.fetch(
      webhookRequest({
        id: "evt_other",
        type: "checkout.session.completed",
        data: {
          object: completedSession({
            id: "cs_test_other",
            metadata: { product_key: "other-app" },
          }),
        },
      }),
      env,
      ctx
    );
    expect(await other.json()).toEqual({ received: true, ignored: true });
    expect(subs.size).toBe(0);
  });

  it("revokes on full refund, keeps the key on partial refund, and a replayed checkout event can't restore it", async () => {
    const { env, sentEmails } = setup();
    await worker.fetch(
      webhookRequest({
        id: "evt_paid_r",
        type: "checkout.session.completed",
        data: { object: completedSession() },
      }),
      env,
      ctx
    );
    const key = issuedKey(sentEmails);

    await worker.fetch(
      webhookRequest({
        id: "evt_partial",
        type: "charge.refunded",
        data: {
          object: {
            id: "ch_1",
            payment_intent: "pi_test_onetime1",
            refunded: false,
          },
        },
      }),
      env,
      ctx
    );
    expect((await verify(env, "buyer@example.com", key)).valid).toBe(true);

    await worker.fetch(
      webhookRequest({
        id: "evt_full",
        type: "charge.refunded",
        data: {
          object: {
            id: "ch_1",
            payment_intent: "pi_test_onetime1",
            refunded: true,
          },
        },
      }),
      env,
      ctx
    );
    expect(await verify(env, "buyer@example.com", key)).toMatchObject({
      valid: false,
      status: "refunded",
      message: expect.stringMatching(/refunded/),
    });

    await worker.fetch(
      webhookRequest({
        id: "evt_paid_replay",
        type: "checkout.session.completed",
        data: { object: completedSession() },
      }),
      env,
      ctx
    );
    expect((await verify(env, "buyer@example.com", key)).valid).toBe(false);
  });

  it("suspends on dispute and restores when the dispute is won", async () => {
    const { env, sentEmails } = setup();
    await worker.fetch(
      webhookRequest({
        id: "evt_paid_d",
        type: "checkout.session.completed",
        data: { object: completedSession() },
      }),
      env,
      ctx
    );
    const key = issuedKey(sentEmails);
    await worker.fetch(
      webhookRequest({
        id: "evt_dispute",
        type: "charge.dispute.created",
        data: {
          object: {
            id: "dp_1",
            payment_intent: "pi_test_onetime1",
            status: "needs_response",
          },
        },
      }),
      env,
      ctx
    );
    expect(await verify(env, "buyer@example.com", key)).toMatchObject({
      valid: false,
      status: "disputed",
    });
    await worker.fetch(
      webhookRequest({
        id: "evt_dispute_won",
        type: "charge.dispute.closed",
        data: {
          object: {
            id: "dp_1",
            payment_intent: "pi_test_onetime1",
            status: "won",
          },
        },
      }),
      env,
      ctx
    );
    expect((await verify(env, "buyer@example.com", key)).valid).toBe(true);
  });

  it("shows a one-off order on /orders with no billing portal", async () => {
    const { env } = setup();
    await worker.fetch(
      webhookRequest({
        id: "evt_paid_o",
        type: "checkout.session.completed",
        data: { object: completedSession() },
      }),
      env,
      ctx
    );
    const status = await handleCheckoutStatus(
      new URL(
        "https://hollowbrowser.com/api/billing/checkout-status?session_id=cs_test_onetime1"
      ),
      env
    );
    expect(await status.json()).toMatchObject({
      state: "confirmed",
      purchaseType: "one_time",
      subscriptionStatus: "paid",
      portalAvailable: false,
      amountTotal: 1999,
    });
    const fetchSpy = vi.spyOn(globalThis, "fetch");
    const portal = await worker.fetch(
      new Request("https://hollowbrowser.com/api/billing/portal", {
        method: "POST",
        body: JSON.stringify({
          sessionId: "cs_test_onetime1",
          email: "buyer@example.com",
        }),
      }),
      env,
      ctx
    );
    expect(portal.status).toBe(404);
    expect(fetchSpy).not.toHaveBeenCalled();
  });
});

describe("7-day trial service", () => {
  const device = "a".repeat(64);
  function trialRequest(deviceId: unknown, method = "POST") {
    return new Request("https://hollowbrowser.com/api/trial/start", {
      method,
      headers: { "Content-Type": "application/json" },
      body: method === "POST" ? JSON.stringify({ deviceId }) : undefined,
    });
  }

  it("records the first start per Mac and never moves it forward", async () => {
    const { env, sqlite } = setup({ HOLLOW_SALES_ENABLED: "false" });
    const t0 = Date.parse("2026-12-02T00:00:00Z");
    const first = (await (
      await handleTrialStart(trialRequest(device), env, t0)
    ).json()) as Record<string, unknown>;
    expect(first).toMatchObject({
      startedAt: "2026-12-02T00:00:00.000Z",
      expiresAt: new Date(t0 + TRIAL_MS).toISOString(),
      trialDays: TRIAL_DAYS,
      active: true,
    });

    const later = (await (
      await handleTrialStart(
        trialRequest(device.toUpperCase()),
        env,
        t0 + TRIAL_MS - 1
      )
    ).json()) as Record<string, unknown>;
    expect(later).toMatchObject({ startedAt: first.startedAt, active: true });

    const expired = (await (
      await handleTrialStart(trialRequest(device), env, t0 + TRIAL_MS)
    ).json()) as Record<string, unknown>;
    expect(expired).toMatchObject({
      startedAt: first.startedAt,
      active: false,
    });

    // The raw device id is never stored.
    const rows = sqlite.prepare("SELECT * FROM trials").all() as Array<
      Record<string, unknown>
    >;
    expect(rows).toHaveLength(1);
    expect(rows[0].device_hash).not.toBe(device);
    expect(rows[0].check_count).toBe(3);
  });

  it("is routed by the worker and validates input", async () => {
    const { env } = setup();
    expect((await worker.fetch(trialRequest(device), env, ctx)).status).toBe(
      200
    );
    expect((await worker.fetch(trialRequest("not-hex"), env, ctx)).status).toBe(
      400
    );
    expect(
      (await worker.fetch(trialRequest(device, "GET"), env, ctx)).status
    ).toBe(405);
    const { env: noDb } = setup({ BILLING_DB: undefined });
    expect((await worker.fetch(trialRequest(device), noDb, ctx)).status).toBe(
      503
    );
  });
});

describe("D1 migrations", () => {
  it("0001 applies on top of the live baseline without touching existing subscriber rows", async () => {
    const { sqlite } = createSqliteD1({ upTo: "0000_billing_baseline.sql" });
    sqlite
      .prepare(
        `INSERT INTO billing_subscriptions (id, stripe_checkout_session_id, stripe_subscription_id,
          customer_email, price_id, product_key, status, created_at, updated_at)
         VALUES ('sub_1', 'cs_live_legacy', 'sub_legacy', 'a@b.co', 'price_old', 'hollow-macos', 'active', 'x', 'x')`
      )
      .run();
    const { readFileSync } = await import("node:fs");
    const { join } = await import("node:path");
    sqlite.exec(
      readFileSync(
        join(
          import.meta.dirname,
          "..",
          "migrations",
          "0001_one_time_licences_and_trials.sql"
        ),
        "utf8"
      )
    );
    const row = sqlite
      .prepare("SELECT * FROM billing_subscriptions")
      .get() as Record<string, unknown>;
    expect(row).toMatchObject({
      status: "active",
      stripe_payment_intent_id: null,
    });
    // The baseline is idempotent, so applying it to the live database is a no-op.
    sqlite.exec(
      readFileSync(
        join(
          import.meta.dirname,
          "..",
          "migrations",
          "0000_billing_baseline.sql"
        ),
        "utf8"
      )
    );
  });
});
