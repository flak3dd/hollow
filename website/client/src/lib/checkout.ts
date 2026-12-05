import { useState } from "react";
import { PRODUCT_FACTS } from "@shared/productFacts";

/**
 * Starts the live Stripe subscription checkout through the worker
 * (`POST /api/billing/checkout`) and redirects to the session URL.
 */
export function useCheckout() {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function start() {
    if (busy) return;
    setBusy(true);
    setError(null);
    const value = PRODUCT_FACTS.priceCents / 100;
    try {
      const win = window as unknown as {
        dataLayer?: Array<Record<string, unknown>>;
        fbq?: (...args: unknown[]) => void;
      };
      win.dataLayer?.push({
        event: "hollow_begin_checkout",
        currency: "USD",
        value,
      });
      win.fbq?.("track", "InitiateCheckout", { currency: "USD", value });

      const response = await fetch("/api/billing/checkout", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({}),
      });
      const payload = (await response.json().catch(() => ({}))) as {
        url?: string;
        error?: string;
      };
      if (!response.ok || !payload.url) {
        setError(
          payload.error ||
            "Checkout is temporarily unavailable. Please try again shortly."
        );
        return;
      }
      window.location.assign(payload.url);
    } catch {
      setError(
        "Could not reach checkout right now. Check your connection and try again."
      );
    } finally {
      setBusy(false);
    }
  }

  return { busy, error, start };
}
