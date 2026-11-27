import { createHash } from "node:crypto";

export type MetaConversionEventName =
  | "Lead"
  | "CompleteRegistration"
  | "StartTrial"
  | "Subscribe"
  | "Purchase";

export interface MetaCapiEventInput {
  eventName: MetaConversionEventName;
  /** Deterministic idempotency key (e.g., Stripe `evt_...` ID) for Meta deduplication. */
  eventId: string;
  eventTimeSec?: number;
  eventSourceUrl?: string;
  email?: string | null;
  externalId?: string | number | null;
  clientIpAddress?: string | null;
  clientUserAgent?: string | null;
  fbc?: string | null;
  fbclid?: string | null;
  fbp?: string | null;
  value?: number;
  currency?: string;
  predictedLtv?: number;
}

export interface MetaCapiResult {
  sent: boolean;
  reason?: string;
  eventsReceived?: number;
}

export function sha256Normalized(value: string): string {
  return createHash("sha256").update(value.trim().toLowerCase(), "utf8").digest("hex");
}

/**
 * Formats a raw `fbclid` query parameter into Meta's `fbc` click-ID format
 * (`fb.1.<creation_time_ms>.<fbclid>`) when a pre-formatted `fbc` is not already supplied.
 * Note: `fbclid` itself is case-sensitive and must NOT be lowercased!
 */
export function resolveMetaFbc(
  fbc?: string | null,
  fbclid?: string | null,
  timestampMs: number = Date.now()
): string | undefined {
  const trimmedFbc = fbc?.trim();
  if (trimmedFbc && trimmedFbc.startsWith("fb.")) {
    return trimmedFbc;
  }
  const trimmedClickId = fbclid?.trim();
  if (trimmedClickId) {
    return `fb.1.${Math.trunc(timestampMs)}.${trimmedClickId}`;
  }
  return undefined;
}

export function buildMetaCapiPayload(
  input: MetaCapiEventInput,
  testEventCode?: string
): Record<string, unknown> {
  const eventTime = input.eventTimeSec ?? Math.floor(Date.now() / 1000);
  const userData: Record<string, unknown> = {};

  if (input.email && input.email.trim()) {
    userData.em = [sha256Normalized(input.email)];
  }
  if (input.externalId !== undefined && input.externalId !== null && String(input.externalId).trim()) {
    userData.external_id = [sha256Normalized(String(input.externalId))];
  }
  if (input.clientIpAddress && input.clientIpAddress.trim()) {
    userData.client_ip_address = input.clientIpAddress.trim();
  }
  if (input.clientUserAgent && input.clientUserAgent.trim()) {
    userData.client_user_agent = input.clientUserAgent.trim();
  }

  const resolvedFbc = resolveMetaFbc(input.fbc, input.fbclid, eventTime * 1000);
  if (resolvedFbc) {
    userData.fbc = resolvedFbc;
  }
  if (input.fbp && input.fbp.trim()) {
    userData.fbp = input.fbp.trim();
  }

  const customData: Record<string, unknown> = {};
  if (typeof input.value === "number" && Number.isFinite(input.value)) {
    customData.value = Number(input.value.toFixed(2));
    customData.currency = (input.currency ?? "USD").trim().toUpperCase();
  }
  if (typeof input.predictedLtv === "number" && Number.isFinite(input.predictedLtv)) {
    customData.predicted_ltv = Number(input.predictedLtv.toFixed(2));
    if (!customData.currency) {
      customData.currency = (input.currency ?? "USD").trim().toUpperCase();
    }
  }

  const eventObj: Record<string, unknown> = {
    event_name: input.eventName,
    event_time: eventTime,
    event_id: input.eventId,
    action_source: "website",
    user_data: userData,
  };
  if (input.eventSourceUrl) {
    eventObj.event_source_url = input.eventSourceUrl;
  }
  if (Object.keys(customData).length > 0) {
    eventObj.custom_data = customData;
  }

  const payload: Record<string, unknown> = {
    data: [eventObj],
  };
  if (testEventCode && testEventCode.trim()) {
    payload.test_event_code = testEventCode.trim();
  }
  return payload;
}

/**
 * Privacy-preserving server-to-server Meta Conversions API sender.
 * Requires zero third-party client scripts (`fbevents.js`) in visitors' browsers.
 */
export async function sendMetaConversionEvent(
  input: MetaCapiEventInput,
  fetchImpl: typeof fetch = fetch
): Promise<MetaCapiResult> {
  const pixelId = process.env.META_PIXEL_ID?.trim();
  const accessToken = process.env.META_CAPI_ACCESS_TOKEN?.trim();
  if (!pixelId || !accessToken) {
    return { sent: false, reason: "not_configured" };
  }

  const graphVersion = process.env.META_GRAPH_VERSION?.trim() || "v22.0";
  const testEventCode = process.env.META_TEST_EVENT_CODE?.trim();
  const payload = buildMetaCapiPayload(input, testEventCode);
  const endpoint = `https://graph.facebook.com/${encodeURIComponent(graphVersion)}/${encodeURIComponent(pixelId)}/events?access_token=${encodeURIComponent(accessToken)}`;

  const res = await fetchImpl(endpoint, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
  });

  if (!res.ok) {
    const body = await res.text().catch(() => "");
    throw new Error(`Meta CAPI HTTP ${res.status}: ${body.slice(0, 300)}`);
  }

  const json = (await res.json()) as { events_received?: number };
  return { sent: true, eventsReceived: json.events_received ?? 1 };
}

export async function dispatchStripeOrderToMetaCapi(params: {
  stripeEventId: string;
  eventCreatedSec: number;
  userId: number;
  licenseStatus: "trialing" | "active" | "canceled" | "past_due";
  customerEmail?: string | null;
  amountCents?: number | null;
  currency?: string | null;
  fbc?: string | null;
  fbclid?: string | null;
  fbp?: string | null;
}): Promise<void> {
  try {
    const isTrial = params.licenseStatus === "trialing";
    const valueDollars =
      typeof params.amountCents === "number" && params.amountCents > 0
        ? params.amountCents / 100
        : isTrial
          ? 0
          : 9.99;

    await sendMetaConversionEvent({
      eventName: isTrial ? "StartTrial" : "Subscribe",
      eventId: params.stripeEventId,
      eventTimeSec: params.eventCreatedSec,
      eventSourceUrl: process.env.HOLLOW_PUBLIC_ORIGIN || "https://hollowbrowser.com",
      email: params.customerEmail,
      externalId: params.userId,
      fbc: params.fbc,
      fbclid: params.fbclid,
      fbp: params.fbp,
      value: valueDollars,
      currency: params.currency ?? "USD",
      predictedLtv: 9.99,
    });
  } catch (error) {
    console.warn(
      "Meta CAPI dispatch skipped after webhook commit:",
      error instanceof Error ? error.message : "unknown error"
    );
  }
}
