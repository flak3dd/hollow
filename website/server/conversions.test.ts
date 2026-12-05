import { afterEach, describe, expect, it, vi } from "vitest";
import worker, { type Env, type WorkerExecutionContext } from "../worker/index";
import { createSqliteD1 } from "./testD1";
import {
  HOLLOW_PRODUCT_KEY,
  handleCheckoutStatus,
  handleTrialStart,
} from "../worker/billing";
import {
  analyticsEventId,
  reportPurchase,
  reportStartTrial,
} from "../worker/conversions";
import {
  PURCHASE_FALLBACK_CURRENCY,
  PURCHASE_FALLBACK_VALUE,
  resolvePurchaseValue,
} from "../shared/purchaseValue";
import { firePurchaseOnce } from "../client/src/lib/conversion-events";

const dummyCtx: WorkerExecutionContext = { waitUntil() {} };
const GA_SECRET = "ga-secret-not-for-logs";
const META_TOKEN = "meta-token-not-for-logs";
const PIXEL = "2185965598683269";
const MEASUREMENT = "G-TESTHOLLOW1";

function memoryStorage() {
  const map = new Map<string, string>();
  return {
    getItem: (key: string) => map.get(key) ?? null,
    setItem: (key: string, value: string) => {
      map.set(key, value);
    },
  };
}

