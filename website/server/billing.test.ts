import { afterEach, describe, expect, it, vi } from "vitest";
import worker, {
  type D1DatabaseBinding,
  type Env,
  type WorkerExecutionContext,
} from "../worker/index";
import {
  DEFAULT_PORTAL_CONFIG_ID,
  DEFAULT_PRICE_ID,
  HOLLOW_PRODUCT_KEY,
  type EmailMessageBuilder,
  handleCheckoutStatus,
  handleResendKeyEmail,
  mintAccessKey,
  verifyStripeWebhookSignature,
} from "../worker/billing";

interface SubRow {
  id: string;
  stripe_checkout_session_id: string;
  stripe_customer_id: string | null;
  stripe_subscription_id: string | null;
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

function createInMemoryBillingDb() {
  const events = new Map<
    string,
    { event_id: string; event_type: string; created_at: string }
  >();
  const subs = new Map<string, SubRow>();
  const keys = new Map<string, KeyRow>();

  const db: D1DatabaseBinding = {
    prepare(query: string) {
      let args: unknown[] = [];
      const stmt = {
        bind(...values: unknown[]) {
          args = values;
          return stmt;
        },
        async first<T = Record<string, unknown>>() {
          const sql = query.replace(/\s+/g, " ").trim();

          if (sql.startsWith("SELECT event_id FROM processed_stripe_events")) {
            const row = events.get(String(args[0]));
            return (row ? { event_id: row.event_id } : null) as T | null;
          }

          if (
            sql.startsWith(
              "SELECT id FROM billing_subscriptions WHERE stripe_checkout_session_id = ?"
            )
          ) {
            const row = [...subs.values()].find(
              s => s.stripe_checkout_session_id === String(args[0])
            );
            return (row ? { id: row.id } : null) as T | null;
          }

          if (
            sql.startsWith(
              "SELECT * FROM billing_subscriptions WHERE stripe_checkout_session_id = ?"
            )
          ) {
            const row = [...subs.values()].find(
              s => s.stripe_checkout_session_id === String(args[0])
            );
            return (row ? { ...row } : null) as T | null;
          }

          if (
            sql.startsWith(
              "SELECT stripe_customer_id, product_key FROM billing_subscriptions WHERE stripe_checkout_session_id = ?"
            )
          ) {
            const row = [...subs.values()].find(
              s => s.stripe_checkout_session_id === String(args[0])
            );
            return (
              row
                ? {
                    stripe_customer_id: row.stripe_customer_id,
                    product_key: row.product_key,
                  }
                : null
            ) as T | null;
          }

          if (
            sql.startsWith(
              "SELECT customer_email, customer_name, product_key FROM billing_subscriptions WHERE stripe_checkout_session_id = ?"
            )
          ) {
            const row = [...subs.values()].find(
              s => s.stripe_checkout_session_id === String(args[0])
            );
            return (
              row
                ? {
                    customer_email: row.customer_email,
                    customer_name: row.customer_name,
                    product_key: row.product_key,
                  }
                : null
            ) as T | null;
          }

          if (
            sql.startsWith(
              "SELECT id, product_key, customer_email, status FROM billing_subscriptions WHERE stripe_subscription_id = ?"
            )
          ) {
            const row = [...subs.values()].find(
              s => s.stripe_subscription_id === String(args[0])
            );
            return (
              row
                ? {
                    id: row.id,
                    product_key: row.product_key,
                    customer_email: row.customer_email,
                    status: row.status,
                  }
                : null
            ) as T | null;
          }

          if (
            sql.startsWith(
              "SELECT id, status FROM billing_subscriptions WHERE stripe_subscription_id = ?"
            )
          ) {
            const row = [...subs.values()].find(
              s => s.stripe_subscription_id === String(args[0])
            );
            return (
              row ? { id: row.id, status: row.status } : null
            ) as T | null;
          }

          if (
            sql.startsWith(
              "SELECT id, reveal_plaintext, email_sent_at FROM access_keys WHERE stripe_checkout_session_id = ?"
            )
          ) {
            const row = [...keys.values()].find(
              k => k.stripe_checkout_session_id === String(args[0])
            );
            return (
              row
                ? {
                    id: row.id,
                    reveal_plaintext: row.reveal_plaintext,
                    email_sent_at: row.email_sent_at,
                  }
                : null
            ) as T | null;
          }

          if (
            sql.startsWith(
              "SELECT email_sent_at, email_message_id FROM access_keys WHERE id = ?"
            )
          ) {
            const row = keys.get(String(args[0]));
            return (
              row
                ? {
                    email_sent_at: row.email_sent_at,
                    email_message_id: row.email_message_id,
                  }
                : null
            ) as T | null;
          }

          if (
            sql.startsWith(
              "SELECT key_prefix FROM access_keys WHERE subscription_id = ?"
            )
          ) {
            const row = [...keys.values()].find(
              k => k.subscription_id === String(args[0])
            );
            return (row ? { key_prefix: row.key_prefix } : null) as T | null;
          }

          if (
            sql.startsWith(
              "SELECT * FROM access_keys WHERE stripe_checkout_session_id = ?"
            )
          ) {
            const row = [...keys.values()].find(
              k => k.stripe_checkout_session_id === String(args[0])
            );
            return (row ? { ...row } : null) as T | null;
          }

          if (
            sql.includes(
              "FROM access_keys ak INNER JOIN billing_subscriptions bs"
            )
          ) {
            const keyHash = String(args[0]);
            const k = [...keys.values()].find(
              item => item.key_hash === keyHash
            );
            if (!k) return null;
            const s = subs.get(k.subscription_id);
            if (!s) return null;
            return {
              key_prefix: k.key_prefix,
              key_status: k.status,
              customer_email: s.customer_email,
              product_key: s.product_key,
              subscription_status: s.status,
              current_period_end: s.current_period_end,
              cancel_at_period_end: s.cancel_at_period_end,
            } as T;
          }

          throw new Error(`Unhandled SELECT query in test D1: ${sql}`);
        },
        async all<T = Record<string, unknown>>() {
          return { results: [] as T[] };
        },
        async run() {
          const sql = query.replace(/\s+/g, " ").trim();

          if (sql.startsWith("INSERT OR IGNORE INTO processed_stripe_events")) {
            const eventId = String(args[0]);
            if (events.has(eventId))
              return { success: true, meta: { changes: 0 } };
            events.set(eventId, {
              event_id: eventId,
              event_type: String(args[1]),
              created_at: String(args[2]),
            });
            return { success: true, meta: { changes: 1 } };
          }

          if (sql.startsWith("INSERT INTO billing_subscriptions")) {
            const sessionId = String(args[1]);
            const existing = [...subs.values()].find(
              s => s.stripe_checkout_session_id === sessionId
            );
            const row: SubRow = {
              id: existing?.id ?? String(args[0]),
              stripe_checkout_session_id: sessionId,
              stripe_customer_id:
                (args[2] as string | null) ??
                existing?.stripe_customer_id ??
                null,
              stripe_subscription_id:
                (args[3] as string | null) ??
                existing?.stripe_subscription_id ??
                null,
              customer_email: String(args[4]),
              customer_name:
                (args[5] as string | null) ?? existing?.customer_name ?? null,
              price_id: String(args[6]),
              product_key: String(args[7]),
              status: String(args[8]),
              amount_total:
                (args[9] as number | null) ?? existing?.amount_total ?? null,
              tax_amount:
                (args[10] as number | null) ?? existing?.tax_amount ?? null,
              currency:
                (args[11] as string | null) ?? existing?.currency ?? null,
              current_period_end:
                (args[12] as number | null) ??
                existing?.current_period_end ??
                null,
              cancel_at_period_end: Number(args[13]),
              created_at: existing?.created_at ?? String(args[14]),
              updated_at: String(args[15]),
            };
            subs.set(row.id, row);
            return { success: true, meta: { changes: 1 } };
          }

          if (sql.startsWith("INSERT OR IGNORE INTO access_keys")) {
            const sessionId = String(args[2]);
            const dup = [...keys.values()].find(
              k => k.stripe_checkout_session_id === sessionId
            );
            if (dup) return { success: true, meta: { changes: 0 } };
            const row: KeyRow = {
              id: String(args[0]),
              subscription_id: String(args[1]),
              stripe_checkout_session_id: sessionId,
              customer_email: String(args[3]),
              key_prefix: String(args[4]),
              key_hash: String(args[5]),
              reveal_plaintext: args[6] as string | null,
              reveal_expires_at: args[7] as number | null,
              status: "active",
              created_at: String(args[8]),
              revoked_at: null,
              email_sent_at: null,
              email_message_id: null,
            };
            keys.set(row.id, row);
            return { success: true, meta: { changes: 1 } };
          }

          if (
            sql.startsWith(
              "UPDATE access_keys SET email_sent_at = ?, email_message_id = ? WHERE id = ?"
            )
          ) {
            const row = keys.get(String(args[2]));
            if (row) {
              row.email_sent_at = String(args[0]);
              row.email_message_id = (args[1] as string | null) ?? null;
            }
            return { success: true, meta: { changes: row ? 1 : 0 } };
          }

          if (sql.startsWith("UPDATE billing_subscriptions SET status = ?")) {
            const row = subs.get(String(args[4]));
            if (!row) return { success: true, meta: { changes: 0 } };
            row.status = String(args[0]);
            if (args[1] !== null && args[1] !== undefined) {
              row.current_period_end = Number(args[1]);
            }
            row.cancel_at_period_end = Number(args[2]);
            row.updated_at = String(args[3]);
            return { success: true, meta: { changes: 1 } };
          }

          if (
            sql.startsWith(
              "UPDATE billing_subscriptions SET status = CASE WHEN status = 'canceled' THEN status ELSE 'active' END"
            )
          ) {
            const row = subs.get(String(args[2]));
            if (!row) return { success: true, meta: { changes: 0 } };
            if (row.status !== "canceled") row.status = "active";
            if (args[0] !== null && args[0] !== undefined) {
              row.current_period_end = Number(args[0]);
            }
            row.updated_at = String(args[1]);
            return { success: true, meta: { changes: 1 } };
          }

          if (
            sql.startsWith(
              "UPDATE billing_subscriptions SET status = CASE WHEN status = 'canceled' THEN status ELSE 'past_due' END"
            )
          ) {
            const row = subs.get(String(args[1]));
            if (!row) return { success: true, meta: { changes: 0 } };
            if (row.status !== "canceled") row.status = "past_due";
            row.updated_at = String(args[0]);
            return { success: true, meta: { changes: 1 } };
          }

          if (sql.startsWith("UPDATE access_keys SET status = 'revoked'")) {
            const revokedAt = String(args[0]);
            const subId = String(args[1]);
            for (const k of keys.values()) {
              if (k.subscription_id === subId) {
                k.status = "revoked";
                k.revoked_at = k.revoked_at ?? revokedAt;
                k.reveal_plaintext = null;
              }
            }
            return { success: true, meta: { changes: 1 } };
          }

          if (sql.startsWith("UPDATE access_keys SET status = 'active'")) {
            const subId = String(args[0]);
            for (const k of keys.values()) {
              if (
                k.subscription_id === subId &&
                (!sql.includes("status != 'revoked'") || k.status !== "revoked")
              ) {
                k.status = "active";
                k.revoked_at = null;
              }
            }
            return { success: true, meta: { changes: 1 } };
          }

          if (
            sql.startsWith("UPDATE access_keys SET reveal_plaintext = NULL")
          ) {
            const row = keys.get(String(args[0]));
            if (row) row.reveal_plaintext = null;
            return { success: true, meta: { changes: row ? 1 : 0 } };
          }

          throw new Error(`Unhandled write query in test D1: ${sql}`);
        },
      };
      return stmt;
    },
  };

  return { db, events, subs, keys };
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
    STRIPE_SECRET_KEY: "sk_live_test_mock_key",
    STRIPE_WEBHOOK_SECRET: "whsec_test_secret_12345",
    HOLLOW_STRIPE_PRICE_ID: DEFAULT_PRICE_ID,
    HOLLOW_STRIPE_PORTAL_CONFIG_ID: DEFAULT_PORTAL_CONFIG_ID,
    HOLLOW_PUBLIC_ORIGIN: "https://hollowbrowser.com",
    HOLLOW_AUTOMATIC_TAX: "true",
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
      priceId: DEFAULT_PRICE_ID,
      productKey: HOLLOW_PRODUCT_KEY,
      currency: "usd",
      unitAmount: 999,
      interval: "month",
      automaticTax: true,
      portalLoginUrl: null,
    });
    expect(JSON.stringify(json)).not.toContain("sk_live_");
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

  it("creates a live Stripe Checkout Session with automatic_tax and Hollow metadata", async () => {
    const { env } = createBillingEnv();
    let capturedUrl = "";
    let capturedBody = "";
    let capturedAuth = "";

    vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
      capturedUrl = String(input);
      capturedBody = String(init?.body ?? "");
      capturedAuth =
        (init?.headers as Record<string, string>)?.Authorization ?? "";
      return new Response(
        JSON.stringify({
          id: "cs_live_a1b2c3d4",
          url: "https://checkout.stripe.com/c/pay/cs_live_a1b2c3d4",
        }),
        { status: 200, headers: { "Content-Type": "application/json" } }
      );
    });

    const res = await worker.fetch(
      new Request("https://hollowbrowser.com/api/billing/checkout", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ customerEmail: "user@example.com" }),
      }),
      env,
      dummyCtx
    );

    expect(res.status).toBe(200);
    expect(res.headers.get("Cache-Control")).toBe("no-store");
    expect(await res.json()).toEqual({
      url: "https://checkout.stripe.com/c/pay/cs_live_a1b2c3d4",
      sessionId: "cs_live_a1b2c3d4",
    });

    expect(capturedUrl).toBe("https://api.stripe.com/v1/checkout/sessions");
    expect(capturedAuth).toBe("Bearer sk_live_test_mock_key");
    const form = new URLSearchParams(capturedBody);
    expect(form.get("mode")).toBe("subscription");
    expect(form.get("line_items[0][price]")).toBe(DEFAULT_PRICE_ID);
    expect(form.get("automatic_tax[enabled]")).toBe("true");
    expect(form.get("tax_id_collection[enabled]")).toBe("true");
    expect(form.get("billing_address_collection")).toBe("auto");
    expect(form.get("allow_promotion_codes")).toBe("true");
    expect(form.get("metadata[product_key]")).toBe(HOLLOW_PRODUCT_KEY);
    expect(form.get("subscription_data[metadata][product_key]")).toBe(
      HOLLOW_PRODUCT_KEY
    );
    expect(form.get("customer_email")).toBe("user@example.com");
    expect(form.get("success_url")).toBe(
      "https://hollowbrowser.com/orders?checkout=success&session_id={CHECKOUT_SESSION_ID}"
    );
    expect(form.get("cancel_url")).toBe(
      "https://hollowbrowser.com/orders?checkout=cancelled"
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

  it("fulfills Hollow webhooks idempotently, ignores unrelated Stripe apps, verifies keys, opens portal, and revokes on cancel", async () => {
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
        "https://hollowbrowser.com/api/billing/checkout-status?session_id=cs_live_hollow12345"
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

    // 6. Billing portal creates a Stripe portal session using our configured bpc_.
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
        body: JSON.stringify({ sessionId: "cs_live_hollow12345" }),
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
        body: JSON.stringify({ sessionId: "cs_live_hollow12345" }),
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
        "https://hollowbrowser.com/api/billing/checkout-status?session_id=cs_live_hollow12345"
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
        body: JSON.stringify({ sessionId: "cs_live_hollow12345" }),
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

    const res = await worker.fetch(
      new Request(
        "https://hollowbrowser.com/api/billing/checkout-status?session_id=cs_live_race999"
      ),
      env,
      dummyCtx
    );
    expect(res.status).toBe(200);
    const json = (await res.json()) as {
      state: string;
      accessKey: string;
      currentPeriodEnd: number;
    };
    expect(json.state).toBe("confirmed");
    expect(json.accessKey).toMatch(/^HLW-/);
    expect(json.currentPeriodEnd).toBe(1800000000);
  });
});
