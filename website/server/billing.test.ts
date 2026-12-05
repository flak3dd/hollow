import { afterEach, describe, expect, it, vi } from "vitest";
import worker, {
  type D1DatabaseBinding,
  type Env,
  type WorkerExecutionContext,
} from "../worker/index";
import { createSqliteD1, tableView } from "./testD1";
import {
  DEFAULT_PORTAL_CONFIG_ID,
  DEFAULT_SUBSCRIPTION_PRICE_ID as DEFAULT_PRICE_ID,
  HOLLOW_PRODUCT_KEY,
  type EmailMessageBuilder,
  handleCheckoutStatus,
  handleResendKeyEmail,
  mintAccessKey,
  TRIAL_DAYS,
  verifyStripeWebhookSignature,
} from "../worker/billing";

interface SubRow {
  id: string;
  stripe_checkout_session_id: string;
  stripe_customer_id: string | null;
  stripe_subscription_id: string | null;
  stripe_payment_intent_id: string | null;
  customer_email: string;
  customer_name: string | null;
  price_id: string;
  product_key: string;
  status: string;
  amount_total: number | null;
  tax_amount: number | null;
  currency: string | null;
  current_period_end: number | null;
  cancel_at_period_end: number;
  created_at: string;
  updated_at: string;
}

interface KeyRow {
  id: string;
  subscription_id: string;
  stripe_checkout_session_id: string;
  customer_email: string;
  key_prefix: string;
  key_hash: string;
  reveal_plaintext: string | null;
  reveal_expires_at: number | null;
  status: string;
  created_at: string;
  revoked_at: string | null;
  email_sent_at: string | null;
  email_message_id: string | null;
}

/** Real SQLite with the repo's D1 migrations (see testD1.ts). */
function createInMemoryBillingDb() {
  const { db, sqlite } = createSqliteD1();
  return {
    db,
    sqlite,
    events: tableView<{
      event_id: string;
      event_type: string;
      created_at: string;
    }>(sqlite, "processed_stripe_events", "event_id"),
    subs: tableView<SubRow>(sqlite, "billing_subscriptions", "id"),
    keys: tableView<KeyRow>(sqlite, "access_keys", "id"),
  };
}

async function signStripePayload(
  payload: string,
  secret: string,
  timestamp = Math.floor(Date.now() / 1000)
): Promise<string> {
  const key = await crypto.subtle.importKey(
    "raw",
    new TextEncoder().encode(secret),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"]
  );
  const sigBuf = await crypto.subtle.sign(
    "HMAC",
    key,
    new TextEncoder().encode(`${timestamp}.${payload}`)
  );
  const sigHex = Array.from(new Uint8Array(sigBuf))
    .map(b => b.toString(16).padStart(2, "0"))
    .join("");
  return `t=${timestamp},v1=${sigHex}`;
}

const dummyCtx: WorkerExecutionContext = { waitUntil() {} };

