import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { BillingPortalLookup } from "../client/src/components/BillingPortalLookup";
import worker, { type Env, type WorkerExecutionContext } from "../worker/index";
import { createSqliteD1 } from "./testD1";
import {
  DEFAULT_PORTAL_CONFIG_ID,
  HOLLOW_PRODUCT_KEY,
  PORTAL_LINK_ACK,
  type EmailMessageBuilder,
} from "../worker/billing";

const ctx: WorkerExecutionContext = { waitUntil() {} };
const webhookSecret = "whsec_lifecycle_test";

function setup() {
  const { db, sqlite } = createSqliteD1();
  const sentEmails: EmailMessageBuilder[] = [];
  const env: Env = {
    BILLING_DB: db,
    EMAIL: {
      async send(message) {
        sentEmails.push(message);
        return { messageId: `msg_${sentEmails.length}` };
      },
    },
    STRIPE_SECRET_KEY: "sk_test_mock_key",
    STRIPE_WEBHOOK_SECRET: webhookSecret,
    HOLLOW_SALES_ENABLED: "true",
    HOLLOW_STRIPE_PORTAL_CONFIG_ID: DEFAULT_PORTAL_CONFIG_ID,
    HOLLOW_PUBLIC_ORIGIN: "https://hollowbrowser.com",
    HOLLOW_EMAIL_FROM: "access@hollowbrowser.com",
    HOLLOW_EMAIL_REPLY_TO: "support@hollowbrowser.com",
  };
  return { env, sqlite, sentEmails };
}

