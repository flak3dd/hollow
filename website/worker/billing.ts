import { PRODUCT_FACTS } from "../shared/productFacts";
import {
  analyticsEventId,
  publicGa4MeasurementId,
  reportPurchase,
  reportStartTrial,
} from "./conversions";
export interface D1PreparedStatementLike {
  bind(...values: unknown[]): D1PreparedStatementLike;
  first<T = Record<string, unknown>>(colName?: string): Promise<T | null>;
  all<T = Record<string, unknown>>(): Promise<{ results?: T[] }>;
  run(): Promise<{ success?: boolean; meta?: { changes?: number } }>;
}

export interface D1DatabaseBinding {
  prepare(query: string): D1PreparedStatementLike;
}

export interface EmailAddress {
  email: string;
  name: string;
}

export interface EmailMessageBuilder {
  to: string | EmailAddress | (string | EmailAddress)[];
  from: string | EmailAddress;
  subject: string;
  html?: string;
  text?: string;
  replyTo?: string | EmailAddress;
  headers?: Record<string, string>;
}

export interface SendEmailBinding {
  send(message: EmailMessageBuilder): Promise<{ messageId?: string }>;
}

export interface BillingEnv {
  BILLING_DB?: D1DatabaseBinding;
  EMAIL?: SendEmailBinding;
  STRIPE_SECRET_KEY?: string;
  STRIPE_WEBHOOK_SECRET?: string;
  HOLLOW_STRIPE_PRICE_ID?: string;
  HOLLOW_STRIPE_PORTAL_CONFIG_ID?: string;
  HOLLOW_STRIPE_PORTAL_LOGIN_URL?: string;
  HOLLOW_PUBLIC_ORIGIN?: string;
  HOLLOW_AUTOMATIC_TAX?: string;
  HOLLOW_EMAIL_FROM?: string;
  HOLLOW_EMAIL_REPLY_TO?: string;
  /**
   * GA4 Measurement Protocol. Both must be non-empty or the event is skipped.
   * The measurement id is a public G- id; the API secret is a Worker secret.
   */
  HOLLOW_GA4_MEASUREMENT_ID?: string;
  HOLLOW_GA4_API_SECRET?: string;
  /**
   * Meta Conversions API. Both must be non-empty or the event is skipped.
   * The pixel id is public and must match the pixel already on the site;
   * the access token is a Worker secret.
   */
  HOLLOW_META_PIXEL_ID?: string;
  HOLLOW_META_CAPI_ACCESS_TOKEN?: string;
  /**
   * HMAC key for Purchase event ids. When unset, event ids are still a
   * SHA-256 and the checkout session id is never sent to GA4 or Meta.
   */
  HOLLOW_ANALYTICS_EVENT_SECRET?: string;
  /** Must be exactly "true" before the site will open Stripe Checkout. */
  HOLLOW_SALES_ENABLED?: string;
  /** Must be exactly "true" before a live-mode (sk_live_/rk_live_) key is used. */
  HOLLOW_STRIPE_LIVE_MODE?: string;
  /** Checkout mode: "subscription" (default US$9.99/mo) or "payment" (one-time). */
  HOLLOW_BILLING_MODE?: string;
}

export const HOLLOW_PRODUCT_KEY = "hollow-macos";
/** Live US$9.99/month recurring subscription Stripe Price ID. */
export const DEFAULT_SUBSCRIPTION_PRICE_ID = "price_1UfRuaLsKXnQofxZAjwf2DKP";
export const LEGACY_SUBSCRIPTION_PRICE_ID = DEFAULT_SUBSCRIPTION_PRICE_ID;
export const SUBSCRIPTION_UNIT_AMOUNT: number = PRODUCT_FACTS.priceCents;
export const SUBSCRIPTION_CURRENCY = "usd";
export const SUBSCRIPTION_INTERVAL = "month";
/** One-off licence price in cents when HOLLOW_BILLING_MODE === "payment". */
export const ONE_TIME_UNIT_AMOUNT = 1999;
export const ONE_TIME_CURRENCY = "usd";
/** Single source: `shared/productFacts.ts` (also checked against the app). */
export const TRIAL_DAYS: number = PRODUCT_FACTS.trialDays;
export const TRIAL_MS = TRIAL_DAYS * 24 * 60 * 60 * 1000;
export const DEFAULT_PORTAL_CONFIG_ID = "bpc_1UfSidLsKXnQofxZDy01gtDX";
export const DEFAULT_PUBLIC_ORIGIN = "https://hollowbrowser.com";
export const DEFAULT_EMAIL_FROM = "access@hollowbrowser.com";
export const DEFAULT_EMAIL_REPLY_TO = "support@hollowbrowser.com";

const STRIPE_API_BASE = "https://api.stripe.com/v1";
const WEBHOOK_TOLERANCE_SECONDS = 300;
const REVEAL_WINDOW_MS = 30 * 60 * 1000;
const KEY_ALPHABET = "23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
const CHECKOUT_SESSION_RE = /^cs_(live|test)_[A-Za-z0-9]+$/;
const ACCESS_KEY_RE =
  /^HLW-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}$/;
// "paid" is a one-off lifetime licence; the others are legacy subscriptions.
const ACTIVE_SUBSCRIPTION_STATUSES = new Set(["active", "trialing", "paid"]);
const DEVICE_ID_RE = /^[0-9a-f]{64}$/;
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
  stripe_payment_intent_id?: string | null;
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
  email_sent_at?: string | null;
  email_message_id?: string | null;
}

