import { resolvePurchaseValue } from "../shared/purchaseValue";

/**
 * Server-side Purchase and StartTrial.
 *
 * GA4 Measurement Protocol and the Meta Conversions API run only when their
 * Worker env values are non-empty. Missing config is a skip, not an error:
 * checkout, licensing, and trials still succeed. Secrets are never logged.
 *
 *   HOLLOW_GA4_MEASUREMENT_ID       public G- id
 *   HOLLOW_GA4_API_SECRET           secret
 *   HOLLOW_META_PIXEL_ID            public pixel id (same pixel as the site tag)
 *   HOLLOW_META_CAPI_ACCESS_TOKEN   secret
 *   HOLLOW_ANALYTICS_EVENT_SECRET   secret used to HMAC checkout session ids
 */
export interface AnalyticsEnv {
  HOLLOW_GA4_MEASUREMENT_ID?: string;
  HOLLOW_GA4_API_SECRET?: string;
  HOLLOW_META_PIXEL_ID?: string;
  HOLLOW_META_CAPI_ACCESS_TOKEN?: string;
  HOLLOW_ANALYTICS_EVENT_SECRET?: string;
}

export type AnalyticsDelivery = "skipped" | "sent" | "failed";

export interface AnalyticsResult {
  ga4: AnalyticsDelivery;
  meta: AnalyticsDelivery;
}

const ANALYTICS_TIMEOUT_MS = 4000;
const GA4_ID_RE = /^G-[A-Z0-9]+$/;
const PIXEL_ID_RE = /^\d{5,20}$/;
const META_GRAPH_VERSION = "v23.0";

function configured(value: string | undefined): string | null {
  const trimmed = value?.trim() ?? "";
  return trimmed.length > 0 ? trimmed : null;
}

function bytesToHex(bytes: Uint8Array): string {
  return Array.from(bytes)
    .map(byte => byte.toString(16).padStart(2, "0"))
    .join("");
}

/**
 * One-way id for a Purchase. Browser and server both use this value so GA4
 * and Meta can dedupe, and neither payload contains the checkout session id.
 * With HOLLOW_ANALYTICS_EVENT_SECRET set, the id is an HMAC. Without it, the
 * id is still a SHA-256 and the raw session id is not sent.
 */
export async function analyticsEventId(
  secret: string | undefined,
  sessionId: string
): Promise<string> {
  const material = secret?.trim() ?? "";
  const encodedId = new TextEncoder().encode(sessionId);
  if (material) {
    const key = await crypto.subtle.importKey(
      "raw",
      new TextEncoder().encode(material),
      { name: "HMAC", hash: "SHA-256" },
      false,
      ["sign"]
    );
    const sig = await crypto.subtle.sign("HMAC", key, encodedId);
    return bytesToHex(new Uint8Array(sig));
  }
  const digest = await crypto.subtle.digest(
    "SHA-256",
    new TextEncoder().encode(`hollow-purchase:${sessionId}`)
  );
  return bytesToHex(new Uint8Array(digest));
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

async function clientIdFor(eventId: string): Promise<string> {
  const hex = await sha256Hex(`hollow-analytics:${eventId}`);
  const high = BigInt(`0x${hex.slice(0, 12)}`).toString(10);
  const low = BigInt(`0x${hex.slice(12, 24)}`).toString(10);
  return `${high}.${low}`;
}

function ga4Credentials(
  env: AnalyticsEnv
): { measurementId: string; apiSecret: string } | null {
  const measurementId = configured(env.HOLLOW_GA4_MEASUREMENT_ID);
  const apiSecret = configured(env.HOLLOW_GA4_API_SECRET);
  if (!measurementId || !apiSecret || !GA4_ID_RE.test(measurementId)) {
    return null;
  }
  return { measurementId, apiSecret };
}

function metaCredentials(
  env: AnalyticsEnv
): { pixelId: string; accessToken: string } | null {
  const pixelId = configured(env.HOLLOW_META_PIXEL_ID);
  const accessToken = configured(env.HOLLOW_META_CAPI_ACCESS_TOKEN);
  if (!pixelId || !accessToken || !PIXEL_ID_RE.test(pixelId)) return null;
  return { pixelId, accessToken };
}

async function postJson(
  url: string,
  body: unknown,
  fetchImpl: typeof fetch
): Promise<boolean> {
  try {
    const response = await fetchImpl(url, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
      signal: AbortSignal.timeout(ANALYTICS_TIMEOUT_MS),
    });
    if (!response.ok) {
      console.error("Analytics endpoint rejected an event:", response.status);
      return false;
    }
    return true;
  } catch (err) {
    console.error(
      "Analytics request failed:",
      err instanceof Error ? err.message : "unknown error"
    );
    return false;
  }
}

async function metaUserData(
  email: string | null | undefined,
  eventId: string
): Promise<Record<string, string[]>> {
  const normalized = email?.trim().toLowerCase() ?? "";
  if (/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(normalized)) {
    return { em: [await sha256Hex(normalized)] };
  }
  return { external_id: [await sha256Hex(eventId)] };
}

export interface PurchaseInput {
  eventId: string;
  amountTotalCents?: number | null;
  currency?: string | null;
  email?: string | null;
  eventSourceUrl?: string | null;
  eventTimeSec?: number;
}

