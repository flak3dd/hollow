import { resolvePurchaseValue } from "@shared/purchaseValue";

declare global {
  interface Window {
    gtag?: (...args: unknown[]) => void;
    dataLayer?: Array<Record<string, unknown>>;
  }
}

const ANALYTICS_EVENT_ID_RE = /^[0-9a-f]{64}$/;
const GA4_ID_RE = /^G-[A-Z0-9]+$/;

export function purchaseStorageKey(eventId: string): string {
  return `hollow-purchase:${eventId}`;
}

interface KeyValueStore {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

export interface PurchaseFireInput {
  eventId: string;
  amountTotalCents?: number | null;
  currency?: string | null;
  ga4MeasurementId?: string | null;
  storage?: KeyValueStore | null;
  fbq?: (...args: unknown[]) => void;
  gtag?: (...args: unknown[]) => void;
  dataLayer?: Array<Record<string, unknown>>;
}

/**
 * Fires one browser Purchase for a confirmed checkout. Meta dedupes on
 * eventID; GA4 dedupes on transaction_id. Both are the one-way
 * analyticsEventId from checkout status, never the Stripe session id.
 * A second call with the same id does nothing.
 */
export function firePurchaseOnce(input: PurchaseFireInput): boolean {
  const eventId = input.eventId.trim();
  if (!ANALYTICS_EVENT_ID_RE.test(eventId)) return false;

  const storage =
    input.storage === undefined
      ? typeof sessionStorage !== "undefined"
        ? sessionStorage
        : null
      : input.storage;
  const key = purchaseStorageKey(eventId);
  if (storage?.getItem(key)) return false;

  const { value, currency } = resolvePurchaseValue(
    input.amountTotalCents,
    input.currency
  );
  const fbq =
    input.fbq ?? (typeof window !== "undefined" ? window.fbq : undefined);
  const gtag =
    input.gtag ?? (typeof window !== "undefined" ? window.gtag : undefined);
  const dataLayer =
    input.dataLayer ??
    (typeof window !== "undefined" ? window.dataLayer : undefined);

  try {
    fbq?.("track", "Purchase", { value, currency }, { eventID: eventId });
  } catch {
    // A blocked pixel must not break the confirmation page.
  }

  const measurementId = input.ga4MeasurementId?.trim() ?? "";
  if (GA4_ID_RE.test(measurementId)) {
    try {
      gtag?.("config", measurementId, { send_page_view: false });
      gtag?.("event", "purchase", {
        send_to: measurementId,
        transaction_id: eventId,
        event_id: eventId,
        value,
        currency,
        items: [
          {
            item_id: "hollow-macos",
            item_name: "Hollow for macOS",
            price: value,
            quantity: 1,
          },
        ],
      });
    } catch {
      // gtag blocked.
    }
  }

  if (Array.isArray(dataLayer)) {
    dataLayer.push({
      event: "purchase",
      event_id: eventId,
      transaction_id: eventId,
      value,
      currency,
    });
  }

  storage?.setItem(key, "1");
  return true;
}