function createBillingEnv(overrides?: Partial<Env>): {
  env: Env;
  store: ReturnType<typeof createInMemoryBillingDb>;
  sentEmails: EmailMessageBuilder[];
} {
  const store = createInMemoryBillingDb();
  const sentEmails: EmailMessageBuilder[] = [];
  const env: Env = {
    BILLING_DB: store.db,
    EMAIL: {
      async send(message: EmailMessageBuilder) {
        sentEmails.push(message);
        return { messageId: `msg_${sentEmails.length}` };
      },
    },
    STRIPE_SECRET_KEY: "sk_test_mock_key",
    STRIPE_WEBHOOK_SECRET: "whsec_test_secret_12345",
    HOLLOW_SALES_ENABLED: "true",
    HOLLOW_STRIPE_PRICE_ID: DEFAULT_PRICE_ID,
    HOLLOW_STRIPE_PORTAL_CONFIG_ID: DEFAULT_PORTAL_CONFIG_ID,
    HOLLOW_PUBLIC_ORIGIN: "https://hollowbrowser.com",
    HOLLOW_EMAIL_FROM: "access@hollowbrowser.com",
    HOLLOW_EMAIL_REPLY_TO: "support@hollowbrowser.com",
    ...overrides,
  };
  return { env, store, sentEmails };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe("Stripe billing worker integration", () => {
  it("mints Crockford-32 Access Keys with SHA-256 hashes", async () => {
    const key = await mintAccessKey();
    expect(key.plaintext).toMatch(
      /^HLW-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}$/
    );
    expect(key.prefix).toBe(key.plaintext.slice(0, 8));
    expect(key.hash).toMatch(/^[0-9a-f]{64}$/);
    expect(key.hash).not.toContain(key.plaintext);
  });

  it("verifies valid Stripe webhook signatures and rejects forged or stale ones", async () => {
    const secret = "whsec_unit_test_secret";
    const body = JSON.stringify({
      id: "evt_1",
      type: "checkout.session.completed",
    });
    const now = 1795562000;
    const goodSig = await signStripePayload(body, secret, now);

    expect(await verifyStripeWebhookSignature(body, goodSig, secret, now)).toBe(
      true
    );
    expect(
      await verifyStripeWebhookSignature(
        body,
        `t=${now},v1=${"0".repeat(64)},${goodSig.split(",")[1]}`,
        secret,
        now
      )
    ).toBe(true);
    expect(
      await verifyStripeWebhookSignature(`${body} `, goodSig, secret, now)
    ).toBe(false);
    expect(
      await verifyStripeWebhookSignature(body, goodSig, "whsec_wrong", now)
    ).toBe(false);
    expect(
      await verifyStripeWebhookSignature(body, goodSig, secret, now + 301)
    ).toBe(false);
    expect(await verifyStripeWebhookSignature(body, null, secret, now)).toBe(
      false
    );
  });

  it("exposes safe billing config and reflects availability via tRPC", async () => {
    const { env } = createBillingEnv();
    const res = await worker.fetch(
      new Request("https://hollowbrowser.com/api/billing/config"),
      env,
      dummyCtx
    );
    expect(res.status).toBe(200);
    expect(res.headers.get("Cache-Control")).toBe("no-store");
    const json = (await res.json()) as Record<string, unknown>;
    expect(json).toEqual({
      enabled: true,
      webhookConfigured: true,
      emailConfigured: true,
      salesEnabled: true,
      priceId: DEFAULT_PRICE_ID,
      productKey: HOLLOW_PRODUCT_KEY,
      mode: "subscription",
      currency: "usd",
      unitAmount: 999,
      interval: "month",
      taxInclusive: false,
      automaticTax: false,
      portalLoginUrl: null,
      trialDays: TRIAL_DAYS,
    });
    expect(JSON.stringify(json)).not.toContain("sk_test_");
    expect(JSON.stringify(json)).not.toContain("whsec_");

    const trpcRes = await worker.fetch(
      new Request("https://hollowbrowser.com/api/trpc/purchase.availability"),
      env,
      dummyCtx
    );
    const trpcJson = (await trpcRes.json()) as {
      result?: { data?: { json?: { available?: boolean } } };
    };
    expect(trpcJson.result?.data?.json?.available).toBe(true);
  });

  it("creates a recurring US$9.99/mo subscription Checkout session and gracefully retries if Stripe Tax is inactive", async () => {
    const { env } = createBillingEnv({ HOLLOW_AUTOMATIC_TAX: "true" });
    const calls: URLSearchParams[] = [];
    vi.spyOn(globalThis, "fetch")
      .mockResolvedValueOnce(
        Response.json(
          {
            error: {
              message:
                "Stripe Tax has not been activated on your account (automatic_tax[enabled]).",
            },
          },
          { status: 400 }
        )
      )
      .mockImplementationOnce(async (_input, init) => {
        calls.push(new URLSearchParams(String(init?.body ?? "")));
        return Response.json({
          id: "cs_live_sub_active_1",
          url: "https://checkout.stripe.com/c/pay/cs_live_sub_active_1",
        });
      });

    const res = await worker.fetch(
      new Request("https://hollowbrowser.com/api/billing/checkout", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ customerEmail: "Sub@Example.com" }),
      }),
      env,
      dummyCtx
    );
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({
      url: "https://checkout.stripe.com/c/pay/cs_live_sub_active_1",
      sessionId: "cs_live_sub_active_1",
    });
    expect(calls).toHaveLength(1);
    const form = calls[0];
    expect(form.get("mode")).toBe("subscription");
    expect(form.get("line_items[0][price]")).toBe(DEFAULT_PRICE_ID);
    expect(form.get("line_items[0][quantity]")).toBe("1");
    expect(form.get("automatic_tax[enabled]")).toBe("false");
    expect(form.get("customer_email")).toBe("sub@example.com");
    expect(form.get("subscription_data[metadata][product_key]")).toBe(
      HOLLOW_PRODUCT_KEY
    );
  });

  it("returns 503 for checkout when STRIPE_SECRET_KEY is not set", async () => {
    const { env } = createBillingEnv({ STRIPE_SECRET_KEY: undefined });
    const res = await worker.fetch(
      new Request("https://hollowbrowser.com/api/billing/checkout", {
        method: "POST",
      }),
      env,
      dummyCtx
    );
    expect(res.status).toBe(503);
  });

  it("legacy US$9.99/month subscriptions: fulfils idempotently, ignores unrelated Stripe apps, verifies keys, opens portal, and revokes on cancel", async () => {
    const { env, store, sentEmails } = createBillingEnv();
    const webhookSecret = env.STRIPE_WEBHOOK_SECRET!;

    // 1. Unrelated product on the shared Stripe account must be ignored safely.
    const otherPayload = JSON.stringify({
      id: "evt_other_app_1",
      type: "checkout.session.completed",
      data: {
        object: {
          id: "cs_live_other_app_999",
          payment_status: "paid",
          customer: "cus_other",
          subscription: "sub_other",
          metadata: { product_key: "tripwire-pro" },
        },
      },
    });
    const otherRes = await worker.fetch(
      new Request("https://hollowbrowser.com/api/stripe/webhook", {
        method: "POST",
        headers: {
          "stripe-signature": await signStripePayload(
            otherPayload,
            webhookSecret
          ),
        },
        body: otherPayload,
      }),
      env,
      dummyCtx
    );
    expect(otherRes.status).toBe(200);
    expect(await otherRes.json()).toEqual({ received: true, ignored: true });
    expect(store.subs.size).toBe(0);
    expect(store.keys.size).toBe(0);

    // 2. Hollow checkout.session.completed creates 1 subscription + 1 Access Key.
    const hollowPayload = JSON.stringify({
      id: "evt_hollow_checkout_1",
      type: "checkout.session.completed",
      data: {
        object: {
          id: "cs_live_hollow12345",
          payment_status: "paid",
          customer: "cus_hollow_1",
          subscription: "sub_hollow_1",
          amount_total: 1099,
          currency: "usd",
          total_details: { amount_tax: 100 },
          customer_details: {
            email: "alice@melbourne.au",
            name: "Alice Victoria",
          },
          metadata: { product_key: HOLLOW_PRODUCT_KEY, app: "hollow" },
        },
      },
    });
    const sig = await signStripePayload(hollowPayload, webhookSecret);
    const okRes = await worker.fetch(
      new Request("https://hollowbrowser.com/api/stripe/webhook", {
        method: "POST",
        headers: { "stripe-signature": sig },
        body: hollowPayload,
      }),
      env,
      dummyCtx
    );
    expect(okRes.status).toBe(200);
    expect(await okRes.json()).toEqual({ received: true, ignored: false });
    expect(store.subs.size).toBe(1);
    expect(store.keys.size).toBe(1);
    expect(sentEmails).toHaveLength(1);
    expect(sentEmails[0].to).toBe("alice@melbourne.au");
    expect(sentEmails[0].subject).toContain("Access Key");
    expect(sentEmails[0].text).toContain("HLW-");
    expect(sentEmails[0].html).toContain("HLW-");

    // 3. Replaying the exact same Stripe event is a no-op duplicate (no double email!).
    const dupRes = await worker.fetch(
      new Request("https://hollowbrowser.com/api/stripe/webhook", {
        method: "POST",
        headers: { "stripe-signature": sig },
        body: hollowPayload,
      }),
      env,
      dummyCtx
    );
    expect(dupRes.status).toBe(200);
    expect(await dupRes.json()).toEqual({ received: true, duplicate: true });
    expect(store.keys.size).toBe(1);
    expect(sentEmails).toHaveLength(1);

    // 4. Checkout status reveals Access Key within 30-min window and masks email.
    const statusRes = await worker.fetch(
      new Request(
        "https://hollowbrowser.com/api/billing/checkout-status?session_id=cs_live_hollow12345&email=alice@melbourne.au"
      ),
      env,
      dummyCtx
    );
    expect(statusRes.status).toBe(200);
    const statusJson = (await statusRes.json()) as {
      state: string;
      customerEmailMasked: string;
      amountTotal: number;
      taxAmount: number;
      accessKey: string;
      keyPrefix: string;
      portalAvailable: boolean;
    };
    expect(statusJson.state).toBe("confirmed");
    expect(statusJson.customerEmailMasked).toBe("a***@melbourne.au");
    expect(statusJson.amountTotal).toBe(1099);
    expect(statusJson.taxAmount).toBe(100);
    expect(statusJson.portalAvailable).toBe(true);
    expect(statusJson.accessKey).toMatch(/^HLW-/);
    const issuedKey = statusJson.accessKey;

    // 5. License verify confirms matching email + issued Access Key, and rejects wrong email.
    const verifyRes = await worker.fetch(
      new Request("https://hollowbrowser.com/api/license/verify", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          email: "ALICE@melbourne.au ",
          accessKey: `  ${issuedKey.toLowerCase()}  `,
        }),
      }),
      env,
      dummyCtx
    );
    expect(verifyRes.status).toBe(200);
    expect(await verifyRes.json()).toMatchObject({
      valid: true,
      status: "active",
      plan: HOLLOW_PRODUCT_KEY,
      keyPrefix: statusJson.keyPrefix,
      customerEmailMasked: "a***@melbourne.au",
    });

    const wrongEmailRes = await worker.fetch(
      new Request("https://hollowbrowser.com/api/license/verify", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          email: "someone-else@melbourne.au",
          accessKey: issuedKey,
        }),
      }),
      env,
      dummyCtx
    );
    expect(wrongEmailRes.status).toBe(200);
    expect(await wrongEmailRes.json()).toMatchObject({
      valid: false,
      status: "email_mismatch",
    });

    // 6. Session id alone does not open the portal. The billing email must match.
    const deniedPortal = await worker.fetch(
      new Request("https://hollowbrowser.com/api/billing/portal", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ sessionId: "cs_live_hollow12345" }),
      }),
      env,
      dummyCtx
    );
    expect(deniedPortal.status).toBe(403);

    let portalBody = "";
    vi.spyOn(globalThis, "fetch").mockImplementation(async (_input, init) => {
      portalBody = String(init?.body ?? "");
      return new Response(
        JSON.stringify({ url: "https://billing.stripe.com/p/session/test_1" }),
        { status: 200, headers: { "Content-Type": "application/json" } }
      );
    });
    const portalRes = await worker.fetch(
      new Request("https://hollowbrowser.com/api/billing/portal", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          sessionId: "cs_live_hollow12345",
          email: "alice@melbourne.au",
        }),
      }),
      env,
      dummyCtx
    );
    expect(portalRes.status).toBe(200);
    expect(await portalRes.json()).toEqual({
      url: "https://billing.stripe.com/p/session/test_1",
    });
    const portalForm = new URLSearchParams(portalBody);
    expect(portalForm.get("customer")).toBe("cus_hollow_1");
    expect(portalForm.get("configuration")).toBe(DEFAULT_PORTAL_CONFIG_ID);

    // 6b. Resending Access Key email succeeds within 30-min reveal window.
    const resendRes = await worker.fetch(
      new Request("https://hollowbrowser.com/api/billing/resend-email", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          sessionId: "cs_live_hollow12345",
          email: "alice@melbourne.au",
        }),
      }),
      env,
      dummyCtx
    );
    expect(resendRes.status).toBe(200);
    expect(await resendRes.json()).toEqual({
      sent: true,
      customerEmailMasked: "a***@melbourne.au",
    });
    expect(sentEmails).toHaveLength(2);

    // 7. After the 30-minute reveal window expires, plaintext is scrubbed from D1
    //    and resend returns 410 Gone.
    const expiredRes = await handleCheckoutStatus(
      new URL(
        "https://hollowbrowser.com/api/billing/checkout-status?session_id=cs_live_hollow12345&email=alice@melbourne.au"
      ),
      env,
      Date.now() + 31 * 60 * 1000
    );
    const expiredJson = (await expiredRes.json()) as {
      accessKey: string | null;
      revealExpired: boolean;
      emailSent: boolean;
    };
    expect(expiredJson.accessKey).toBeNull();
    expect(expiredJson.revealExpired).toBe(true);
    expect(expiredJson.emailSent).toBe(true);
    expect([...store.keys.values()][0].reveal_plaintext).toBeNull();

    const expiredResend = await handleResendKeyEmail(
      new Request("https://hollowbrowser.com/api/billing/resend-email", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          sessionId: "cs_live_hollow12345",
          email: "alice@melbourne.au",
        }),
      }),
      env
    );
    expect(expiredResend.status).toBe(410);

    // 8. Subscription deletion webhook revokes the Access Key immediately and sends cancellation notice.
    const cancelPayload = JSON.stringify({
      id: "evt_hollow_cancel_1",
      type: "customer.subscription.deleted",
      data: {
        object: {
          id: "sub_hollow_1",
          status: "canceled",
          cancel_at_period_end: false,
          metadata: { product_key: HOLLOW_PRODUCT_KEY },
        },
      },
    });
    const cancelRes = await worker.fetch(
      new Request("https://hollowbrowser.com/api/stripe/webhook", {
        method: "POST",
        headers: {
          "stripe-signature": await signStripePayload(
            cancelPayload,
            webhookSecret
          ),
        },
        body: cancelPayload,
      }),
      env,
      dummyCtx
    );
    expect(cancelRes.status).toBe(200);
    expect(sentEmails).toHaveLength(3);
    expect(sentEmails[2].subject).toContain("subscription has ended");

    const verifyAfterCancel = await worker.fetch(
      new Request("https://hollowbrowser.com/api/license/verify", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ accessKey: issuedKey }),
      }),
      env,
      dummyCtx
    );
    expect(await verifyAfterCancel.json()).toMatchObject({
      valid: false,
      status: "revoked",
    });
  });

  it("self-heals checkout confirmation on /api/billing/checkout-status if webhook is still in flight", async () => {
    const { env } = createBillingEnv();
    vi.spyOn(globalThis, "fetch").mockResolvedValueOnce(
      new Response(
        JSON.stringify({
          id: "cs_live_race999",
          status: "complete",
          payment_status: "paid",
          customer: "cus_race_1",
          amount_total: 1099,
          currency: "usd",
          total_details: { amount_tax: 100 },
          customer_details: { email: "bob@victoria.au", name: "Bob" },
          metadata: { product_key: HOLLOW_PRODUCT_KEY },
          subscription: {
            id: "sub_race_1",
            status: "active",
            current_period_end: 1800000000,
            cancel_at_period_end: false,
            metadata: { product_key: HOLLOW_PRODUCT_KEY },
          },
        }),
        { status: 200, headers: { "Content-Type": "application/json" } }
      )
    );

    const hidden = await worker.fetch(
      new Request(
        "https://hollowbrowser.com/api/billing/checkout-status?session_id=cs_live_race999"
      ),
      env,
      dummyCtx
    );
    expect(hidden.status).toBe(200);
    expect(await hidden.json()).toMatchObject({
      state: "confirmed",
      accessKey: null,
      accessKeyReveal: "email_required",
    });

    const res = await worker.fetch(
      new Request(
        "https://hollowbrowser.com/api/billing/checkout-status?session_id=cs_live_race999&email=bob@victoria.au"
      ),
      env,
      dummyCtx
    );
    expect(res.status).toBe(200);
    const json = (await res.json()) as {
      state: string;
      accessKey: string;
      currentPeriodEnd: number;
      analyticsEventId: string;
    };
    expect(json.state).toBe("confirmed");
    expect(json.accessKey).toMatch(/^HLW-/);
    expect(json.currentPeriodEnd).toBe(1800000000);
    expect(json.analyticsEventId).toMatch(/^[0-9a-f]{64}$/);
    expect(json.analyticsEventId).not.toContain("cs_live");
  });
});
