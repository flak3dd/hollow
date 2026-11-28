import { TRPCError } from "@trpc/server";
import { desc, eq } from "drizzle-orm";
import Stripe from "stripe";
import { z } from "zod";
import { purchases } from "../drizzle/schema";
import { getDb } from "./db";
import { protectedProcedure, publicProcedure, router } from "./_core/trpc";

/**
 * A deliberate engineering gate, not a setting a visitor can change. Do not
 * switch this on until release, real delivery/licensing, terms, price, billing,
 * origin and verified webhook fulfilment are implemented and tested.
 * Subscription checkout (with a 7-day trial) is scaffolded behind this gate;
 * license issuance is not yet live.
 */
export const SALES_RELEASE_READY = false;
export const PRODUCT_KEY = "hollow-macos";

export function stripeClient(): Stripe {
  const key = process.env.STRIPE_SECRET_KEY;
  if (!key) throw new Error("Stripe is not configured.");
  return new Stripe(key);
}

function salesSetup() {
  const price = process.env.HOLLOW_STRIPE_PRICE_ID;
  const publicOrigin = process.env.HOLLOW_PUBLIC_ORIGIN;
  if (!SALES_RELEASE_READY || process.env.HOLLOW_SALES_ENABLED !== "true" || !price || !publicOrigin) {
    throw new TRPCError({ code: "PRECONDITION_FAILED", message: "Purchasing is not available yet." });
  }
  let origin: URL;
  try { origin = new URL(publicOrigin); } catch { throw new TRPCError({ code: "PRECONDITION_FAILED", message: "Purchasing is not configured." }); }
  if (origin.protocol !== "https:" || origin.origin !== publicOrigin || origin.username || origin.password) {
    throw new TRPCError({ code: "PRECONDITION_FAILED", message: "Purchasing is not configured." });
  }
  return { price, origin: origin.origin };
}

export interface CheckoutAttribution {
  fbc?: string;
  fbclid?: string;
  fbp?: string;
}

export function buildCheckoutSessionParams(
  user: { id: number; email?: string | null; name?: string | null },
  price: string,
  origin: string,
  attribution?: CheckoutAttribution
): Stripe.Checkout.SessionCreateParams {
  return {
    mode: "subscription",
    subscription_data: {
      trial_period_days: 7,
      metadata: {
        user_id: String(user.id),
        product_key: PRODUCT_KEY,
        price_id: price,
      },
    },
    line_items: [{ price, quantity: 1 }],
    client_reference_id: String(user.id),
    ...(user.email ? { customer_email: user.email } : {}),
    allow_promotion_codes: true,
    metadata: {
      user_id: String(user.id),
      product_key: PRODUCT_KEY,
      price_id: price,
      ...(user.email ? { customer_email: user.email } : {}),
      ...(user.name ? { customer_name: user.name } : {}),
      ...(attribution?.fbc ? { fbc: attribution.fbc.slice(0, 255) } : {}),
      ...(attribution?.fbclid ? { fbclid: attribution.fbclid.slice(0, 255) } : {}),
      ...(attribution?.fbp ? { fbp: attribution.fbp.slice(0, 255) } : {}),
    },
    success_url: `${origin}/orders?checkout=processing`,
    cancel_url: `${origin}/orders?checkout=cancelled`,
  };
}

export const purchaseRouter = router({
  availability: publicProcedure.query(() => ({ available: SALES_RELEASE_READY && process.env.HOLLOW_SALES_ENABLED === "true" && !!process.env.HOLLOW_STRIPE_PRICE_ID && !!process.env.HOLLOW_PUBLIC_ORIGIN })),
  createCheckout: protectedProcedure
    .input(
      z.object({
        browserOrigin: z.string().url(),
        fbclid: z.string().max(255).optional(),
        fbc: z.string().max(255).optional(),
        fbp: z.string().max(255).optional(),
      })
    )
    .mutation(async ({ ctx, input }) => {
      const { price, origin } = salesSetup();
      if (input.browserOrigin !== origin) throw new TRPCError({ code: "BAD_REQUEST", message: "Invalid checkout origin." });
      const session = await stripeClient().checkout.sessions.create(
        buildCheckoutSessionParams(ctx.user, price, origin, {
          fbclid: input.fbclid,
          fbc: input.fbc,
          fbp: input.fbp,
        })
      );
      if (!session.url) throw new TRPCError({ code: "INTERNAL_SERVER_ERROR", message: "Checkout could not be opened." });
      return { url: session.url };
    }),
  history: protectedProcedure.query(async ({ ctx }) => {
    const db = await getDb();
    if (!db) throw new TRPCError({ code: "INTERNAL_SERVER_ERROR", message: "Purchase history is temporarily unavailable." });
    const rows = await db.select().from(purchases).where(eq(purchases.userId, ctx.user.id)).orderBy(desc(purchases.createdAt));
    if (!rows.length) return [];
    const stripe = stripeClient();
    return Promise.all(rows.map(async row => {
      const session = await stripe.checkout.sessions.retrieve(row.stripeCheckoutSessionId);
      return { id: row.id, date: row.createdAt, status: row.status, fulfillmentStatus: row.fulfillmentStatus, amount: session.amount_total, currency: session.currency };
    }));
  }),
});