async function sign(payload: string): Promise<string> {
  const timestamp = Math.floor(Date.now() / 1000);
  const key = await crypto.subtle.importKey(
    "raw",
    new TextEncoder().encode(webhookSecret),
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

async function postWebhook(env: Env, event: Record<string, unknown>) {
  const body = JSON.stringify(event);
  return worker.fetch(
    new Request("https://hollowbrowser.com/api/stripe/webhook", {
      method: "POST",
      headers: { "stripe-signature": await sign(body) },
      body,
    }),
    env,
    ctx
  );
}

function portalRequest(email: string, ip: string) {
  return new Request("https://hollowbrowser.com/api/billing/portal-link", {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      "CF-Connecting-IP": ip,
    },
    body: JSON.stringify({ email }),
  });
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe("subscription lifecycle webhooks", () => {
  it("extends on invoice.paid, flags past-due, revokes a full refund, and ignores replays", async () => {
    const { env, sqlite } = setup();
    const checkout = await postWebhook(env, {
      id: "evt_life_checkout",
      type: "checkout.session.completed",
      data: {
        object: {
          id: "cs_test_life1",
          mode: "subscription",
          payment_status: "paid",
          payment_intent: "pi_sub_life",
          customer: "cus_life_1",
          subscription: "sub_life_1",
          amount_total: 999,
          currency: "usd",
          customer_details: { email: "Ada@Example.com", name: "Ada" },
          metadata: { product_key: HOLLOW_PRODUCT_KEY },
        },
      },
    });
    expect(await checkout.json()).toEqual({ received: true, ignored: false });
    const stored = sqlite
      .prepare(
        "SELECT stripe_payment_intent_id, status, current_period_end FROM billing_subscriptions"
      )
      .get() as {
      stripe_payment_intent_id: string;
      status: string;
      current_period_end: number | null;
    };
    expect(stored.stripe_payment_intent_id).toBe("pi_sub_life");

    const paid = await postWebhook(env, {
      id: "evt_life_paid",
      type: "invoice.paid",
      data: {
        object: {
          id: "in_life_1",
          subscription: "sub_life_1",
          lines: { data: [{ period: { end: 1_800_000_000 } }] },
        },
      },
    });
    expect(await paid.json()).toEqual({ received: true, ignored: false });
    const replay = await postWebhook(env, {
      id: "evt_life_paid",
      type: "invoice.paid",
      data: {
        object: {
          id: "in_life_1",
          subscription: "sub_life_1",
          lines: { data: [{ period: { end: 1_900_000_000 } }] },
        },
      },
    });
    expect(await replay.json()).toEqual({ received: true, duplicate: true });
    const afterPaid = sqlite
      .prepare("SELECT status, current_period_end FROM billing_subscriptions")
      .get() as { status: string; current_period_end: number };
    expect(afterPaid).toEqual({
      status: "active",
      current_period_end: 1_800_000_000,
    });

    const failed = await postWebhook(env, {
      id: "evt_life_failed",
      type: "invoice.payment_failed",
      data: { object: { id: "in_life_2", subscription: "sub_life_1" } },
    });
    expect(await failed.json()).toEqual({ received: true, ignored: false });
    expect(
      (
        sqlite.prepare("SELECT status FROM billing_subscriptions").get() as {
          status: string;
        }
      ).status
    ).toBe("past_due");
    expect(
      (
        sqlite.prepare("SELECT status FROM access_keys").get() as {
          status: string;
        }
      ).status
    ).toBe("active");

    const partial = await postWebhook(env, {
      id: "evt_life_partial",
      type: "charge.refunded",
      data: {
        object: { id: "ch_life", customer: "cus_life_1", refunded: false },
      },
    });
    expect(await partial.json()).toEqual({ received: true, ignored: true });
    expect(
      (
        sqlite.prepare("SELECT status FROM billing_subscriptions").get() as {
          status: string;
        }
      ).status
    ).toBe("past_due");

    const refunded = await postWebhook(env, {
      id: "evt_life_refund",
      type: "charge.refunded",
      data: {
        object: { id: "ch_life", customer: "cus_life_1", refunded: true },
      },
    });
    expect(await refunded.json()).toEqual({ received: true, ignored: false });
    const refundReplay = await postWebhook(env, {
      id: "evt_life_refund",
      type: "charge.refunded",
      data: {
        object: { id: "ch_life", customer: "cus_life_1", refunded: true },
      },
    });
    expect(await refundReplay.json()).toEqual({
      received: true,
      duplicate: true,
    });
    expect(
      (
        sqlite.prepare("SELECT status FROM billing_subscriptions").get() as {
          status: string;
        }
      ).status
    ).toBe("refunded");
    expect(
      (
        sqlite.prepare("SELECT status FROM access_keys").get() as {
          status: string;
        }
      ).status
    ).toBe("revoked");

    const key = (
      sqlite.prepare("SELECT reveal_plaintext FROM access_keys").get() as {
        reveal_plaintext: string | null;
      }
    ).reveal_plaintext;
    expect(key).toBeNull();
  });
});

describe("billing portal email lookup", () => {
  it("shows the same confirmation for a known subscription and an unknown email", async () => {
    const { env, sentEmails } = setup();
    await postWebhook(env, {
      id: "evt_portal_checkout",
      type: "checkout.session.completed",
      data: {
        object: {
          id: "cs_test_portal1",
          mode: "subscription",
          payment_status: "paid",
          customer: "cus_portal_1",
          subscription: "sub_portal_1",
          customer_details: { email: "Ada@Example.com" },
          metadata: { product_key: HOLLOW_PRODUCT_KEY },
        },
      },
    });
    const before = sentEmails.length;

    const fetchSpy = vi.spyOn(globalThis, "fetch");
    const unknown = await worker.fetch(
      portalRequest("nobody@example.com", "203.0.113.20"),
      env,
      ctx
    );
    const unknownBody = await unknown.text();
    expect(fetchSpy).not.toHaveBeenCalled();
    expect(sentEmails).toHaveLength(before);

    let portalBody = "";
    fetchSpy.mockImplementation(async (_input, init) => {
      portalBody = String(init?.body ?? "");
      return new Response(
        JSON.stringify({
          url: "https://billing.stripe.com/p/session/test_portal",
        }),
        { status: 200, headers: { "Content-Type": "application/json" } }
      );
    });
    const known = await worker.fetch(
      portalRequest("ADA@example.com", "203.0.113.21"),
      env,
      ctx
    );
    const knownBody = await known.text();
    expect(known.status).toBe(unknown.status);
    expect(known.status).toBe(200);
    expect(knownBody).toBe(unknownBody);
    expect(knownBody).toBe(
      JSON.stringify({ ok: true, message: PORTAL_LINK_ACK })
    );
    expect(knownBody).not.toContain("Ada");
    expect(knownBody).not.toContain("cus_portal");

    const form = new URLSearchParams(portalBody);
    expect(form.get("customer")).toBe("cus_portal_1");
    expect(form.get("configuration")).toBe(DEFAULT_PORTAL_CONFIG_ID);
    expect(form.get("return_url")).toBe("https://hollowbrowser.com/orders");
    const portalMail = sentEmails.at(-1);
    expect(portalMail?.to).toBe("ada@example.com");
    expect(portalMail?.subject).toBe("Your Hollow billing portal link");
    expect(portalMail?.text).toContain(
      "https://billing.stripe.com/p/session/test_portal"
    );
  });

  it("rate-limits repeated lookups without saying whether the email exists", async () => {
    const { env } = setup();
    const bodies: string[] = [];
    for (let i = 0; i < 3; i++) {
      const res = await worker.fetch(
        portalRequest("repeat@example.com", "203.0.113.30"),
        env,
        ctx
      );
      expect(res.status).toBe(200);
      bodies.push(await res.text());
    }
    expect(new Set(bodies).size).toBe(1);
    const limited = await worker.fetch(
      portalRequest("repeat@example.com", "203.0.113.30"),
      env,
      ctx
    );
    expect(limited.status).toBe(429);
    expect(await limited.json()).toEqual({
      error: "Please try again in a moment.",
    });
    const invalid = await worker.fetch(
      portalRequest("not-an-email", "203.0.113.31"),
      env,
      ctx
    );
    expect(invalid.status).toBe(400);
  });

  it("asks for the purchase email on the orders page", () => {
    const markup = renderToStaticMarkup(createElement(BillingPortalLookup));
    expect(markup).toContain("Email me a billing portal link");
    expect(markup).toContain("Purchase email");
    expect(markup).toContain('type="email"');
    expect(markup).toContain("looks the same either way");
  });
});