function escapeEmailHtml(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

function isDeliverableEmail(email: string): boolean {
  const trimmed = email.trim().toLowerCase();
  if (!trimmed || trimmed === "unknown@hollowbrowser.com") return false;
  return /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(trimmed);
}

function getEmailFrom(env: BillingEnv): EmailAddress {
  return {
    email: env.HOLLOW_EMAIL_FROM?.trim() || DEFAULT_EMAIL_FROM,
    name: "Hollow Browser",
  };
}

function getEmailReplyTo(env: BillingEnv): EmailAddress {
  return {
    email: env.HOLLOW_EMAIL_REPLY_TO?.trim() || DEFAULT_EMAIL_REPLY_TO,
    name: "Hollow Support",
  };
}

function buildAccessKeyEmail(opts: {
  origin: string;
  customerEmail: string;
  customerName: string | null;
  accessKey: string;
  sessionId: string;
  purchaseType?: "subscription" | "one_time";
}): { subject: string; html: string; text: string } {
  const downloadUrl = `${opts.origin}/downloads/Hollow-macOS.dmg`;
  const ordersUrl = `${opts.origin}/orders?checkout=success&session_id=${encodeURIComponent(opts.sessionId)}`;
  const greeting = opts.customerName ? `Hi ${opts.customerName},` : "Hi,";
  const safeGreeting = escapeEmailHtml(greeting);
  const safeEmail = escapeEmailHtml(opts.customerEmail);
  const safeKey = escapeEmailHtml(opts.accessKey);
  const safeDownload = escapeEmailHtml(downloadUrl);
  const safeOrders = escapeEmailHtml(ordersUrl);
  const isOneTime = opts.purchaseType === "one_time";

  const subject = "Your Hollow Browser Access Key";

  const text = [
    greeting,
    "",
    isOneTime
      ? "Thanks for buying Hollow Browser for macOS. Your one-off licence is paid for and your unique Access Key is ready below."
      : "Thanks for subscribing to Hollow Browser for macOS. Your subscription is active and your unique Access Key is ready below.",
    "",
    `Billing Email: ${opts.customerEmail}`,
    `Access Key:    ${opts.accessKey}`,
    "",
    "How to install and sign in:",
    `1. Download Hollow for macOS: ${downloadUrl}`,
    "2. Open Hollow-macOS.dmg and drag Hollow.app to Applications.",
    "3. Control-click Hollow.app and choose Open on first launch.",
    "4. Sign in inside Hollow with your billing email and Access Key above.",
    "",
    isOneTime
      ? `View your order: ${ordersUrl}`
      : `Manage your subscription & invoices: ${ordersUrl}`,
    "",
    "Keep this key private. Hollow stores only a one-way cryptographic hash of your Access Key.",
    "Need help? Reply to this email or write to support@hollowbrowser.com.",
    "",
    "— Hollow Browser",
  ].join("\n");

  const badgeLabel = isOneTime
    ? "HOLLOW BROWSER · LICENCE ACTIVE"
    : "HOLLOW BROWSER · SUBSCRIPTION ACTIVE";
  const leadCopy = isOneTime
    ? "Thanks for buying Hollow Browser for macOS. Use your billing email and the Access Key below to sign in and activate Hollow after installing."
    : "Thanks for subscribing to Hollow Browser for macOS. Use your billing email and the Access Key below to sign in and activate Hollow after installing.";
  const ordersLabel = isOneTime
    ? "View your order"
    : "Manage your subscription &amp; invoices";

  const html = `<!doctype html>
<html lang="en">
<body style="margin:0;padding:24px;background:#0b0f1c;color:#e6eaf7;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif;">
  <table role="presentation" width="100%" cellspacing="0" cellpadding="0" style="max-width:560px;margin:0 auto;background:#131827;border:1px solid #2c3450;border-radius:10px;overflow:hidden;">
    <tr>
      <td style="padding:28px 28px 20px;border-bottom:1px solid #262e46;">
        <div style="font-size:12px;letter-spacing:0.12em;text-transform:uppercase;color:#8e99bf;font-family:ui-monospace,SFMono-Regular,Menlo,monospace;">${badgeLabel}</div>
        <h1 style="margin:10px 0 0;font-size:24px;line-height:1.25;color:#ffffff;">Your Hollow Access Key</h1>
      </td>
    </tr>
    <tr>
      <td style="padding:24px 28px;font-size:14px;line-height:1.65;color:#c3cbe2;">
        <p style="margin:0 0 16px;">${safeGreeting}</p>
        <p style="margin:0 0 18px;">${leadCopy}</p>
        <div style="background:#0b0f1c;border:1px solid #354066;border-radius:8px;padding:16px 18px;margin:0 0 20px;">
          <div style="font-size:11px;letter-spacing:0.08em;text-transform:uppercase;color:#8e99bf;font-family:ui-monospace,SFMono-Regular,Menlo,monospace;margin-bottom:6px;">Billing Email</div>
          <div style="font-size:14px;color:#e6eaf7;font-family:ui-monospace,SFMono-Regular,Menlo,monospace;margin-bottom:14px;">${safeEmail}</div>
          <div style="font-size:11px;letter-spacing:0.08em;text-transform:uppercase;color:#8e99bf;font-family:ui-monospace,SFMono-Regular,Menlo,monospace;margin-bottom:6px;">Hollow Access Key</div>
          <div style="font-size:18px;font-weight:700;letter-spacing:0.06em;color:#ffffff;font-family:ui-monospace,SFMono-Regular,Menlo,monospace;">${safeKey}</div>
        </div>
        <p style="margin:0 0 18px;">
          <a href="${safeDownload}" style="display:inline-block;background:#6d7cff;color:#ffffff;text-decoration:none;font-weight:600;padding:11px 18px;border-radius:6px;">Download Hollow for macOS</a>
        </p>
        <ol style="margin:0 0 20px;padding-left:20px;color:#b8c1db;">
          <li style="margin-bottom:6px;">Open <code>Hollow-macOS.dmg</code> and drag <code>Hollow.app</code> to Applications.</li>
          <li style="margin-bottom:6px;">Control-click <code>Hollow.app</code> and choose <strong>Open</strong> on first launch.</li>
          <li>Enter your billing email and Access Key above to activate Hollow.</li>
        </ol>
        <p style="margin:0 0 14px;font-size:13px;color:#9da7c4;">
          <a href="${safeOrders}" style="color:#9eb0ff;">${ordersLabel}</a>
        </p>
        <p style="margin:18px 0 0;padding-top:16px;border-top:1px solid #262e46;font-size:12px;color:#828cab;">
          Save this email in a password manager. Hollow stores only a one-way cryptographic hash of your Access Key. Reply to this email if you need help.
        </p>
      </td>
    </tr>
  </table>
</body>
</html>`;

  return { subject, html, text };
}

function buildSubscriptionCanceledEmail(opts: {
  origin: string;
  customerEmail: string;
  keyPrefix: string | null;
}): { subject: string; html: string; text: string } {
  const subscribeUrl = `${opts.origin}/#availability`;
  const keyNote = opts.keyPrefix ? ` (${opts.keyPrefix}…)` : "";
  const subject = "Your Hollow Browser subscription has ended";
  const text = [
    "Hi,",
    "",
    `Your Hollow Browser subscription for ${opts.customerEmail} has ended and the associated Access Key${keyNote} has been deactivated.`,
    "",
    "Your local browser profiles, cookies, and settings on your Mac remain untouched on your device.",
    `You can re-subscribe anytime at ${subscribeUrl} to receive a new Access Key.`,
    "",
    "Questions? Reply to this email or write to support@hollowbrowser.com.",
    "",
    "— Hollow Browser",
  ].join("\n");

  const html = `<!doctype html>
<html lang="en">
<body style="margin:0;padding:24px;background:#0b0f1c;color:#e6eaf7;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif;">
  <table role="presentation" width="100%" cellspacing="0" cellpadding="0" style="max-width:560px;margin:0 auto;background:#131827;border:1px solid #2c3450;border-radius:10px;overflow:hidden;">
    <tr>
      <td style="padding:26px 28px;font-size:14px;line-height:1.65;color:#c3cbe2;">
        <h1 style="margin:0 0 14px;font-size:20px;color:#ffffff;">Subscription ended</h1>
        <p style="margin:0 0 14px;">Your Hollow Browser subscription for <code>${escapeEmailHtml(opts.customerEmail)}</code> has ended and its Access Key${escapeEmailHtml(keyNote)} has been deactivated.</p>
        <p style="margin:0 0 18px;">Your local profiles and data stay on your Mac. You can reactivate anytime by subscribing again on hollowbrowser.com.</p>
        <p style="margin:0;">
          <a href="${escapeEmailHtml(subscribeUrl)}" style="display:inline-block;background:#6d7cff;color:#ffffff;text-decoration:none;font-weight:600;padding:10px 16px;border-radius:6px;">Resubscribe on hollowbrowser.com</a>
        </p>
      </td>
    </tr>
  </table>
</body>
</html>`;

  return { subject, html, text };
}

async function sendAccessKeyEmailIfNeeded(
  db: D1DatabaseBinding,
  env: BillingEnv,
  opts: {
    keyRowId: string;
    sessionId: string;
    customerEmail: string;
    customerName: string | null;
    accessKey: string;
    purchaseType?: "subscription" | "one_time";
    force?: boolean;
  }
): Promise<{ sent: boolean; messageId: string | null; error?: string }> {
  if (!env.EMAIL || !isDeliverableEmail(opts.customerEmail)) {
    return { sent: false, messageId: null };
  }

  if (!opts.force) {
    const existing = await db
      .prepare(
        "SELECT email_sent_at, email_message_id FROM access_keys WHERE id = ?"
      )
      .bind(opts.keyRowId)
      .first<{
        email_sent_at: string | null;
        email_message_id: string | null;
      }>();
    if (existing?.email_sent_at) {
      return { sent: true, messageId: existing.email_message_id ?? null };
    }
  }

  const msg = buildAccessKeyEmail({
    origin: getPublicOrigin(env),
    customerEmail: opts.customerEmail,
    customerName: opts.customerName,
    accessKey: opts.accessKey,
    sessionId: opts.sessionId,
    purchaseType: opts.purchaseType,
  });

  try {
    const result = await env.EMAIL.send({
      from: getEmailFrom(env),
      replyTo: getEmailReplyTo(env),
      to: opts.customerEmail,
      subject: msg.subject,
      html: msg.html,
      text: msg.text,
    });
    const messageId = asString(result?.messageId);
    await db
      .prepare(
        "UPDATE access_keys SET email_sent_at = ?, email_message_id = ? WHERE id = ?"
      )
      .bind(new Date().toISOString(), messageId, opts.keyRowId)
      .run();
    return { sent: true, messageId };
  } catch (err) {
    const errMsg = err instanceof Error ? err.message : "unknown email error";
    console.error("Failed to send Access Key email:", errMsg);
    return { sent: false, messageId: null, error: errMsg };
  }
}

export function isSalesEnabled(env: BillingEnv): boolean {
  return env.HOLLOW_SALES_ENABLED?.trim() === "true";
}

export function isLiveModeAllowed(env: BillingEnv): boolean {
  return env.HOLLOW_STRIPE_LIVE_MODE?.trim() === "true";
}

/** sk_test_/rk_test_ keys are always usable; live keys need HOLLOW_STRIPE_LIVE_MODE. */
export function isStripeKeyUsable(env: BillingEnv): boolean {
  const key = env.STRIPE_SECRET_KEY?.trim() || "";
  if (/^(sk|rk)_test_/.test(key)) return true;
  if (/^(sk|rk)_live_/.test(key)) return isLiveModeAllowed(env);
  return false;
}

export function isBillingConfigured(env: BillingEnv): boolean {
  return Boolean(
    isSalesEnabled(env) &&
      isStripeKeyUsable(env) &&
      env.BILLING_DB &&
      getStripePriceId(env)
  );
}

export function isWebhookConfigured(env: BillingEnv): boolean {
  return Boolean(env.STRIPE_WEBHOOK_SECRET?.trim() && env.BILLING_DB);
}

export function getStripePriceId(env: BillingEnv): string {
  return env.HOLLOW_STRIPE_PRICE_ID?.trim() || "";
}

export function getPortalConfigId(env: BillingEnv): string {
  return env.HOLLOW_STRIPE_PORTAL_CONFIG_ID?.trim() || DEFAULT_PORTAL_CONFIG_ID;
}

export function getBillingMode(env: BillingEnv): "subscription" | "payment" {
  return env.HOLLOW_BILLING_MODE?.trim().toLowerCase() === "payment"
    ? "payment"
    : "subscription";
}

export function isAutomaticTaxEnabled(env: BillingEnv): boolean {
  return env.HOLLOW_AUTOMATIC_TAX?.trim().toLowerCase() === "true";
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
  formParams?: Record<string, string>,
  // "service" is for customers who already paid (the legacy subscription
  // portal) and may use a live key; "sales" calls need test mode or
  // HOLLOW_STRIPE_LIVE_MODE.
  purpose: "sales" | "service" = "sales"
): Promise<{ ok: boolean; status: number; data: StripeObject }> {
  const secretKey = env.STRIPE_SECRET_KEY?.trim();
  if (!secretKey) {
    return {
      ok: false,
      status: 503,
      data: { error: { message: "Stripe secret key is not configured." } },
    };
  }
  if (purpose === "sales" && !isStripeKeyUsable(env)) {
    return {
      ok: false,
      status: 503,
      data: {
        error: {
          message:
            "Live-mode Stripe keys are refused until HOLLOW_STRIPE_LIVE_MODE is true.",
        },
      },
    };
  }

  const headers: Record<string, string> = {
    Authorization: `Bearer ${secretKey}`,
    "Stripe-Version": "2025-03-31.basil",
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

  // "payment" is the one-off licence; "subscription" is the legacy monthly plan.
  const mode = asString(session.mode) || "subscription";
  if (mode !== "payment" && mode !== "subscription") {
    return { provisioned: false, ignored: true };
  }
  const oneTime = mode === "payment";

  const customerDetails = asObject(session.customer_details);
  const totalDetails = asObject(session.total_details);
  const expandedSub = asObject(session.subscription);

  const customerId = extractCustomerId(session.customer);
  const subscriptionId = oneTime
    ? null
    : extractSubscriptionId(session.subscription);
  const paymentIntentId = extractCustomerId(session.payment_intent);
  const customerEmail =
    asString(customerDetails?.email) ||
    asString(session.customer_email) ||
    "unknown@hollowbrowser.com";
  const customerName = asString(customerDetails?.name);
  const amountTotal = asNumber(session.amount_total);
  const taxAmount = asNumber(totalDetails?.amount_tax);
  const currency = asString(session.currency) || "usd";
  const subStatus = oneTime
    ? "paid"
    : asString(expandedSub?.status) || "active";
  const currentPeriodEnd = oneTime
    ? null
    : extractCurrentPeriodEnd(expandedSub);
  const cancelAtPeriodEnd =
    !oneTime && expandedSub?.cancel_at_period_end === true ? 1 : 0;
  const priceId =
    asString(asObject(session.metadata)?.price_id) ||
    getStripePriceId(env) ||
    LEGACY_SUBSCRIPTION_PRICE_ID;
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
        stripe_payment_intent_id,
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
      ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
      ON CONFLICT(stripe_checkout_session_id) DO UPDATE SET
        stripe_customer_id = COALESCE(excluded.stripe_customer_id, billing_subscriptions.stripe_customer_id),
        stripe_subscription_id = COALESCE(excluded.stripe_subscription_id, billing_subscriptions.stripe_subscription_id),
        stripe_payment_intent_id = COALESCE(excluded.stripe_payment_intent_id, billing_subscriptions.stripe_payment_intent_id),
        customer_email = excluded.customer_email,
        customer_name = COALESCE(excluded.customer_name, billing_subscriptions.customer_name),
        status = CASE
          WHEN billing_subscriptions.status IN ('refunded', 'disputed') THEN billing_subscriptions.status
          ELSE excluded.status
        END,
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
      paymentIntentId,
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
      "SELECT id, reveal_plaintext, email_sent_at FROM access_keys WHERE stripe_checkout_session_id = ?"
    )
    .bind(sessionId)
    .first<{
      id: string;
      reveal_plaintext: string | null;
      email_sent_at: string | null;
    }>();

  if (!existingKey) {
    const key = await mintAccessKey();
    const keyRowId = `key_${crypto.randomUUID()}`;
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
        keyRowId,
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

    await sendAccessKeyEmailIfNeeded(db, env, {
      keyRowId,
      sessionId,
      customerEmail,
      customerName,
      accessKey: key.plaintext,
      purchaseType: oneTime ? "one_time" : "subscription",
    });
  } else if (existingKey.reveal_plaintext && !existingKey.email_sent_at) {
    await sendAccessKeyEmailIfNeeded(db, env, {
      keyRowId: existingKey.id,
      sessionId,
      customerEmail,
      customerName,
      accessKey: existingKey.reveal_plaintext,
      purchaseType: oneTime ? "one_time" : "subscription",
    });
  }

  return { provisioned: true };
}

async function syncSubscriptionLifecycle(
  db: D1DatabaseBinding,
  subscription: StripeObject,
  env: BillingEnv,
  nowMs = Date.now()
): Promise<{ updated: boolean; ignored?: boolean }> {
  const stripeSubId = asString(subscription.id);
  if (!stripeSubId) return { updated: false, ignored: true };

  const existing = await db
    .prepare(
      "SELECT id, product_key, customer_email, status FROM billing_subscriptions WHERE stripe_subscription_id = ?"
    )
    .bind(stripeSubId)
    .first<{
      id: string;
      product_key: string;
      customer_email: string;
      status: string;
    }>();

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
  const wasRevoked = REVOKED_SUBSCRIPTION_STATUSES.has(existing.status);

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
    const keyInfo = await db
      .prepare("SELECT key_prefix FROM access_keys WHERE subscription_id = ?")
      .bind(existing.id)
      .first<{ key_prefix: string }>();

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

    if (
      !wasRevoked &&
      env.EMAIL &&
      isDeliverableEmail(existing.customer_email)
    ) {
      const msg = buildSubscriptionCanceledEmail({
        origin: getPublicOrigin(env),
        customerEmail: existing.customer_email,
        keyPrefix: keyInfo?.key_prefix ?? null,
      });
      try {
        await env.EMAIL.send({
          from: getEmailFrom(env),
          replyTo: getEmailReplyTo(env),
          to: existing.customer_email,
          subject: msg.subject,
          html: msg.html,
          text: msg.text,
        });
      } catch (err) {
        console.error(
          "Failed to send cancellation email:",
          err instanceof Error ? err.message : "unknown error"
        );
      }
    }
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

function paymentIntentIdOf(obj: StripeObject): string | null {
  return extractCustomerId(obj.payment_intent);
}

async function setOneTimeLicenceStatus(
  db: D1DatabaseBinding,
  paymentIntentId: string,
  status: "paid" | "refunded" | "disputed",
  nowMs: number
): Promise<{ updated: boolean; ignored?: boolean }> {
  const existing = await db
    .prepare(
      "SELECT id, status FROM billing_subscriptions WHERE stripe_payment_intent_id = ?"
    )
    .bind(paymentIntentId)
    .first<{ id: string; status: string }>();
  if (!existing) return { updated: false, ignored: true };

  const nowIso = new Date(nowMs).toISOString();
  await db
    .prepare(
      "UPDATE billing_subscriptions SET status = ?, updated_at = ? WHERE id = ?"
    )
    .bind(status, nowIso, existing.id)
    .run();

  if (status === "paid") {
    await db
      .prepare(
        "UPDATE access_keys SET status = 'active', revoked_at = NULL WHERE subscription_id = ?"
      )
      .bind(existing.id)
      .run();
  } else {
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
  }
  return { updated: true };
}

/**
 * Full refund of a subscription charge often has no payment intent stored on
 * the checkout row. Revoke every non-terminal Hollow licence for that Stripe
 * customer. A partial refund never reaches here.
 */
async function revokeLicencesForCustomer(
  db: D1DatabaseBinding,
  customerId: string,
  nowMs: number
): Promise<{ updated: boolean; ignored?: boolean }> {
  const found = await db
    .prepare(
      `SELECT id, status FROM billing_subscriptions
       WHERE stripe_customer_id = ? AND product_key = ?`
    )
    .bind(customerId, HOLLOW_PRODUCT_KEY)
    .all<{ id: string; status: string }>();
  const targets = (found.results ?? []).filter(
    row => row.status !== "refunded" && row.status !== "canceled"
  );
  if (targets.length === 0) return { updated: false, ignored: true };

  const nowIso = new Date(nowMs).toISOString();
  for (const row of targets) {
    await db
      .prepare(
        "UPDATE billing_subscriptions SET status = 'refunded', updated_at = ? WHERE id = ?"
      )
      .bind(nowIso, row.id)
      .run();
    await db
      .prepare(
        `UPDATE access_keys
         SET status = 'revoked',
             revoked_at = COALESCE(revoked_at, ?),
             reveal_plaintext = NULL
         WHERE subscription_id = ?`
      )
      .bind(nowIso, row.id)
      .run();
  }
  return { updated: true };
}

/**
 * A full refund revokes the licence; a partial refund leaves it alone. A new
 * dispute suspends the key; a dispute closed in our favour restores it.
 */
async function syncChargeLifecycle(
  db: D1DatabaseBinding,
  eventType: string,
  obj: StripeObject,
  nowMs = Date.now()
): Promise<{ updated: boolean; ignored?: boolean }> {
  const paymentIntentId = paymentIntentIdOf(obj);

  if (eventType === "charge.refunded") {
    if (obj.refunded !== true) return { updated: false, ignored: true };
    if (paymentIntentId) {
      const byPayment = await setOneTimeLicenceStatus(
        db,
        paymentIntentId,
        "refunded",
        nowMs
      );
      if (!byPayment.ignored) return byPayment;
    }
    const customerId = extractCustomerId(obj.customer);
    if (!customerId) return { updated: false, ignored: true };
    return revokeLicencesForCustomer(db, customerId, nowMs);
  }
  if (!paymentIntentId) return { updated: false, ignored: true };
  if (eventType === "charge.dispute.created") {
    return setOneTimeLicenceStatus(db, paymentIntentId, "disputed", nowMs);
  }
  if (eventType === "charge.dispute.closed") {
    const outcome = asString(obj.status);
    if (outcome === "won") {
      return setOneTimeLicenceStatus(db, paymentIntentId, "paid", nowMs);
    }
    if (outcome === "lost") {
      return setOneTimeLicenceStatus(db, paymentIntentId, "refunded", nowMs);
    }
  }
  return { updated: false, ignored: true };
}

export function handleBillingConfig(env: BillingEnv): Response {
  const mode = getBillingMode(env);
  if (mode === "payment") {
    return jsonResponse({
      enabled: isBillingConfigured(env),
      webhookConfigured: isWebhookConfigured(env),
      emailConfigured: Boolean(env.EMAIL),
      salesEnabled: isSalesEnabled(env),
      priceId: getStripePriceId(env) || null,
      productKey: HOLLOW_PRODUCT_KEY,
      mode: "payment",
      currency: ONE_TIME_CURRENCY,
      unitAmount: ONE_TIME_UNIT_AMOUNT,
      interval: null,
      taxInclusive: true,
      automaticTax: isAutomaticTaxEnabled(env),
      trialDays: TRIAL_DAYS,
    });
  }
  return jsonResponse({
    enabled: isBillingConfigured(env),
    webhookConfigured: isWebhookConfigured(env),
    emailConfigured: Boolean(env.EMAIL),
    salesEnabled: isSalesEnabled(env),
    priceId: getStripePriceId(env) || null,
    productKey: HOLLOW_PRODUCT_KEY,
    mode: "subscription",
    currency: SUBSCRIPTION_CURRENCY,
    unitAmount: SUBSCRIPTION_UNIT_AMOUNT,
    interval: SUBSCRIPTION_INTERVAL,
    taxInclusive: false,
    automaticTax: isAutomaticTaxEnabled(env),
    portalLoginUrl: env.HOLLOW_STRIPE_PORTAL_LOGIN_URL?.trim() || null,
    trialDays: TRIAL_DAYS,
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
          "Checkout isn't open yet. You can download Hollow and use the 7-day free trial in the meantime.",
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
  const mode = getBillingMode(env);
  const autoTax = isAutomaticTaxEnabled(env);

  const params: Record<string, string> =
    mode === "payment"
      ? {
          mode: "payment",
          "line_items[0][price]": priceId,
          "line_items[0][quantity]": "1",
          billing_address_collection: "auto",
          allow_promotion_codes: "true",
          "automatic_tax[enabled]": autoTax ? "true" : "false",
          customer_creation: "always",
          "metadata[product_key]": HOLLOW_PRODUCT_KEY,
          "metadata[app]": "hollow",
          "metadata[price_id]": priceId,
          "payment_intent_data[metadata][product_key]": HOLLOW_PRODUCT_KEY,
          "payment_intent_data[metadata][app]": "hollow",
          success_url: `${origin}/orders?checkout=success&session_id={CHECKOUT_SESSION_ID}`,
          cancel_url: `${origin}/orders?checkout=cancelled`,
        }
      : {
          mode: "subscription",
          "line_items[0][price]": priceId,
          "line_items[0][quantity]": "1",
          billing_address_collection: "auto",
          ...(autoTax ? { "tax_id_collection[enabled]": "true" } : {}),
          allow_promotion_codes: "true",
          "automatic_tax[enabled]": autoTax ? "true" : "false",
          "metadata[product_key]": HOLLOW_PRODUCT_KEY,
          "metadata[app]": "hollow",
          "metadata[price_id]": priceId,
          "subscription_data[metadata][product_key]": HOLLOW_PRODUCT_KEY,
          "subscription_data[metadata][app]": "hollow",
          success_url: `${origin}/orders?checkout=success&session_id={CHECKOUT_SESSION_ID}`,
          cancel_url: `${origin}/orders?checkout=cancelled`,
        };
  if (customerEmail) {
    params.customer_email = customerEmail;
  }

  let result = await stripeRequest(env, "POST", "/checkout/sessions", params);
  if (!result.ok && autoTax) {
    const firstErr = asString(asObject(result.data.error)?.message) || "";
    if (/stripe tax|automatic_tax/i.test(firstErr)) {
      const retryParams: Record<string, string> = {
        ...params,
        "automatic_tax[enabled]": "false",
      };
      delete retryParams["tax_id_collection[enabled]"];
      result = await stripeRequest(
        env,
        "POST",
        "/checkout/sessions",
        retryParams
      );
    }
  }
  if (!result.ok) {
    const stripeErr = asObject(result.data.error);
    const errMessage =
      asString(stripeErr?.message) ||
      "Unable to create Stripe checkout session.";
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

  const claimed = await db
    .prepare(
      `INSERT OR IGNORE INTO processed_stripe_events (event_id, event_type, created_at)
       VALUES (?, ?, ?)`
    )
    .bind(eventId, eventType, new Date().toISOString())
    .run();
  if ((claimed.meta?.changes ?? 0) < 1) {
    return jsonResponse({ received: true, duplicate: true }, 200);
  }

  try {
    let ignored = false;
    if (eventType === "checkout.session.completed") {
      const outcome = await provisionFromCheckoutSession(db, dataObj, env);
      ignored = Boolean(outcome.ignored);
      if (outcome.provisioned) {
        const sessionId = asString(dataObj.id);
        if (sessionId) {
          const customerDetails = asObject(dataObj.customer_details);
          try {
            await reportPurchase(env, {
              eventId: await analyticsEventId(
                env.HOLLOW_ANALYTICS_EVENT_SECRET,
                sessionId
              ),
              amountTotalCents: asNumber(dataObj.amount_total),
              currency: asString(dataObj.currency),
              email:
                asString(customerDetails?.email) ||
                asString(dataObj.customer_email),
              eventSourceUrl: `${getPublicOrigin(env)}/orders`,
            });
          } catch (err) {
            console.error(
              "Purchase analytics failed:",
              err instanceof Error ? err.message : "unknown error"
            );
          }
        }
      }
    } else if (
      eventType === "customer.subscription.created" ||
      eventType === "customer.subscription.updated" ||
      eventType === "customer.subscription.deleted"
    ) {
      const outcome = await syncSubscriptionLifecycle(db, dataObj, env);
      ignored = Boolean(outcome.ignored);
    } else if (
      eventType === "invoice.paid" ||
      eventType === "invoice.payment_failed"
    ) {
      const outcome = await syncInvoiceLifecycle(db, dataObj, eventType);
      ignored = Boolean(outcome.ignored);
    } else if (
      eventType === "charge.refunded" ||
      eventType === "charge.dispute.created" ||
      eventType === "charge.dispute.closed"
    ) {
      const outcome = await syncChargeLifecycle(db, eventType, dataObj);
      ignored = Boolean(outcome.ignored);
    } else {
      ignored = true;
    }

    return jsonResponse({ received: true, ignored }, 200);
  } catch (err) {
    await db
      .prepare("DELETE FROM processed_stripe_events WHERE event_id = ?")
      .bind(eventId)
      .run();
    console.error(
      "Stripe webhook handler failed:",
      err instanceof Error ? err.message : "unknown error"
    );
    return textResponse("Webhook handler failed.", 500);
  }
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
  const emailParam = (url.searchParams.get("email") || "").trim().toLowerCase();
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
  let accessKeyReveal:
    | "email_required"
    | "email_mismatch"
    | "available"
    | "expired"
    | "unavailable" = "unavailable";
  const emailMatches =
    emailParam.length > 0 &&
    sub.customer_email.trim().toLowerCase() === emailParam;

  if (keyRow) {
    const withinWindow = Boolean(
      keyRow.status === "active" &&
        keyRow.reveal_plaintext &&
        keyRow.reveal_expires_at &&
        nowMs <= keyRow.reveal_expires_at
    );
    if (withinWindow) {
      revealExpiresAt = keyRow.reveal_expires_at;
      if (!emailParam) {
        accessKeyReveal = "email_required";
      } else if (!emailMatches) {
        accessKeyReveal = "email_mismatch";
      } else {
        accessKey = keyRow.reveal_plaintext;
        accessKeyReveal = "available";
      }
    } else if (keyRow.status === "active" && keyRow.reveal_plaintext) {
      revealExpired = true;
      accessKeyReveal = "expired";
      await db
        .prepare("UPDATE access_keys SET reveal_plaintext = NULL WHERE id = ?")
        .bind(keyRow.id)
        .run();
    } else if (keyRow.status === "active") {
      revealExpired = true;
      accessKeyReveal = "expired";
    }
  }

  return jsonResponse({
    state: "confirmed",
    productKey: sub.product_key,
    purchaseType: sub.stripe_subscription_id ? "subscription" : "one_time",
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
    accessKeyReveal,
    revealExpired,
    revealExpiresAt,
    analyticsEventId: await analyticsEventId(
      env.HOLLOW_ANALYTICS_EVENT_SECRET,
      sessionId
    ),
    emailSent: Boolean(keyRow?.email_sent_at),
    emailConfigured: Boolean(env.EMAIL),
    // Only legacy subscriptions have anything to manage in the portal.
    portalAvailable: Boolean(
      sub.stripe_subscription_id &&
        sub.stripe_customer_id &&
        env.STRIPE_SECRET_KEY?.trim()
    ),
    ga4MeasurementId: publicGa4MeasurementId(env),
  });
}

export async function handleResendKeyEmail(
  request: Request,
  env: BillingEnv,
  nowMs = Date.now()
): Promise<Response> {
  if (request.method !== "POST") {
    return new Response("Method Not Allowed", {
      status: 405,
      headers: { Allow: "POST" },
    });
  }

  if (!env.BILLING_DB || !env.EMAIL) {
    return jsonResponse(
      {
        error: "Automated email delivery is not configured on this deployment.",
      },
      503
    );
  }
  const resendLimited = await enforceIpRateLimit(
    request,
    env.BILLING_DB,
    "resend",
    RESEND_IP_LIMIT,
    nowMs
  );
  if (resendLimited) return resendLimited;

  let sessionId = "";
  let email = "";
  try {
    const parsed = (await request.json()) as Record<string, unknown>;
    sessionId = asString(parsed.sessionId) || "";
    email = (asString(parsed.email) || "").toLowerCase();
  } catch {
    return jsonResponse({ error: "Invalid JSON request body." }, 400);
  }

  if (!CHECKOUT_SESSION_RE.test(sessionId)) {
    return jsonResponse({ error: "Invalid checkout session ID." }, 400);
  }
  if (!isDeliverableEmail(email)) {
    return jsonResponse(
      { error: "Enter the billing email for this checkout." },
      403
    );
  }

  const sub = await env.BILLING_DB.prepare(
    "SELECT customer_email, customer_name, product_key, stripe_subscription_id FROM billing_subscriptions WHERE stripe_checkout_session_id = ?"
  )
    .bind(sessionId)
    .first<{
      customer_email: string;
      customer_name: string | null;
      product_key: string;
      stripe_subscription_id: string | null;
    }>();

  const keyRow = await env.BILLING_DB.prepare(
    "SELECT * FROM access_keys WHERE stripe_checkout_session_id = ?"
  )
    .bind(sessionId)
    .first<AccessKeyRow>();

  if (
    !sub ||
    !keyRow ||
    sub.product_key !== HOLLOW_PRODUCT_KEY ||
    sub.customer_email.trim().toLowerCase() !== email
  ) {
    return jsonResponse(
      { error: "Enter the billing email for this checkout." },
      403
    );
  }

  if (
    keyRow.status !== "active" ||
    !keyRow.reveal_plaintext ||
    !keyRow.reveal_expires_at ||
    nowMs > keyRow.reveal_expires_at
  ) {
    return jsonResponse(
      {
        error:
          "The 30-minute reveal window for this session has expired. Email support@hollowbrowser.com from your billing email if you need a key reissue.",
      },
      410
    );
  }

  const sent = await sendAccessKeyEmailIfNeeded(env.BILLING_DB, env, {
    keyRowId: keyRow.id,
    sessionId,
    customerEmail: sub.customer_email,
    customerName: sub.customer_name,
    accessKey: keyRow.reveal_plaintext,
    purchaseType: sub.stripe_subscription_id ? "subscription" : "one_time",
    force: true,
  });

  if (!sent.sent) {
    return jsonResponse(
      {
        error:
          "Could not send email right now. Please save or copy your key on screen.",
      },
      502
    );
  }

  return jsonResponse({
    sent: true,
    customerEmailMasked: maskEmail(sub.customer_email),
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

  if (!env.STRIPE_SECRET_KEY?.trim() || !env.BILLING_DB) {
    return jsonResponse(
      { error: "Billing portal is not enabled on this deployment yet." },
      503
    );
  }
  const portalLimited = await enforceIpRateLimit(
    request,
    env.BILLING_DB,
    "portal",
    PORTAL_SESSION_IP_LIMIT
  );
  if (portalLimited) return portalLimited;

  let sessionId = "";
  let email = "";
  try {
    const parsed = (await request.json()) as Record<string, unknown>;
    sessionId = asString(parsed.sessionId) || "";
    email = (asString(parsed.email) || "").toLowerCase();
  } catch {
    return jsonResponse({ error: "Invalid JSON request body." }, 400);
  }

  if (!CHECKOUT_SESSION_RE.test(sessionId)) {
    return jsonResponse({ error: "Invalid checkout session ID." }, 400);
  }
  if (!isDeliverableEmail(email)) {
    return jsonResponse(
      { error: "Enter the billing email for this checkout." },
      403
    );
  }

  const sub = await env.BILLING_DB.prepare(
    `SELECT stripe_customer_id, stripe_subscription_id, product_key, customer_email
     FROM billing_subscriptions
     WHERE stripe_checkout_session_id = ?`
  )
    .bind(sessionId)
    .first<{
      stripe_customer_id: string | null;
      stripe_subscription_id: string | null;
      product_key: string;
      customer_email: string;
    }>();

  if (
    !sub ||
    sub.product_key !== HOLLOW_PRODUCT_KEY ||
    sub.customer_email.trim().toLowerCase() !== email
  ) {
    return jsonResponse(
      { error: "Enter the billing email for this checkout." },
      403
    );
  }

  if (sub && !sub.stripe_subscription_id) {
    return jsonResponse(
      {
        error:
          "One-off licences have nothing to manage in a billing portal. Email support@hollowbrowser.com for receipts or refunds.",
      },
      404
    );
  }

  if (
    !sub ||
    sub.product_key !== HOLLOW_PRODUCT_KEY ||
    !sub.stripe_customer_id
  ) {
    return jsonResponse(
      { error: "No billing customer found for this checkout session." },
      404
    );
  }

  const origin = getPublicOrigin(env);
  const result = await stripeRequest(
    env,
    "POST",
    "/billing_portal/sessions",
    {
      customer: sub.stripe_customer_id,
      configuration: getPortalConfigId(env),
      return_url: `${origin}/orders`,
    },
    "service"
  );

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

export const PORTAL_LINK_ACK =
  "If that email has a Hollow subscription, a billing portal link is on its way.";

const PORTAL_RATE_WINDOW_MS = 60 * 60 * 1000;
const PORTAL_IP_LIMIT = 6;
const PORTAL_EMAIL_LIMIT = 3;
export const VERIFY_IP_LIMIT = 30;
export const TRIAL_IP_LIMIT = 20;
export const RESEND_IP_LIMIT = 5;
export const PORTAL_SESSION_IP_LIMIT = 10;

async function enforceIpRateLimit(
  request: Request,
  db: D1DatabaseBinding,
  scope: string,
  limit: number,
  nowMs = Date.now()
): Promise<Response | null> {
  const bucket = `${scope}:${await sha256Hex(`${scope}-ip:${portalClientIp(request)}`)}`;
  if (await consumePortalRateLimit(db, bucket, limit, nowMs)) return null;
  return jsonResponse({ error: "Please try again in a moment." }, 429);
}

function portalClientIp(request: Request): string {
  const cf = request.headers.get("CF-Connecting-IP")?.trim();
  if (cf) return cf.slice(0, 80);
  const forwarded = request.headers
    .get("x-forwarded-for")
    ?.split(",")[0]
    ?.trim();
  if (forwarded) return forwarded.slice(0, 80);
  return "unknown";
}

/** Returns true while the bucket is still inside its hourly limit. */
async function consumePortalRateLimit(
  db: D1DatabaseBinding,
  bucket: string,
  limit: number,
  nowMs: number
): Promise<boolean> {
  await db
    .prepare(
      `INSERT INTO billing_portal_rate_limits (bucket, window_start, hit_count)
       VALUES (?, ?, 1)
       ON CONFLICT(bucket) DO UPDATE SET
         window_start = CASE
           WHEN excluded.window_start - billing_portal_rate_limits.window_start >= ? THEN excluded.window_start
           ELSE billing_portal_rate_limits.window_start
         END,
         hit_count = CASE
           WHEN excluded.window_start - billing_portal_rate_limits.window_start >= ? THEN 1
           ELSE billing_portal_rate_limits.hit_count + 1
         END`
    )
    .bind(bucket, nowMs, PORTAL_RATE_WINDOW_MS, PORTAL_RATE_WINDOW_MS)
    .run();
  const row = await db
    .prepare(
      "SELECT hit_count FROM billing_portal_rate_limits WHERE bucket = ?"
    )
    .bind(bucket)
    .first<{ hit_count: number }>();
  return (Number(row?.hit_count) || 1) <= limit;
}

function buildPortalLinkEmail(portalUrl: string): {
  subject: string;
  html: string;
  text: string;
} {
  const safeUrl = escapeEmailHtml(portalUrl);
  const subject = "Your Hollow billing portal link";
  const text = [
    "Use the link below to open the Stripe Billing Portal for your Hollow subscription.",
    "You can update your card, download invoices, or cancel there.",
    "",
    portalUrl,
    "",
    "The link expires soon. You can request another from https://hollowbrowser.com/orders.",
    "",
    "If you did not ask for this, you can ignore this email.",
    "",
    "— Hollow Browser",
  ].join("\n");
  const html = `<!DOCTYPE html>
<html><body style="font-family:-apple-system,Segoe UI,sans-serif;color:#161616;line-height:1.5;">
  <p>Use the link below to open the Stripe Billing Portal for your Hollow subscription. You can update your card, download invoices, or cancel there.</p>
  <p><a href="${safeUrl}">Open the billing portal</a></p>
  <p>The link expires soon. You can request another from <a href="https://hollowbrowser.com/orders">hollowbrowser.com/orders</a>.</p>
  <p>If you did not ask for this, you can ignore this email.</p>
</body></html>`;
  return { subject, html, text };
}

/**
 * Emails a Stripe Billing Portal link for a purchase email.
 * The response is identical whether or not that email is on file.
 */
export async function handleRequestPortalLink(
  request: Request,
  env: BillingEnv,
  nowMs = Date.now()
): Promise<Response> {
  if (request.method !== "POST") {
    return new Response("Method Not Allowed", {
      status: 405,
      headers: { Allow: "POST" },
    });
  }
  const db = env.BILLING_DB;
  if (!db) {
    return jsonResponse({ error: "Billing lookup is not configured." }, 503);
  }

  const ipBucket = `ip:${await sha256Hex(`portal-ip:${portalClientIp(request)}`)}`;
  if (!(await consumePortalRateLimit(db, ipBucket, PORTAL_IP_LIMIT, nowMs))) {
    return jsonResponse({ error: "Please try again in a moment." }, 429);
  }

  let email = "";
  try {
    const parsed = (await request.json()) as Record<string, unknown>;
    email = (asString(parsed.email) || "").toLowerCase();
  } catch {
    return jsonResponse({ error: "Invalid JSON request body." }, 400);
  }
  if (!isDeliverableEmail(email) || email.length > 254) {
    return jsonResponse({ error: "Enter a valid email address." }, 400);
  }

  const emailBucket = `email:${await sha256Hex(`portal-email:${email}`)}`;
  if (
    !(await consumePortalRateLimit(db, emailBucket, PORTAL_EMAIL_LIMIT, nowMs))
  ) {
    return jsonResponse({ error: "Please try again in a moment." }, 429);
  }

  const ack = jsonResponse({ ok: true, message: PORTAL_LINK_ACK }, 200);
  if (!env.EMAIL || !env.STRIPE_SECRET_KEY?.trim()) return ack;

  const row = await db
    .prepare(
      `SELECT stripe_customer_id
       FROM billing_subscriptions
       WHERE lower(customer_email) = ?
         AND product_key = ?
         AND stripe_customer_id IS NOT NULL
         AND stripe_subscription_id IS NOT NULL
       ORDER BY updated_at DESC
       LIMIT 1`
    )
    .bind(email, HOLLOW_PRODUCT_KEY)
    .first<{ stripe_customer_id: string }>();
  if (!row?.stripe_customer_id) return ack;

  const origin = getPublicOrigin(env);
  const result = await stripeRequest(
    env,
    "POST",
    "/billing_portal/sessions",
    {
      customer: row.stripe_customer_id,
      configuration: getPortalConfigId(env),
      return_url: `${origin}/orders`,
    },
    "service"
  );
  const portalUrl = asString(result.data.url);
  if (!result.ok || !portalUrl) {
    console.error(
      "Billing portal link was not created:",
      asString(asObject(result.data.error)?.message) || "unknown error"
    );
    return ack;
  }

  const msg = buildPortalLinkEmail(portalUrl);
  try {
    await env.EMAIL.send({
      from: getEmailFrom(env),
      replyTo: getEmailReplyTo(env),
      to: email,
      subject: msg.subject,
      html: msg.html,
      text: msg.text,
    });
  } catch (err) {
    console.error(
      "Failed to send billing portal link:",
      err instanceof Error ? err.message : "unknown error"
    );
  }
  return ack;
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
  const verifyLimited = await enforceIpRateLimit(
    request,
    env.BILLING_DB,
    "verify",
    VERIFY_IP_LIMIT
  );
  if (verifyLimited) return verifyLimited;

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
        message:
          "Access Key not recognized. Check your confirmation page on hollowbrowser.com.",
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
      ? row.subscription_status === "refunded" ||
        row.subscription_status === "disputed"
        ? row.subscription_status
        : "revoked"
      : row.subscription_status;

  const message = valid
    ? null
    : row.subscription_status === "refunded"
      ? "This Access Key was revoked because the payment was refunded."
      : row.subscription_status === "disputed"
        ? "This Access Key is suspended while a payment dispute is open."
        : status === "revoked" || status === "canceled"
          ? "This Access Key has been revoked because the subscription is canceled."
          : "Your subscription is not currently active. Update payment details in the Billing Portal.";

  return jsonResponse({
    valid,
    status,
    message,
    plan: row.product_key,
    licenceType:
      row.subscription_status === "paid" ||
      row.subscription_status === "refunded" ||
      row.subscription_status === "disputed"
        ? "lifetime"
        : "subscription",
    keyPrefix: row.key_prefix,
    customerEmailMasked: maskEmail(row.customer_email),
    currentPeriodEnd: row.current_period_end,
    cancelAtPeriodEnd: Boolean(row.cancel_at_period_end),
    verifiedAt: new Date().toISOString(),
  });
}

/**
 * Records the first trial start for a Mac and returns it. The row is written
 * once and never moved forward, so reinstalling the app or wiping its data
 * folder does not restart the 7-day trial. The app also keeps its own copy and
 * uses whichever start is earlier, so it still works offline.
 */
export async function handleTrialStart(
  request: Request,
  env: BillingEnv,
  nowMs = Date.now()
): Promise<Response> {
  if (request.method !== "POST") {
    return new Response("Method Not Allowed", {
      status: 405,
      headers: { Allow: "POST" },
    });
  }
  const db = env.BILLING_DB;
  if (!db) {
    return jsonResponse({ error: "Trial service is not configured." }, 503);
  }
  const trialLimited = await enforceIpRateLimit(
    request,
    db,
    "trial",
    TRIAL_IP_LIMIT,
    nowMs
  );
  if (trialLimited) return trialLimited;

  let deviceId = "";
  try {
    const parsed = (await request.json()) as Record<string, unknown>;
    deviceId = (asString(parsed.deviceId) || "").toLowerCase();
  } catch {
    return jsonResponse({ error: "Invalid JSON request body." }, 400);
  }
  if (!DEVICE_ID_RE.test(deviceId)) {
    return jsonResponse({ error: "Invalid device identifier." }, 400);
  }

  const deviceHash = await sha256Hex(`hollow-trial-v1:${deviceId}`);
  const nowIso = new Date(nowMs).toISOString();
  await db
    .prepare(
      `INSERT INTO trials (device_hash, started_at, last_seen_at, check_count)
       VALUES (?, ?, ?, 1)
       ON CONFLICT(device_hash) DO UPDATE SET
         last_seen_at = excluded.last_seen_at,
         check_count = trials.check_count + 1`
    )
    .bind(deviceHash, nowIso, nowIso)
    .run();
  const row = await db
    .prepare("SELECT started_at, check_count FROM trials WHERE device_hash = ?")
    .bind(deviceHash)
    .first<{ started_at: string; check_count: number }>();
  const startedMs = row ? Date.parse(row.started_at) : nowMs;
  const expiresMs = startedMs + TRIAL_MS;
  if (row?.check_count === 1) {
    try {
      await reportStartTrial(env, { eventId: deviceHash });
    } catch (err) {
      console.error(
        "StartTrial analytics failed:",
        err instanceof Error ? err.message : "unknown error"
      );
    }
  }
  return jsonResponse({
    startedAt: new Date(startedMs).toISOString(),
    expiresAt: new Date(expiresMs).toISOString(),
    serverTime: nowIso,
    trialDays: TRIAL_DAYS,
    active: nowMs < expiresMs,
  });
}
