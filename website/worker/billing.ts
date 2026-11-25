export interface D1PreparedStatementLike {
  bind(...values: unknown[]): D1PreparedStatementLike;
  first<T = Record<string, unknown>>(colName?: string): Promise<T | null>;
  all<T = Record<string, unknown>>(): Promise<{ results?: T[] }>;
  run(): Promise<{ success?: boolean; meta?: { changes?: number } }>;
}

export interface D1DatabaseBinding {
  prepare(query: string): D1PreparedStatementLike;
}

export interface BillingEnv {
  BILLING_DB?: D1DatabaseBinding;
  STRIPE_SECRET_KEY?: string;
  STRIPE_WEBHOOK_SECRET?: string;
  HOLLOW_STRIPE_PRICE_ID?: string;
  HOLLOW_STRIPE_PORTAL_CONFIG_ID?: string;
  HOLLOW_STRIPE_PORTAL_LOGIN_URL?: string;
  HOLLOW_PUBLIC_ORIGIN?: string;
  HOLLOW_AUTOMATIC_TAX?: string;
}

export const HOLLOW_PRODUCT_KEY = "hollow-macos";
export const DEFAULT_PRICE_ID = "price_1UfRuaLsKXnQofxZAjwf2DKP";
export const DEFAULT_PORTAL_CONFIG_ID = "bpc_1UfSidLsKXnQofxZDy01gtDX";
export const DEFAULT_PUBLIC_ORIGIN = "https://hollowbrowser.com";

const STRIPE_API_BASE = "https://api.stripe.com/v1";
const WEBHOOK_TOLERANCE_SECONDS = 300;
const REVEAL_WINDOW_MS = 30 * 60 * 1000;
const KEY_ALPHABET = "23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
const CHECKOUT_SESSION_RE = /^cs_(live|test)_[A-Za-z0-9]+$/;
const ACCESS_KEY_RE =
  /^HLW-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}$/;
const ACTIVE_SUBSCRIPTION_STATUSES = new Set(["active", "trialing"]);
const REVOKED_SUBSCRIPTION_STATUSES = new Set([
  "canceled",
  "unpaid",
  "incomplete_expired",
]);

type StripeObject = Record<string, unknown>;

interface BillingSubscriptionRow {
  id: string;
  stripe_checkout_session_id: string;
  stripe_customer_id: string | null;
  stripe_subscription_id: string | null;
  customer_email: string;
  customer_name: string | null;
  price_id: string;
  product_key: string;
  status: string;
  amount_total: number | null;
  tax_amount: number | null;
  currency: string | null;
  current_period_end: number | null;
  cancel_at_period_end: number;
  created_at: string;
  updated_at: string;
}

interface AccessKeyRow {
  id: string;
  subscription_id: string;
  stripe_checkout_session_id: string;
  customer_email: string;
  key_prefix: string;
  key_hash: string;
  reveal_plaintext: string | null;
  reveal_expires_at: number | null;
  status: string;
  created_at: string;
  revoked_at: string | null;
}

export function isBillingConfigured(env: BillingEnv): boolean {
  return Boolean(
    env.STRIPE_SECRET_KEY?.trim() &&
      env.BILLING_DB &&
      getStripePriceId(env).trim()
  );
}

export function isWebhookConfigured(env: BillingEnv): boolean {
  return Boolean(env.STRIPE_WEBHOOK_SECRET?.trim() && env.BILLING_DB);
}

export function getStripePriceId(env: BillingEnv): string {
  return env.HOLLOW_STRIPE_PRICE_ID?.trim() || DEFAULT_PRICE_ID;
}

export function getPortalConfigId(env: BillingEnv): string {
  return env.HOLLOW_STRIPE_PORTAL_CONFIG_ID?.trim() || DEFAULT_PORTAL_CONFIG_ID;
}

export function isAutomaticTaxEnabled(env: BillingEnv): boolean {
  return env.HOLLOW_AUTOMATIC_TAX?.trim().toLowerCase() !== "false";
}

function getPublicOrigin(env: BillingEnv): string {
  const configured = env.HOLLOW_PUBLIC_ORIGIN?.trim();
  if (configured) return configured.replace(/\/+$/, "");
  return DEFAULT_PUBLIC_ORIGIN;
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      "Content-Type": "application/json; charset=utf-8",
      "Cache-Control": "no-store",
    },
  });
}

