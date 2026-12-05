import { TRPCError } from "@trpc/server";
import { z } from "zod";
import { getDb } from "./db";
import { protectedProcedure, publicProcedure, router } from "./_core/trpc";

/**
 * Legacy tRPC purchase stub retained only for `AppRouter` client types in the
 * dev-only preview server. Live checkout, Stripe webhooks, D1 licensing, and
 * trials run exclusively in `worker/billing.ts`.
 */
export const SALES_RELEASE_READY = false;
export const PRODUCT_KEY = "hollow-macos";

export interface PurchaseHistoryItem {
  id: number;
  date: Date;
  status: string;
  fulfillmentStatus: string;
  amount: number | null;
  currency: string | null;
}

export const purchaseRouter = router({
  availability: publicProcedure.query(() => ({
    available:
      SALES_RELEASE_READY &&
      process.env.HOLLOW_SALES_ENABLED === "true" &&
      !!process.env.HOLLOW_STRIPE_PRICE_ID &&
      !!process.env.HOLLOW_PUBLIC_ORIGIN,
  })),
  createCheckout: protectedProcedure
    .input(z.object({ browserOrigin: z.string().url() }))
    .mutation(async () => {
      throw new TRPCError({
        code: "PRECONDITION_FAILED",
        message: "Purchasing is not available yet.",
      });
    }),
  history: protectedProcedure.query(
    async (): Promise<PurchaseHistoryItem[]> => {
      const db = await getDb();
      if (!db) {
        throw new TRPCError({
          code: "INTERNAL_SERVER_ERROR",
          message: "Purchase history is temporarily unavailable.",
        });
      }
      return [];
    }
  ),
});
