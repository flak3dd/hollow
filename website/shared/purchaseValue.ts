import { PRODUCT_FACTS } from "./productFacts";

/** US$9.99, from the same product fact the checkout buttons use. */
export const PURCHASE_FALLBACK_VALUE = PRODUCT_FACTS.priceCents / 100;
export const PURCHASE_FALLBACK_CURRENCY = "USD";

/**
 * Stripe `amount_total` is minor units. Use it when it is a positive amount
 * with a 3-letter currency; otherwise the published subscription price.
 */
export function resolvePurchaseValue(
  amountTotalCents: number | null | undefined,
  currency: string | null | undefined
): { value: number; currency: string } {
  const cents =
    typeof amountTotalCents === "number" && Number.isFinite(amountTotalCents)
      ? Math.round(amountTotalCents)
      : null;
  const code = (currency ?? "").trim().toUpperCase();
  if (cents !== null && cents > 0 && /^[A-Z]{3}$/.test(code)) {
    return { value: cents / 100, currency: code };
  }
  return {
    value: PURCHASE_FALLBACK_VALUE,
    currency: PURCHASE_FALLBACK_CURRENCY,
  };
}
