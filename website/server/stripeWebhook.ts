import type { Request, Response } from "express";
import { eq } from "drizzle-orm";
import type Stripe from "stripe";
import { processedStripeEvents, purchases, users } from "../drizzle/schema";
import { getDb } from "./db";
import { dispatchStripeOrderToMetaCapi } from "./metaCapi";
import { PRODUCT_KEY, stripeClient } from "./purchase";

/** Exact raw request bytes must be supplied before express.json middleware. */
export async function stripeWebhook(req: Request, res: Response) {
  const secret = process.env.STRIPE_WEBHOOK_SECRET;
  const signature = req.header("stripe-signature");
  if (!secret || !signature || !Buffer.isBuffer(req.body)) return res.status(503).send("Webhook not configured.");
  let event: Stripe.Event;
  try { event = stripeClient().webhooks.constructEvent(req.body, signature, secret); }
  catch { return res.status(400).send("Invalid webhook signature."); }
  try {
    const db = await getDb();
    if (!db) return res.status(503).send("Purchase database unavailable.");
    const existing = await db.select({ id: processedStripeEvents.eventId }).from(processedStripeEvents).where(eq(processedStripeEvents.eventId, event.id)).limit(1);
    if (existing.length) return res.status(200).json({ received: true });
    let session: Stripe.Checkout.Session | undefined;
    if (event.type === "checkout.session.completed") {
      session = event.data.object as Stripe.Checkout.Session;
    } else if (event.type === "payment_intent.succeeded") {
      const payment = event.data.object as Stripe.PaymentIntent;
      const found = await stripeClient().checkout.sessions.list({ payment_intent: payment.id, limit: 1 });
      session = found.data[0];
    }
    let order: {
      userId: number;
      sessionId: string;
      priceId: string;
      paymentId: string | null;
      customerId: string | null;
      licenseStatus: "trialing" | "active";
      customerEmail: string | null;
      amountCents: number | null;
      currency: string | null;
      fbc: string | null;
      fbclid: string | null;
      fbp: string | null;
    } | undefined;
    if (
      session &&
      session.metadata?.product_key === PRODUCT_KEY &&
      ((session.mode === "payment" && session.payment_status === "paid") ||
        (session.mode === "subscription" &&
          (session.payment_status === "paid" || session.payment_status === "no_payment_required")))
    ) {
      const userId = Number(session.metadata.user_id);
      const priceId = session.metadata.price_id;
      const validId = Number.isSafeInteger(userId) && userId > 0 && session.client_reference_id === String(userId);
      if (!validId || !priceId) throw new Error("Invalid purchase metadata.");
      const [buyer] = await db.select({ id: users.id }).from(users).where(eq(users.id, userId)).limit(1);
      if (!buyer) throw new Error("Purchase buyer not found.");
      const lineItems = await stripeClient().checkout.sessions.listLineItems(session.id, { limit: 10 });
      if (lineItems.data.length !== 1 || lineItems.data[0].price?.id !== priceId || lineItems.data[0].quantity !== 1) throw new Error("Purchase price mismatch.");
      order = {
        userId,
        sessionId: session.id,
        priceId,
        paymentId: typeof session.payment_intent === "string" ? session.payment_intent : session.payment_intent?.id ?? null,
        customerId: typeof session.customer === "string" ? session.customer : session.customer?.id ?? null,
        licenseStatus: session.payment_status === "no_payment_required" ? "trialing" : "active",
        customerEmail:
          session.customer_details?.email ??
          session.customer_email ??
          session.metadata?.customer_email ??
          null,
        amountCents: session.amount_total ?? null,
        currency: session.currency ?? null,
        fbc: session.metadata?.fbc ?? null,
        fbclid: session.metadata?.fbclid ?? null,
        fbp: session.metadata?.fbp ?? null,
      };
    }
    // Both records are durable and unique: retries cannot create a second purchase.
    await db.transaction(async tx => {
      await tx.insert(processedStripeEvents).values({ eventId: event.id, eventType: event.type }).onDuplicateKeyUpdate({ set: { eventId: event.id } });
      if (order) await tx.insert(purchases).values({ userId: order.userId, stripeCheckoutSessionId: order.sessionId, stripePriceId: order.priceId, stripePaymentIntentId: order.paymentId, stripeCustomerId: order.customerId, status: "paid", fulfillmentStatus: "pending" }).onDuplicateKeyUpdate({ set: { stripeCheckoutSessionId: order.sessionId } });
    });
    if (order) {
      void dispatchStripeOrderToMetaCapi({
        stripeEventId: event.id,
        eventCreatedSec: event.created,
        userId: order.userId,
        licenseStatus: order.licenseStatus,
        customerEmail: order.customerEmail,
        amountCents: order.amountCents,
        currency: order.currency,
        fbc: order.fbc,
        fbclid: order.fbclid,
        fbp: order.fbp,
      });
    }
    // No license or download is issued: delivery is not implemented or approved.
    return res.status(200).json({ received: true });
  } catch (error) {
    console.error("Stripe event processing failed:", error instanceof Error ? error.message : "unknown error");
    return res.status(500).send("Webhook processing failed.");
  }
}
