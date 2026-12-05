import { describe, expect, it } from "vitest";
import worker, { type Env, type WorkerExecutionContext } from "../worker/index";
import { createSqliteD1 } from "./testD1";
import {
  HOLLOW_PRODUCT_KEY,
  PORTAL_SESSION_IP_LIMIT,
  RESEND_IP_LIMIT,
  TRIAL_IP_LIMIT,
  VERIFY_IP_LIMIT,
  type EmailMessageBuilder,
} from "../worker/billing";

const ctx: WorkerExecutionContext = { waitUntil() {} };

function env(): Env {
  const { db } = createSqliteD1();
  return {
    BILLING_DB: db,
    EMAIL: {
      async send(_message: EmailMessageBuilder) {
        return { messageId: "m" };
      },
    },
    STRIPE_SECRET_KEY: "sk_test_mock_key",
    STRIPE_WEBHOOK_SECRET: "whsec_rate_limit",
    HOLLOW_SALES_ENABLED: "true",
  };
}

async function post(url: string, body: unknown, ip: string, target: Env) {
  return worker.fetch(
    new Request(url, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        "CF-Connecting-IP": ip,
      },
      body: JSON.stringify(body),
    }),
    target,
    ctx
  );
}

describe("public billing rate limits", () => {
  it("returns 429 on licence verify, trial start, resend, and the session portal", async () => {
    const target = env();
    const cases: Array<{
      url: string;
      limit: number;
      ip: string;
      body: unknown;
    }> = [
      {
        url: "https://hollowbrowser.com/api/license/verify",
        limit: VERIFY_IP_LIMIT,
        ip: "203.0.113.50",
        body: { accessKey: "nope", email: "a@b.co" },
      },
      {
        url: "https://hollowbrowser.com/api/trial/start",
        limit: TRIAL_IP_LIMIT,
        ip: "203.0.113.51",
        body: { deviceId: "zz" },
      },
      {
        url: "https://hollowbrowser.com/api/billing/resend-email",
        limit: RESEND_IP_LIMIT,
        ip: "203.0.113.52",
        body: { sessionId: "cs_test_x", email: "a@b.co" },
      },
      {
        url: "https://hollowbrowser.com/api/billing/portal",
        limit: PORTAL_SESSION_IP_LIMIT,
        ip: "203.0.113.53",
        body: { sessionId: "cs_test_x", email: "a@b.co" },
      },
    ];
    for (const item of cases) {
      let last = 0;
      for (let i = 0; i < item.limit; i++) {
        last = (await post(item.url, item.body, item.ip, target)).status;
        expect(last).not.toBe(429);
      }
      const limited = await post(item.url, item.body, item.ip, target);
      expect(limited.status).toBe(429);
      expect(await limited.json()).toEqual({
        error: "Please try again in a moment.",
      });
    }
  });
});

describe("webhook claim", () => {
  it("processes one of two concurrent deliveries", async () => {
    const { db } = createSqliteD1();
    const sent: string[] = [];
    const target: Env = {
      BILLING_DB: db,
      EMAIL: {
        async send(message) {
          sent.push(String(message.text ?? ""));
          return { messageId: `m${sent.length}` };
        },
      },
      STRIPE_WEBHOOK_SECRET: "whsec_claim",
      HOLLOW_SALES_ENABLED: "true",
    };
    const body = JSON.stringify({
      id: "evt_claim_1",
      type: "checkout.session.completed",
      data: {
        object: {
          id: "cs_test_claim1",
          mode: "payment",
          payment_status: "paid",
          payment_intent: "pi_claim",
          customer: "cus_claim",
          amount_total: 1999,
          currency: "usd",
          customer_details: { email: "claim@example.com", name: "C" },
          metadata: { product_key: HOLLOW_PRODUCT_KEY, app: "hollow" },
        },
      },
    });
    const timestamp = Math.floor(Date.now() / 1000);
    const key = await crypto.subtle.importKey(
      "raw",
      new TextEncoder().encode("whsec_claim"),
      { name: "HMAC", hash: "SHA-256" },
      false,
      ["sign"]
    );
    const sigBuf = await crypto.subtle.sign(
      "HMAC",
      key,
      new TextEncoder().encode(`${timestamp}.${body}`)
    );
    const sig = Array.from(new Uint8Array(sigBuf))
      .map(b => b.toString(16).padStart(2, "0"))
      .join("");
    const request = () =>
      new Request("https://hollowbrowser.com/api/stripe/webhook", {
        method: "POST",
        headers: { "stripe-signature": `t=${timestamp},v1=${sig}` },
        body,
      });
    const [a, b] = await Promise.all([
      worker.fetch(request(), target, ctx),
      worker.fetch(request(), target, ctx),
    ]);
    const statuses = [a.status, b.status].sort();
    expect(statuses).toEqual([200, 200]);
    const payloads = [await a.json(), await b.json()] as Array<{
      duplicate?: boolean;
    }>;
    expect(payloads.filter(item => item.duplicate).length).toBe(1);
    expect(sent).toHaveLength(1);
  });
});