async function sha256Hex(value: string): Promise<string> {
  const digest = await crypto.subtle.digest(
    "SHA-256",
    new TextEncoder().encode(value)
  );
  return Array.from(new Uint8Array(digest))
    .map(byte => byte.toString(16).padStart(2, "0"))
    .join("");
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

function analyticsEnv(overrides?: Partial<Env>): Env {
  const { db } = createSqliteD1();
  return {
    BILLING_DB: db,
    STRIPE_SECRET_KEY: "sk_test_mock_key",
    STRIPE_WEBHOOK_SECRET: "whsec_test_secret_12345",
    HOLLOW_SALES_ENABLED: "true",
    HOLLOW_PUBLIC_ORIGIN: "https://hollowbrowser.com",
    HOLLOW_GA4_MEASUREMENT_ID: MEASUREMENT,
    HOLLOW_GA4_API_SECRET: GA_SECRET,
    HOLLOW_META_PIXEL_ID: PIXEL,
    HOLLOW_META_CAPI_ACCESS_TOKEN: META_TOKEN,
    ...overrides,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe("purchase value", () => {
  it("uses the Stripe amount when present and otherwise US$9.99", () => {
    expect(resolvePurchaseValue(1099, "usd")).toEqual({
      value: 10.99,
      currency: "USD",
    });
    expect(resolvePurchaseValue(2500, "aud")).toEqual({
      value: 25,
      currency: "AUD",
    });
    expect(resolvePurchaseValue(null, null)).toEqual({
      value: PURCHASE_FALLBACK_VALUE,
      currency: PURCHASE_FALLBACK_CURRENCY,
    });
    expect(PURCHASE_FALLBACK_VALUE).toBe(9.99);
    expect(resolvePurchaseValue(0, "usd").value).toBe(9.99);
    expect(resolvePurchaseValue(999, "us").currency).toBe("USD");
  });
});

describe("browser purchase event", () => {
  it("fires Purchase once with the checkout session id and does not repeat", () => {
    const storage = memoryStorage();
    const fbq = vi.fn();
    const gtag = vi.fn();
    const dataLayer: Array<Record<string, unknown>> = [];
    const eventId = "a".repeat(64);
    const input = {
      eventId,
      amountTotalCents: 1099,
      currency: "usd",
      ga4MeasurementId: MEASUREMENT,
      storage,
      fbq,
      gtag,
      dataLayer,
    };
    expect(firePurchaseOnce(input)).toBe(true);
    expect(firePurchaseOnce(input)).toBe(false);
    expect(fbq).toHaveBeenCalledTimes(1);
    expect(fbq).toHaveBeenCalledWith(
      "track",
      "Purchase",
      { value: 10.99, currency: "USD" },
      { eventID: eventId }
    );
    expect(gtag).toHaveBeenCalledWith(
      "event",
      "purchase",
      expect.objectContaining({
        send_to: MEASUREMENT,
        transaction_id: eventId,
        event_id: eventId,
        value: 10.99,
        currency: "USD",
      })
    );
    expect(dataLayer).toEqual([
      {
        event: "purchase",
        event_id: eventId,
        transaction_id: eventId,
        value: 10.99,
        currency: "USD",
      },
    ]);
    expect(firePurchaseOnce({ ...input, eventId: "not-a-session" })).toBe(
      false
    );
    expect(firePurchaseOnce({ ...input, eventId: "cs_live_abc123" })).toBe(
      false
    );
  });

  it("falls back to US$9.99 and skips gtag when no measurement id is configured", () => {
    const gtag = vi.fn();
    const fbq = vi.fn();
    expect(
      firePurchaseOnce({
        eventId: "b".repeat(64),
        amountTotalCents: null,
        currency: null,
        ga4MeasurementId: null,
        storage: memoryStorage(),
        fbq,
        gtag,
        dataLayer: [],
      })
    ).toBe(true);
    expect(fbq).toHaveBeenCalledWith(
      "track",
      "Purchase",
      { value: 9.99, currency: "USD" },
      { eventID: "b".repeat(64) }
    );
    expect(gtag).not.toHaveBeenCalled();
  });
});

describe("server purchase and trial events", () => {
  it("does nothing when measurement secrets are unset", async () => {
    const fetchSpy = vi.spyOn(globalThis, "fetch");
    const result = await reportPurchase(
      {},
      { eventId: "c".repeat(64), email: "buyer@example.com" }
    );
    expect(result).toEqual({ ga4: "skipped", meta: "skipped" });
    expect(await reportStartTrial({}, { eventId: "a".repeat(64) })).toEqual({
      ga4: "skipped",
      meta: "skipped",
    });
    expect(fetchSpy).not.toHaveBeenCalled();
  });

  it("posts Purchase to GA4 and Meta with the session id and without the raw email", async () => {
    const calls: Array<{ url: string; body: string }> = [];
    vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
      calls.push({ url: String(input), body: String(init?.body ?? "") });
      return new Response(null, { status: 204 });
    });
    const result = await reportPurchase(
      {
        HOLLOW_GA4_MEASUREMENT_ID: MEASUREMENT,
        HOLLOW_GA4_API_SECRET: GA_SECRET,
        HOLLOW_META_PIXEL_ID: PIXEL,
        HOLLOW_META_CAPI_ACCESS_TOKEN: META_TOKEN,
      },
      {
        eventId: "d".repeat(64),
        amountTotalCents: null,
        currency: null,
        email: "Buyer@Example.com",
        eventSourceUrl: "https://hollowbrowser.com/orders",
        eventTimeSec: 1_700_000_000,
      }
    );
    expect(result).toEqual({ ga4: "sent", meta: "sent" });
    expect(calls).toHaveLength(2);
    const ga = calls.find(call => call.url.includes("google-analytics.com"));
    const meta = calls.find(call => call.url.includes("graph.facebook.com"));
    expect(ga?.url).toContain(`measurement_id=${MEASUREMENT}`);
    expect(ga?.url).toContain(`api_secret=${GA_SECRET}`);
    const gaBody = JSON.parse(ga?.body ?? "{}") as {
      events: Array<{ name: string; params: Record<string, unknown> }>;
    };
    expect(gaBody.events[0]).toMatchObject({
      name: "purchase",
      params: {
        transaction_id: "d".repeat(64),
        event_id: "d".repeat(64),
        value: 9.99,
        currency: "USD",
      },
    });
    expect(meta?.url).toContain(`/${PIXEL}/events`);
    expect(meta?.url).toContain(`access_token=${META_TOKEN}`);
    const metaBody = JSON.parse(meta?.body ?? "{}") as {
      data: Array<Record<string, unknown>>;
    };
    const emailHash = await sha256Hex("buyer@example.com");
    expect(metaBody.data[0]).toMatchObject({
      event_name: "Purchase",
      event_id: "d".repeat(64),
      custom_data: {
        value: 9.99,
        currency: "USD",
        order_id: "d".repeat(64),
      },
      user_data: { em: [emailHash] },
    });
    expect(meta?.body).not.toContain("Buyer@Example.com");
    expect(meta?.body).not.toContain("buyer@example.com");
  });

  it("fires Purchase once from checkout.session.completed and exposes only the public measurement id", async () => {
    const env = analyticsEnv();
    const calls: string[] = [];
    const bodies: string[] = [];
    vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
      calls.push(String(input));
      bodies.push(String(init?.body ?? ""));
      return new Response(null, { status: 204 });
    });
    const webhookSecret = env.STRIPE_WEBHOOK_SECRET!;
    const payload = JSON.stringify({
      id: "evt_purchase_1",
      type: "checkout.session.completed",
      data: {
        object: {
          id: "cs_live_hollowpurchase",
          payment_status: "paid",
          customer: "cus_purchase",
          subscription: "sub_purchase",
          amount_total: 1099,
          currency: "usd",
          customer_details: { email: "ada@hollowbrowser.com", name: "Ada" },
          metadata: { product_key: HOLLOW_PRODUCT_KEY, app: "hollow" },
        },
      },
    });
    const send = async (body: string, idSuffix: string) => {
      const signed =
        idSuffix === "dup"
          ? body
          : body.replace("evt_purchase_1", `evt_purchase_${idSuffix}`);
      return worker.fetch(
        new Request("https://hollowbrowser.com/api/stripe/webhook", {
          method: "POST",
          headers: {
            "stripe-signature": await signStripePayload(signed, webhookSecret),
          },
          body: signed,
        }),
        env,
        dummyCtx
      );
    };
    const first = await send(payload, "dup");
    expect(first.status).toBe(200);
    expect(await first.json()).toEqual({ received: true, ignored: false });
    expect(
      calls.filter(url => url.includes("google-analytics.com"))
    ).toHaveLength(1);
    expect(
      calls.filter(url => url.includes("graph.facebook.com"))
    ).toHaveLength(1);
    const gaBodyWait = calls.find(url => url.includes(GA_SECRET));
    expect(gaBodyWait).toBeTruthy();

    const replay = await send(payload, "dup");
    expect(await replay.json()).toEqual({ received: true, duplicate: true });
    expect(calls).toHaveLength(2);
    const purchaseEventId = await analyticsEventId(
      undefined,
      "cs_live_hollowpurchase"
    );
    expect(bodies.join("\n")).toContain(purchaseEventId);
    expect(bodies.join("\n")).not.toContain("cs_live_hollowpurchase");

    const status = await handleCheckoutStatus(
      new URL(
        "https://hollowbrowser.com/api/billing/checkout-status?session_id=cs_live_hollowpurchase"
      ),
      env
    );
    const statusJson = (await status.json()) as {
      state: string;
      ga4MeasurementId: string | null;
      accessKey: string | null;
      accessKeyReveal: string;
      analyticsEventId: string;
    };
    expect(statusJson.state).toBe("confirmed");
    expect(statusJson.ga4MeasurementId).toBe(MEASUREMENT);
    expect(statusJson.accessKey).toBeNull();
    expect(statusJson.accessKeyReveal).toBe("email_required");
    expect(statusJson.analyticsEventId).toBe(purchaseEventId);
    expect(JSON.stringify(statusJson)).not.toContain("cs_live_hollowpurchase");
    expect(JSON.stringify(statusJson)).not.toContain(GA_SECRET);
    expect(JSON.stringify(statusJson)).not.toContain(META_TOKEN);

    const other = JSON.stringify({
      id: "evt_other_app",
      type: "checkout.session.completed",
      data: {
        object: {
          id: "cs_live_otherapp",
          payment_status: "paid",
          metadata: { product_key: "someone-else" },
        },
      },
    });
    await worker.fetch(
      new Request("https://hollowbrowser.com/api/stripe/webhook", {
        method: "POST",
        headers: {
          "stripe-signature": await signStripePayload(other, webhookSecret),
        },
        body: other,
      }),
      env,
      dummyCtx
    );
    expect(calls).toHaveLength(2);
  });

  it("sends StartTrial only the first time a device is recorded", async () => {
    const env = analyticsEnv();
    const bodies: string[] = [];
    vi.spyOn(globalThis, "fetch").mockImplementation(async (_input, init) => {
      bodies.push(String(init?.body ?? ""));
      return new Response(null, { status: 200 });
    });
    const device = "ab".repeat(32);
    const request = () =>
      new Request("https://hollowbrowser.com/api/trial/start", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ deviceId: device }),
      });
    expect((await worker.fetch(request(), env, dummyCtx)).status).toBe(200);
    expect((await worker.fetch(request(), env, dummyCtx)).status).toBe(200);
    const trialEvents = bodies.filter(body => body.includes("StartTrial"));
    expect(trialEvents).toHaveLength(1);
    const gaEvents = bodies.filter(body => body.includes("start_trial"));
    expect(gaEvents).toHaveLength(1);
    const deviceHash = await sha256Hex(`hollow-trial-v1:${device}`);
    expect(trialEvents[0]).toContain(deviceHash);
    expect(trialEvents[0]).not.toContain(device);
    const parsed = JSON.parse(trialEvents[0]) as {
      data: Array<{ event_name: string; event_id: string }>;
    };
    expect(parsed.data[0]).toMatchObject({
      event_name: "StartTrial",
      event_id: deviceHash,
    });
  });

  it("still returns the trial when analytics is not configured", async () => {
    const fetchSpy = vi.spyOn(globalThis, "fetch");
    const env = analyticsEnv({
      HOLLOW_GA4_MEASUREMENT_ID: undefined,
      HOLLOW_GA4_API_SECRET: " ",
      HOLLOW_META_PIXEL_ID: undefined,
      HOLLOW_META_CAPI_ACCESS_TOKEN: undefined,
    });
    const res = await handleTrialStart(
      new Request("https://hollowbrowser.com/api/trial/start", {
        method: "POST",
        body: JSON.stringify({ deviceId: "cd".repeat(32) }),
      }),
      env,
      Date.parse("2026-12-02T00:00:00Z")
    );
    expect(res.status).toBe(200);
    expect(await res.json()).toMatchObject({ active: true, trialDays: 7 });
    expect(fetchSpy).not.toHaveBeenCalled();
  });
});