function textResponse(body: string, status: number): Response {
  return new Response(body, {
    status,
    headers: {
      "Content-Type": "text/plain; charset=utf-8",
      "Cache-Control": "no-store",
    },
  });
}

function bytesToHex(bytes: Uint8Array): string {
  let out = "";
  for (let i = 0; i < bytes.length; i++) {
    out += bytes[i].toString(16).padStart(2, "0");
  }
  return out;
}

function hexToBytes(hex: string): Uint8Array | null {
  if (hex.length % 2 !== 0 || !/^[0-9a-f]+$/i.test(hex)) return null;
  const out = new Uint8Array(hex.length / 2);
  for (let i = 0; i < out.length; i++) {
    out[i] = Number.parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  }
  return out;
}

function timingSafeEqualBytes(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) {
    diff |= a[i] ^ b[i];
  }
  return diff === 0;
}

export async function sha256Hex(value: string): Promise<string> {
  const digest = await crypto.subtle.digest(
    "SHA-256",
    new TextEncoder().encode(value)
  );
  return bytesToHex(new Uint8Array(digest));
}

export async function mintAccessKey(): Promise<{
  plaintext: string;
  prefix: string;
  hash: string;
}> {
  const random = new Uint8Array(16);
  crypto.getRandomValues(random);
  const chars: string[] = [];
  for (let i = 0; i < random.length; i++) {
    // 256 is an exact multiple of 32, so byte & 31 is unbiased over KEY_ALPHABET.
    chars.push(KEY_ALPHABET[random[i] & 31]);
  }
  const plaintext = `HLW-${chars.slice(0, 4).join("")}-${chars.slice(4, 8).join("")}-${chars.slice(8, 12).join("")}-${chars.slice(12, 16).join("")}`;
  const prefix = plaintext.slice(0, 8);
  const hash = await sha256Hex(plaintext);
  return { plaintext, prefix, hash };
}

export async function verifyStripeWebhookSignature(
  rawBody: string,
  signatureHeader: string | null,
  secret: string,
  nowSeconds = Math.floor(Date.now() / 1000)
): Promise<boolean> {
  if (!signatureHeader || !secret) return false;

  let timestamp: number | null = null;
  const signatures: string[] = [];

  for (const part of signatureHeader.split(",")) {
    const eq = part.indexOf("=");
    if (eq === -1) continue;
    const key = part.slice(0, eq).trim();
    const val = part.slice(eq + 1).trim();
    if (key === "t") {
      if (!/^\d+$/.test(val)) return false;
      timestamp = Number(val);
    } else if (key === "v1" && val.length === 64) {
      signatures.push(val);
    }
  }

  if (timestamp === null || signatures.length === 0) return false;
  if (Math.abs(nowSeconds - timestamp) > WEBHOOK_TOLERANCE_SECONDS) {
    return false;
  }

  const key = await crypto.subtle.importKey(
    "raw",
    new TextEncoder().encode(secret),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"]
  );
  const signed = await crypto.subtle.sign(
    "HMAC",
    key,
    new TextEncoder().encode(`${timestamp}.${rawBody}`)
  );
  const expected = new Uint8Array(signed);

  for (const candidate of signatures) {
    const candidateBytes = hexToBytes(candidate);
    if (candidateBytes && timingSafeEqualBytes(expected, candidateBytes)) {
      return true;
    }
  }
  return false;
}

function maskEmail(email: string): string {
  const trimmed = email.trim();
  const at = trimmed.indexOf("@");
  if (at <= 1) return trimmed ? "***" : "";
  const local = trimmed.slice(0, at);
  const domain = trimmed.slice(at + 1);
  return `${local[0]}***@${domain}`;
}

function asString(value: unknown): string | null {
  return typeof value === "string" && value.trim().length > 0
    ? value.trim()
    : null;
}

