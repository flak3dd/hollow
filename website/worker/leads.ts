import type { BillingEnv, D1DatabaseBinding } from "./billing";
import { sha256Hex } from "./billing";

const LEAD_SOURCES = new Set(["availability", "footer", "mobile-download"]);
const LEAD_PLATFORMS = new Set(["macos", "windows", "ios"]);
const EMAIL_RE = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
const RATE_WINDOW_MS = 60 * 60 * 1000;
const IP_LIMIT = 8;
const EMAIL_LIMIT = 5;

export const LEAD_ACK = "Thanks. You're on the list.";
export const DOWNLOAD_LINK_ACK =
  "If that address can receive mail, the Mac download link is on its way.";

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      "Content-Type": "application/json; charset=utf-8",
      "Cache-Control": "no-store",
    },
  });
}

function clientIp(request: Request): string {
  const cf = request.headers.get("CF-Connecting-IP")?.trim();
  if (cf) return cf.slice(0, 80);
  const forwarded = request.headers
    .get("x-forwarded-for")
    ?.split(",")[0]
    ?.trim();
  if (forwarded) return forwarded.slice(0, 80);
  return "unknown";
}

function ackFor(source: string): string {
  return source === "mobile-download" ? DOWNLOAD_LINK_ACK : LEAD_ACK;
}

async function consumeLeadRateLimit(
  db: D1DatabaseBinding,
  bucket: string,
  limit: number,
  nowMs: number
): Promise<boolean> {
  await db
    .prepare(
      `INSERT INTO lead_rate_limits (bucket, window_start, hit_count)
       VALUES (?, ?, 1)
       ON CONFLICT(bucket) DO UPDATE SET
         window_start = CASE
           WHEN excluded.window_start - lead_rate_limits.window_start >= ? THEN excluded.window_start
           ELSE lead_rate_limits.window_start
         END,
         hit_count = CASE
           WHEN excluded.window_start - lead_rate_limits.window_start >= ? THEN 1
           ELSE lead_rate_limits.hit_count + 1
         END`
    )
    .bind(bucket, nowMs, RATE_WINDOW_MS, RATE_WINDOW_MS)
    .run();
  const row = await db
    .prepare("SELECT hit_count FROM lead_rate_limits WHERE bucket = ?")
    .bind(bucket)
    .first<{ hit_count: number }>();
  return (Number(row?.hit_count) || 1) <= limit;
}

function originOf(env: BillingEnv): string {
  const configured = env.HOLLOW_PUBLIC_ORIGIN?.trim().replace(/\/+$/, "");
  return configured || "https://hollowbrowser.com";
}

function downloadEmail(origin: string): {
  subject: string;
  text: string;
  html: string;
} {
  const url = `${origin}/downloads/Hollow-macOS.dmg`;
  const safeUrl = url
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
  return {
    subject: "Your Hollow for Mac download link",
    text: [
      "Here is the Hollow for Mac download:",
      "",
      url,
      "",
      "— Hollow Browser",
    ].join("\n"),
    html: `<!DOCTYPE html>
<html><body style="font-family:-apple-system,Segoe UI,sans-serif;color:#161616;line-height:1.5;">
  <p>Here is the Hollow for Mac download:</p>
  <p><a href="${safeUrl}">${safeUrl}</a></p>
</body></html>`,
  };
}

/**
 * Stores a lead. Repeats of the same email and source update the row.
 * A filled honeypot (`company`) is accepted and stored nowhere.
 * `mobile-download` also emails the Mac installer when the EMAIL binding is set.
 */
export async function handleCreateLead(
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
    return json({ error: "Lead capture is not configured." }, 503);
  }

  const ipBucket = `ip:${await sha256Hex(`lead-ip:${clientIp(request)}`)}`;
  if (!(await consumeLeadRateLimit(db, ipBucket, IP_LIMIT, nowMs))) {
    return json({ error: "Please try again in a moment." }, 429);
  }

  const raw = await request.text();
  if (raw.length > 4000) {
    return json({ error: "That submission is too large." }, 400);
  }
  let parsed: Record<string, unknown>;
  try {
    const value = raw.trim() ? JSON.parse(raw) : {};
    if (!value || typeof value !== "object" || Array.isArray(value)) {
      return json({ error: "Invalid JSON request body." }, 400);
    }
    parsed = value as Record<string, unknown>;
  } catch {
    return json({ error: "Invalid JSON request body." }, 400);
  }

  const source = typeof parsed.source === "string" ? parsed.source.trim() : "";
  if (!LEAD_SOURCES.has(source)) {
    return json({ error: "Choose where this signup came from." }, 400);
  }
  const email =
    typeof parsed.email === "string" ? parsed.email.trim().toLowerCase() : "";
  if (!EMAIL_RE.test(email) || email.length > 254) {
    return json({ error: "Enter a valid email address." }, 400);
  }

  let name: string | null = null;
  if (typeof parsed.name === "string" && parsed.name.trim()) {
    name = parsed.name.trim();
    if (name.length > 80 || /[\u0000-\u001f]/.test(name)) {
      return json({ error: "Please enter a shorter name." }, 400);
    }
  }

  let platform: string | null = null;
  if (typeof parsed.platform === "string" && parsed.platform.trim()) {
    platform = parsed.platform.trim().toLowerCase();
    if (!LEAD_PLATFORMS.has(platform)) {
      return json({ error: "Choose a platform from the list." }, 400);
    }
  }

  const company =
    typeof parsed.company === "string" ? parsed.company.trim() : "";
  if (company) {
    return json({ ok: true, message: ackFor(source) }, 200);
  }

  const emailBucket = `email:${await sha256Hex(`lead-email:${email}`)}`;
  if (!(await consumeLeadRateLimit(db, emailBucket, EMAIL_LIMIT, nowMs))) {
    return json({ error: "Please try again in a moment." }, 429);
  }

  const nowIso = new Date(nowMs).toISOString();
  await db
    .prepare(
      `INSERT INTO leads (id, email, name, source, platform, created_at, updated_at)
       VALUES (?, ?, ?, ?, ?, ?, ?)
       ON CONFLICT(email, source) DO UPDATE SET
         name = COALESCE(excluded.name, leads.name),
         platform = COALESCE(excluded.platform, leads.platform),
         updated_at = excluded.updated_at`
    )
    .bind(
      `lead_${crypto.randomUUID()}`,
      email,
      name,
      source,
      platform,
      nowIso,
      nowIso
    )
    .run();

  if (source === "mobile-download" && env.EMAIL) {
    const message = downloadEmail(originOf(env));
    try {
      await env.EMAIL.send({
        from: {
          email: env.HOLLOW_EMAIL_FROM?.trim() || "access@hollowbrowser.com",
          name: "Hollow Browser",
        },
        replyTo: {
          email:
            env.HOLLOW_EMAIL_REPLY_TO?.trim() || "support@hollowbrowser.com",
          name: "Hollow Support",
        },
        to: email,
        subject: message.subject,
        html: message.html,
        text: message.text,
      });
    } catch (err) {
      console.error(
        "Failed to send Mac download link:",
        err instanceof Error ? err.message : "unknown error"
      );
    }
  }

  return json({ ok: true, message: ackFor(source) }, 200);
}