const PURCHASE_EVENT_ID_RE = /^[0-9a-f]{64}$/;

export async function reportPurchase(
  env: AnalyticsEnv,
  input: PurchaseInput,
  fetchImpl: typeof fetch = fetch
): Promise<AnalyticsResult> {
  const eventId = input.eventId.trim();
  // Refuse checkout session ids. Callers pass analyticsEventId().
  if (!PURCHASE_EVENT_ID_RE.test(eventId)) {
    return { ga4: "skipped", meta: "skipped" };
  }
  const { value, currency } = resolvePurchaseValue(
    input.amountTotalCents,
    input.currency
  );
  const eventTimeSec = input.eventTimeSec ?? Math.floor(Date.now() / 1000);
  const ga4 = ga4Credentials(env);
  const meta = metaCredentials(env);
  const result: AnalyticsResult = {
    ga4: ga4 ? "failed" : "skipped",
    meta: meta ? "failed" : "skipped",
  };

  const jobs: Array<Promise<void>> = [];
  if (ga4) {
    const clientId = await clientIdFor(eventId);
    const url =
      "https://www.google-analytics.com/mp/collect" +
      `?measurement_id=${encodeURIComponent(ga4.measurementId)}` +
      `&api_secret=${encodeURIComponent(ga4.apiSecret)}`;
    jobs.push(
      postJson(
        url,
        {
          client_id: clientId,
          events: [
            {
              name: "purchase",
              params: {
                transaction_id: eventId,
                event_id: eventId,
                value,
                currency,
                engagement_time_msec: 1,
                items: [
                  {
                    item_id: "hollow-macos",
                    item_name: "Hollow for macOS",
                    price: value,
                    quantity: 1,
                  },
                ],
              },
            },
          ],
        },
        fetchImpl
      ).then(ok => {
        result.ga4 = ok ? "sent" : "failed";
      })
    );
  }
  if (meta) {
    const userData = await metaUserData(input.email, eventId);
    const url =
      `https://graph.facebook.com/${META_GRAPH_VERSION}/` +
      `${encodeURIComponent(meta.pixelId)}/events` +
      `?access_token=${encodeURIComponent(meta.accessToken)}`;
    jobs.push(
      postJson(
        url,
        {
          data: [
            {
              event_name: "Purchase",
              event_time: eventTimeSec,
              event_id: eventId,
              action_source: "website",
              event_source_url:
                input.eventSourceUrl?.trim() ||
                "https://hollowbrowser.com/orders",
              user_data: userData,
              custom_data: {
                value,
                currency,
                order_id: eventId,
              },
            },
          ],
        },
        fetchImpl
      ).then(ok => {
        result.meta = ok ? "sent" : "failed";
      })
    );
  }
  await Promise.all(jobs);
  return result;
}

export interface StartTrialInput {
  /** Stable id already hashed by the trial ledger. Not the raw device id. */
  eventId: string;
  eventTimeSec?: number;
}

export async function reportStartTrial(
  env: AnalyticsEnv,
  input: StartTrialInput,
  fetchImpl: typeof fetch = fetch
): Promise<AnalyticsResult> {
  const eventId = input.eventId.trim();
  if (!eventId) return { ga4: "skipped", meta: "skipped" };
  const eventTimeSec = input.eventTimeSec ?? Math.floor(Date.now() / 1000);
  const ga4 = ga4Credentials(env);
  const meta = metaCredentials(env);
  const result: AnalyticsResult = {
    ga4: ga4 ? "failed" : "skipped",
    meta: meta ? "failed" : "skipped",
  };
  const jobs: Array<Promise<void>> = [];
  if (ga4) {
    const clientId = await clientIdFor(eventId);
    const url =
      "https://www.google-analytics.com/mp/collect" +
      `?measurement_id=${encodeURIComponent(ga4.measurementId)}` +
      `&api_secret=${encodeURIComponent(ga4.apiSecret)}`;
    jobs.push(
      postJson(
        url,
        {
          client_id: clientId,
          events: [
            {
              name: "start_trial",
              params: {
                event_id: eventId,
                engagement_time_msec: 1,
              },
            },
          ],
        },
        fetchImpl
      ).then(ok => {
        result.ga4 = ok ? "sent" : "failed";
      })
    );
  }
  if (meta) {
    const url =
      `https://graph.facebook.com/${META_GRAPH_VERSION}/` +
      `${encodeURIComponent(meta.pixelId)}/events` +
      `?access_token=${encodeURIComponent(meta.accessToken)}`;
    jobs.push(
      postJson(
        url,
        {
          data: [
            {
              event_name: "StartTrial",
              event_time: eventTimeSec,
              event_id: eventId,
              action_source: "other",
              user_data: {
                external_id: [await sha256Hex(eventId)],
              },
            },
          ],
        },
        fetchImpl
      ).then(ok => {
        result.meta = ok ? "sent" : "failed";
      })
    );
  }
  await Promise.all(jobs);
  return result;
}

export function publicGa4MeasurementId(env: AnalyticsEnv): string | null {
  const measurementId = configured(env.HOLLOW_GA4_MEASUREMENT_ID);
  if (!measurementId || !GA4_ID_RE.test(measurementId)) return null;
  return measurementId;
}