function asNumber(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function asObject(value: unknown): StripeObject | null {
  return value && typeof value === "object" && !Array.isArray(value)
    ? (value as StripeObject)
    : null;
}

function getMetadataProductKey(obj: StripeObject | null): string | null {
  const meta = asObject(obj?.metadata);
  return asString(meta?.product_key);
}

function extractCustomerId(value: unknown): string | null {
  if (typeof value === "string") return asString(value);
  const obj = asObject(value);
  return asString(obj?.id);
}

function extractSubscriptionId(value: unknown): string | null {
  if (typeof value === "string") return asString(value);
  const obj = asObject(value);
  return asString(obj?.id);
}

function extractCurrentPeriodEnd(subObj: StripeObject | null): number | null {
  if (!subObj) return null;
  const direct = asNumber(subObj.current_period_end);
  if (direct !== null) return direct;
  const items = asObject(subObj.items);
  const data = Array.isArray(items?.data) ? items.data : [];
  for (const item of data) {
    const itemObj = asObject(item);
    const periodEnd = asNumber(itemObj?.current_period_end);
    if (periodEnd !== null) return periodEnd;
  }
  return null;
}

async function stripeRequest(
  env: BillingEnv,
  method: "GET" | "POST",
  path: string,
  formParams?: Record<string, string>
): Promise<{ ok: boolean; status: number; data: StripeObject }> {
  const secretKey = env.STRIPE_SECRET_KEY?.trim();
  if (!secretKey) {
    return {
      ok: false,
      status: 503,
      data: { error: { message: "Stripe secret key is not configured." } },
    };
  }

  const headers: Record<string, string> = {
    Authorization: `Bearer ${secretKey}`,
    "Stripe-Version": "2025-02-24.acacia",
  };
  let body: string | undefined;
  if (method === "POST" && formParams) {
    headers["Content-Type"] = "application/x-www-form-urlencoded";
    body = new URLSearchParams(formParams).toString();
  }

  const res = await fetch(`${STRIPE_API_BASE}${path}`, {
    method,
    headers,
    body,
  });

  const parsed = (await res.json().catch(() => ({}))) as StripeObject;
  return { ok: res.ok, status: res.status, data: parsed };
}

function isHollowCheckoutSession(session: StripeObject): boolean {
  const productKey = getMetadataProductKey(session);
  if (productKey === HOLLOW_PRODUCT_KEY) return true;
  const expandedSub = asObject(session.subscription);
  if (getMetadataProductKey(expandedSub) === HOLLOW_PRODUCT_KEY) return true;
  return false;
}

async function provisionFromCheckoutSession(
  db: D1DatabaseBinding,
  session: StripeObject,
  env: BillingEnv,
  nowMs = Date.now()
): Promise<{ provisioned: boolean; ignored?: boolean }> {
  if (!isHollowCheckoutSession(session)) {
    return { provisioned: false, ignored: true };
  }

  const paymentStatus = asString(session.payment_status);
  if (paymentStatus !== "paid" && paymentStatus !== "no_payment_required") {
    return { provisioned: false };
  }

  const sessionId = asString(session.id);
  if (!sessionId) return { provisioned: false };

  const customerDetails = asObject(session.customer_details);
  const totalDetails = asObject(session.total_details);
  const expandedSub = asObject(session.subscription);

  const customerId = extractCustomerId(session.customer);
  const subscriptionId = extractSubscriptionId(session.subscription);
  const customerEmail =
    asString(customerDetails?.email) ||
    asString(session.customer_email) ||
    "unknown@hollowbrowser.com";
  const customerName = asString(customerDetails?.name);
  const amountTotal = asNumber(session.amount_total);
  const taxAmount = asNumber(totalDetails?.amount_tax);
  const currency = asString(session.currency) || "usd";
  const subStatus = asString(expandedSub?.status) || "active";
  const currentPeriodEnd = extractCurrentPeriodEnd(expandedSub);
  const cancelAtPeriodEnd = expandedSub?.cancel_at_period_end === true ? 1 : 0;
  const priceId = getStripePriceId(env);
  const nowIso = new Date(nowMs).toISOString();

  const existingSub = await db
    .prepare(
      "SELECT id FROM billing_subscriptions WHERE stripe_checkout_session_id = ?"
    )
    .bind(sessionId)
    .first<{ id: string }>();

  const subRowId = existingSub?.id ?? `sub_${crypto.randomUUID()}`;

  await db
    .prepare(
      `INSERT INTO billing_subscriptions (
        id,
        stripe_checkout_session_id,
        stripe_customer_id,
        stripe_subscription_id,
        customer_email,
        customer_name,
        price_id,
        product_key,
        status,
        amount_total,
        tax_amount,
        currency,
        current_period_end,
        cancel_at_period_end,
        created_at,
        updated_at
      ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
      ON CONFLICT(stripe_checkout_session_id) DO UPDATE SET
        stripe_customer_id = COALESCE(excluded.stripe_customer_id, billing_subscriptions.stripe_customer_id),
        stripe_subscription_id = COALESCE(excluded.stripe_subscription_id, billing_subscriptions.stripe_subscription_id),
        customer_email = excluded.customer_email,
        customer_name = COALESCE(excluded.customer_name, billing_subscriptions.customer_name),
        status = excluded.status,
        amount_total = COALESCE(excluded.amount_total, billing_subscriptions.amount_total),
        tax_amount = COALESCE(excluded.tax_amount, billing_subscriptions.tax_amount),
        currency = COALESCE(excluded.currency, billing_subscriptions.currency),
        current_period_end = COALESCE(excluded.current_period_end, billing_subscriptions.current_period_end),
        cancel_at_period_end = excluded.cancel_at_period_end,
        updated_at = excluded.updated_at`
    )
    .bind(
      subRowId,
      sessionId,
      customerId,
      subscriptionId,
      customerEmail,
      customerName,
      priceId,
      HOLLOW_PRODUCT_KEY,
      subStatus,
      amountTotal,
      taxAmount,
      currency,
      currentPeriodEnd,
      cancelAtPeriodEnd,
      nowIso,
      nowIso
    )
    .run();

  const existingKey = await db
    .prepare(
      "SELECT id FROM access_keys WHERE stripe_checkout_session_id = ?"
    )
    .bind(sessionId)
    .first<{ id: string }>();

  if (!existingKey) {
    const key = await mintAccessKey();
    const revealExpiresAt = nowMs + REVEAL_WINDOW_MS;
    await db
      .prepare(
        `INSERT OR IGNORE INTO access_keys (
          id,
          subscription_id,
          stripe_checkout_session_id,
          customer_email,
          key_prefix,
          key_hash,
          reveal_plaintext,
          reveal_expires_at,
          status,
          created_at,
          revoked_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'active', ?, NULL)`
      )
      .bind(
        `key_${crypto.randomUUID()}`,
        subRowId,
        sessionId,
        customerEmail,
        key.prefix,
        key.hash,
        key.plaintext,
        revealExpiresAt,
        nowIso
      )
      .run();
  }

  return { provisioned: true };
}

async function syncSubscriptionLifecycle(
  db: D1DatabaseBinding,
  subscription: StripeObject,
  nowMs = Date.now()
): Promise<{ updated: boolean; ignored?: boolean }> {
  const stripeSubId = asString(subscription.id);
  if (!stripeSubId) return { updated: false, ignored: true };

  const existing = await db
    .prepare(
      "SELECT id, product_key FROM billing_subscriptions WHERE stripe_subscription_id = ?"
    )
    .bind(stripeSubId)
    .first<{ id: string; product_key: string }>();

  const productKey = getMetadataProductKey(subscription);
  if (!existing && productKey !== HOLLOW_PRODUCT_KEY) {
    return { updated: false, ignored: true };
  }
  if (!existing) {
    // Wait for checkout.session.completed to insert the canonical session row,
    // or ignore subscription events before checkout row exists.
    return { updated: false, ignored: false };
  }

  const status = asString(subscription.status) || "active";
  const currentPeriodEnd = extractCurrentPeriodEnd(subscription);
  const cancelAtPeriodEnd = subscription.cancel_at_period_end === true ? 1 : 0;
  const nowIso = new Date(nowMs).toISOString();

  await db
    .prepare(
      `UPDATE billing_subscriptions
       SET status = ?,
           current_period_end = COALESCE(?, current_period_end),
           cancel_at_period_end = ?,
           updated_at = ?
       WHERE id = ?`
    )
    .bind(status, currentPeriodEnd, cancelAtPeriodEnd, nowIso, existing.id)
    .run();

  if (REVOKED_SUBSCRIPTION_STATUSES.has(status)) {
    await db
      .prepare(
        `UPDATE access_keys
         SET status = 'revoked',
             revoked_at = COALESCE(revoked_at, ?),
             reveal_plaintext = NULL
         WHERE subscription_id = ?`
      )
      .bind(nowIso, existing.id)
      .run();
  } else if (ACTIVE_SUBSCRIPTION_STATUSES.has(status)) {
    await db
      .prepare(
        `UPDATE access_keys
         SET status = 'active',
             revoked_at = NULL
         WHERE subscription_id = ?`
      )
      .bind(existing.id)
      .run();
  }

  return { updated: true };
}

async function syncInvoiceLifecycle(
  db: D1DatabaseBinding,
  invoice: StripeObject,
  eventType: "invoice.paid" | "invoice.payment_failed",
  nowMs = Date.now()
): Promise<{ updated: boolean; ignored?: boolean }> {
  const parent = asObject(invoice.parent);
  const subDetails = asObject(parent?.subscription_details);
  const stripeSubId =
    extractSubscriptionId(invoice.subscription) ||
    extractSubscriptionId(subDetails?.subscription);

  if (!stripeSubId) return { updated: false, ignored: true };

  const existing = await db
    .prepare(
      "SELECT id, status FROM billing_subscriptions WHERE stripe_subscription_id = ?"
    )
    .bind(stripeSubId)
    .first<{ id: string; status: string }>();

  if (!existing) return { updated: false, ignored: true };

  const nowIso = new Date(nowMs).toISOString();

  if (eventType === "invoice.paid") {
    const lines = asObject(invoice.lines);
    const data = Array.isArray(lines?.data) ? lines.data : [];
    let periodEnd: number | null = null;
    for (const line of data) {
      const period = asObject(asObject(line)?.period);
      const end = asNumber(period?.end);
      if (end !== null && (periodEnd === null || end > periodEnd)) {
        periodEnd = end;
      }
    }

    await db
      .prepare(
        `UPDATE billing_subscriptions
         SET status = CASE WHEN status = 'canceled' THEN status ELSE 'active' END,
             current_period_end = COALESCE(?, current_period_end),
             updated_at = ?
         WHERE id = ?`
      )
      .bind(periodEnd, nowIso, existing.id)
      .run();

    await db
      .prepare(
        `UPDATE access_keys
         SET status = 'active', revoked_at = NULL
         WHERE subscription_id = ? AND status != 'revoked'`
      )
      .bind(existing.id)
      .run();
  } else {
    await db
      .prepare(
        `UPDATE billing_subscriptions
         SET status = CASE WHEN status = 'canceled' THEN status ELSE 'past_due' END,
             updated_at = ?
         WHERE id = ?`
      )
      .bind(nowIso, existing.id)
      .run();
  }

  return { updated: true };
}

export function handleBillingConfig(env: BillingEnv): Response {
  return jsonResponse({
    enabled: isBillingConfigured(env),
    webhookConfigured: isWebhookConfigured(env),
    priceId: getStripePriceId(env),
    productKey: HOLLOW_PRODUCT_KEY,
    currency: "usd",
    unitAmount: 999,
    interval: "month",
    automaticTax: isAutomaticTaxEnabled(env),
    portalLoginUrl: env.HOLLOW_STRIPE_PORTAL_LOGIN_URL?.trim() || null,
  });
}

export async function handleCreateCheckout(
  request: Request,
  env: BillingEnv
): Promise<Response> {
  if (request.method !== "POST") {
    return new Response("Method Not Allowed", {
      status: 405,
      headers: { Allow: "POST" },
    });
  }

  if (!isBillingConfigured(env)) {
    return jsonResponse(
      {
        error:
          "Live checkout is not enabled on this deployment yet. Please try again shortly.",
      },
      503
    );
  }

  let customerEmail: string | null = null;
  try {
    const raw = await request.text();
    if (raw.trim().length > 0) {
      const parsed = JSON.parse(raw) as Record<string, unknown>;
      const candidate = asString(parsed.customerEmail);
      if (candidate && /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(candidate)) {
        customerEmail = candidate.toLowerCase();
      }
    }
  } catch {
    return jsonResponse({ error: "Invalid JSON request body." }, 400);
  }

  const origin = getPublicOrigin(env);
  const priceId = getStripePriceId(env);
  const params: Record<string, string> = {
    mode: "subscription",
    "line_items[0][price]": priceId,
    "line_items[0][quantity]": "1",
    billing_address_collection: "auto",
    "tax_id_collection[enabled]": "true",
    allow_promotion_codes: "true",
    "automatic_tax[enabled]": isAutomaticTaxEnabled(env) ? "true" : "false",
    "metadata[product_key]": HOLLOW_PRODUCT_KEY,
    "metadata[app]": "hollow",
    "subscription_data[metadata][product_key]": HOLLOW_PRODUCT_KEY,
    "subscription_data[metadata][app]": "hollow",
    success_url: `${origin}/orders?checkout=success&session_id={CHECKOUT_SESSION_ID}`,
    cancel_url: `${origin}/orders?checkout=cancelled`,
  };
  if (customerEmail) {
    params.customer_email = customerEmail;
  }

  const result = await stripeRequest(env, "POST", "/checkout/sessions", params);
  if (!result.ok) {
    const stripeErr = asObject(result.data.error);
    const errMessage =
      asString(stripeErr?.message) || "Unable to create Stripe checkout session.";
    console.error("Stripe checkout session error:", errMessage);
    const taxInactive = /stripe tax|automatic_tax/i.test(errMessage);
    return jsonResponse(
      {
        error: taxInactive
          ? "Stripe Tax must be activated in the Stripe Dashboard before live checkout can calculate tax."
          : "Could not start checkout right now. Please try again in a moment.",
      },
      502
    );
  }

  const url = asString(result.data.url);
  const sessionId = asString(result.data.id);
  if (!url || !sessionId) {
    return jsonResponse(
      { error: "Stripe returned an incomplete checkout session." },
      502
    );
  }

  return jsonResponse({ url, sessionId }, 200);
}

export async function handleStripeWebhook(
  request: Request,
  env: BillingEnv
): Promise<Response> {
  if (request.method !== "POST") {
    return new Response("Method Not Allowed", {
      status: 405,
      headers: { Allow: "POST" },
    });
  }

  const secret = env.STRIPE_WEBHOOK_SECRET?.trim();
  const db = env.BILLING_DB;
  if (!secret || !db) {
    return textResponse("Webhook not configured.", 503);
  }

  const rawBody = await request.text();
  const signature = request.headers.get("stripe-signature");
  const valid = await verifyStripeWebhookSignature(rawBody, signature, secret);
  if (!valid) {
    return textResponse("Invalid webhook signature.", 400);
  }

  let event: StripeObject;
  try {
    const parsed = JSON.parse(rawBody);
    const obj = asObject(parsed);
    if (!obj) return textResponse("Invalid webhook payload.", 400);
    event = obj;
  } catch {
    return textResponse("Invalid webhook payload.", 400);
  }

  const eventId = asString(event.id);
  const eventType = asString(event.type);
  const dataObj = asObject(asObject(event.data)?.object);
  if (!eventId || !eventType || !dataObj) {
    return textResponse("Malformed Stripe event.", 400);
  }

  const alreadyProcessed = await db
    .prepare("SELECT event_id FROM processed_stripe_events WHERE event_id = ?")
    .bind(eventId)
    .first<{ event_id: string }>();

  if (alreadyProcessed) {
    return jsonResponse({ received: true, duplicate: true }, 200);
  }

  let ignored = false;
  if (eventType === "checkout.session.completed") {
    const outcome = await provisionFromCheckoutSession(db, dataObj, env);
    ignored = Boolean(outcome.ignored);
  } else if (
    eventType === "customer.subscription.created" ||
    eventType === "customer.subscription.updated" ||
    eventType === "customer.subscription.deleted"
  ) {
    const outcome = await syncSubscriptionLifecycle(db, dataObj);
    ignored = Boolean(outcome.ignored);
  } else if (
    eventType === "invoice.paid" ||
    eventType === "invoice.payment_failed"
  ) {
    const outcome = await syncInvoiceLifecycle(db, dataObj, eventType);
    ignored = Boolean(outcome.ignored);
  } else {
    ignored = true;
  }

  await db
    .prepare(
      `INSERT OR IGNORE INTO processed_stripe_events (event_id, event_type, created_at)
       VALUES (?, ?, ?)`
    )
    .bind(eventId, eventType, new Date().toISOString())
    .run();

  return jsonResponse({ received: true, ignored }, 200);
}

export async function handleCheckoutStatus(
  url: URL,
  env: BillingEnv,
  nowMs = Date.now()
): Promise<Response> {
  const db = env.BILLING_DB;
  if (!db) {
    return jsonResponse({ error: "Billing ledger is not configured." }, 503);
  }

  const sessionId = url.searchParams.get("session_id")?.trim() || "";
  if (!CHECKOUT_SESSION_RE.test(sessionId)) {
    return jsonResponse({ error: "Invalid checkout session ID." }, 400);
  }

  let sub = await db
    .prepare(
      "SELECT * FROM billing_subscriptions WHERE stripe_checkout_session_id = ?"
    )
    .bind(sessionId)
    .first<BillingSubscriptionRow>();

  // Self-heal if the customer landed on /orders before Stripe delivered the webhook.
  if (!sub && env.STRIPE_SECRET_KEY?.trim()) {
    const fetched = await stripeRequest(
      env,
      "GET",
      `/checkout/sessions/${encodeURIComponent(sessionId)}?expand[]=subscription`
    );
    if (fetched.ok) {
      const paymentStatus = asString(fetched.data.payment_status);
      const status = asString(fetched.data.status);
      if (
        isHollowCheckoutSession(fetched.data) &&
        status === "complete" &&
        (paymentStatus === "paid" || paymentStatus === "no_payment_required")
      ) {
        await provisionFromCheckoutSession(db, fetched.data, env, nowMs);
        sub = await db
          .prepare(
            "SELECT * FROM billing_subscriptions WHERE stripe_checkout_session_id = ?"
          )
          .bind(sessionId)
          .first<BillingSubscriptionRow>();
      }
    }
  }

  if (!sub) {
    return jsonResponse({ state: "pending" }, 200);
  }

  const keyRow = await db
    .prepare("SELECT * FROM access_keys WHERE stripe_checkout_session_id = ?")
    .bind(sessionId)
    .first<AccessKeyRow>();

  let accessKey: string | null = null;
  let revealExpired = false;
  let revealExpiresAt: number | null = null;

  if (keyRow) {
    if (keyRow.status === "active" && keyRow.reveal_plaintext) {
      if (keyRow.reveal_expires_at && nowMs <= keyRow.reveal_expires_at) {
        accessKey = keyRow.reveal_plaintext;
        revealExpiresAt = keyRow.reveal_expires_at;
      } else {
        revealExpired = true;
        await db
          .prepare("UPDATE access_keys SET reveal_plaintext = NULL WHERE id = ?")
          .bind(keyRow.id)
          .run();
      }
    } else if (keyRow.status === "active") {
      revealExpired = true;
    }
  }

  return jsonResponse({
    state: "confirmed",
    productKey: sub.product_key,
    subscriptionStatus: sub.status,
    customerEmailMasked: maskEmail(sub.customer_email),
    amountTotal: sub.amount_total,
    taxAmount: sub.tax_amount,
    currency: sub.currency || "usd",
    currentPeriodEnd: sub.current_period_end,
    cancelAtPeriodEnd: Boolean(sub.cancel_at_period_end),
    keyPrefix: keyRow?.key_prefix ?? null,
    keyStatus: keyRow?.status ?? null,
    accessKey,
    revealExpired,
    revealExpiresAt,
    portalAvailable: Boolean(
      sub.stripe_customer_id && env.STRIPE_SECRET_KEY?.trim()
    ),
  });
}

export async function handleCreatePortal(
  request: Request,
  env: BillingEnv
): Promise<Response> {
  if (request.method !== "POST") {
    return new Response("Method Not Allowed", {
      status: 405,
      headers: { Allow: "POST" },
    });
  }

  if (!isBillingConfigured(env) || !env.BILLING_DB) {
    return jsonResponse(
      { error: "Billing portal is not enabled on this deployment yet." },
      503
    );
  }

  let sessionId = "";
  try {
    const parsed = (await request.json()) as Record<string, unknown>;
    sessionId = asString(parsed.sessionId) || "";
  } catch {
    return jsonResponse({ error: "Invalid JSON request body." }, 400);
  }

  if (!CHECKOUT_SESSION_RE.test(sessionId)) {
    return jsonResponse({ error: "Invalid checkout session ID." }, 400);
  }

  const sub = await env.BILLING_DB.prepare(
    `SELECT stripe_customer_id, product_key
     FROM billing_subscriptions
     WHERE stripe_checkout_session_id = ?`
  )
    .bind(sessionId)
    .first<{ stripe_customer_id: string | null; product_key: string }>();

  if (!sub || sub.product_key !== HOLLOW_PRODUCT_KEY || !sub.stripe_customer_id) {
    return jsonResponse(
      { error: "No billing customer found for this checkout session." },
      404
    );
  }

  const origin = getPublicOrigin(env);
  const result = await stripeRequest(env, "POST", "/billing_portal/sessions", {
    customer: sub.stripe_customer_id,
    configuration: getPortalConfigId(env),
    return_url: `${origin}/orders?checkout=success&session_id=${encodeURIComponent(sessionId)}`,
  });

  const portalUrl = asString(result.data.url);
  if (!result.ok || !portalUrl) {
    const stripeErr = asObject(result.data.error);
    console.error(
      "Stripe billing portal error:",
      asString(stripeErr?.message) || "unknown error"
    );
    return jsonResponse(
      { error: "Could not open the billing portal right now." },
      502
    );
  }

  return jsonResponse({ url: portalUrl }, 200);
}

export async function handleVerifyLicense(
  request: Request,
  env: BillingEnv
): Promise<Response> {
  if (request.method !== "POST") {
    return new Response("Method Not Allowed", {
      status: 405,
      headers: { Allow: "POST" },
    });
  }

  if (!env.BILLING_DB) {
    return jsonResponse({ error: "Billing ledger is not configured." }, 503);
  }

  let accessKey = "";
  let email: string | null = null;
  try {
    const parsed = (await request.json()) as Record<string, unknown>;
    accessKey = (asString(parsed.accessKey) || "").toUpperCase();
    const rawEmail = asString(parsed.email);
    if (rawEmail) {
      email = rawEmail.toLowerCase();
    }
  } catch {
    return jsonResponse({ error: "Invalid JSON request body." }, 400);
  }

  if (!ACCESS_KEY_RE.test(accessKey)) {
    return jsonResponse(
      {
        valid: false,
        status: "invalid",
        message: "Access Key format must look like HLW-XXXX-XXXX-XXXX-XXXX.",
      },
      200
    );
  }

  const keyHash = await sha256Hex(accessKey);
  const row = await env.BILLING_DB.prepare(
    `SELECT
       ak.key_prefix,
       ak.status AS key_status,
       bs.customer_email,
       bs.product_key,
       bs.status AS subscription_status,
       bs.current_period_end,
       bs.cancel_at_period_end
     FROM access_keys ak
     INNER JOIN billing_subscriptions bs ON bs.id = ak.subscription_id
     WHERE ak.key_hash = ?`
  )
    .bind(keyHash)
    .first<{
      key_prefix: string;
      key_status: string;
      customer_email: string;
      product_key: string;
      subscription_status: string;
      current_period_end: number | null;
      cancel_at_period_end: number;
    }>();

  if (!row) {
    return jsonResponse(
      {
        valid: false,
        status: "not_found",
        message: "Access Key not recognized. Check your confirmation page on hollowbrowser.com.",
      },
      200
    );
  }

  if (email && row.customer_email.trim().toLowerCase() !== email) {
    return jsonResponse(
      {
        valid: false,
        status: "email_mismatch",
        message: "The billing email entered does not match this Access Key.",
      },
      200
    );
  }

  const valid =
    row.key_status === "active" &&
    ACTIVE_SUBSCRIPTION_STATUSES.has(row.subscription_status);

  const status = valid
    ? "active"
    : row.key_status === "revoked"
      ? "revoked"
      : row.subscription_status;

  const message = valid
    ? null
    : status === "revoked" || status === "canceled"
      ? "This Access Key has been revoked because the subscription is canceled."
      : "Your subscription is not currently active. Update payment details in the Billing Portal.";

  return jsonResponse({
    valid,
    status,
    message,
    plan: row.product_key,
    keyPrefix: row.key_prefix,
    customerEmailMasked: maskEmail(row.customer_email),
    currentPeriodEnd: row.current_period_end,
    cancelAtPeriodEnd: Boolean(row.cancel_at_period_end),
    verifiedAt: new Date().toISOString(),
  });
}
