import { COOKIE_NAME, UNAUTHED_ERR_MSG } from "../shared/const";

export interface AssetsBinding {
  fetch(input: Request | URL | string, init?: RequestInit): Promise<Response>;
}

export interface R2RangeLike {
  offset?: number;
  length?: number;
  suffix?: number;
}

export interface R2ObjectLike {
  key: string;
  size: number;
  httpEtag: string;
  range?: R2RangeLike;
  writeHttpMetadata(headers: Headers): void;
}

export interface R2ObjectBodyLike extends R2ObjectLike {
  body: ReadableStream<Uint8Array>;
}

export interface R2BucketBinding {
  head(key: string): Promise<R2ObjectLike | null>;
  get(
    key: string,
    options?: { onlyIf?: Headers; range?: Headers | R2RangeLike }
  ): Promise<R2ObjectLike | R2ObjectBodyLike | null>;
}

export interface WorkerExecutionContext {
  waitUntil(promise: Promise<unknown>): void;
}

export interface Env {
  ASSETS?: AssetsBinding;
  SITE_ASSETS?: R2BucketBinding;
  DOWNLOADS?: R2BucketBinding;
  MANUS_PROJECT_ID?: string;
  MANUS_OAUTH_PORTAL_URL?: string;
  MANUS_API_URL?: string;
  MANUS_API_BROWSER_KEY?: string;
  HOLLOW_LICENSE_SIGNING_SECRET?: string;
}

interface CfPropertiesLike {
  country?: string;
  city?: string;
  asn?: number;
  asOrganization?: string;
  tlsVersion?: string;
  tlsCipher?: string;
  httpProtocol?: string;
  clientTcpRtt?: number;
  botManagement?: {
    ja4?: string;
    ja3Hash?: string;
  };
}

function buildEchoResponse(request: Request): Record<string, unknown> {
  const cf = ((request as Request & { cf?: CfPropertiesLike }).cf ?? {});
  const ip =
    request.headers.get("cf-connecting-ip") ??
    request.headers.get("x-forwarded-for")?.split(",")[0]?.trim() ??
    "0.0.0.0";
  const asnLabel =
    typeof cf.asn === "number"
      ? cf.asOrganization
        ? `AS${cf.asn} ${cf.asOrganization}`
        : `AS${cf.asn}`
      : null;
  return {
    status: "success",
    ip,
    country_code: cf.country ?? null,
    city: cf.city ?? null,
    asn: typeof cf.asn === "number" ? cf.asn : null,
    as: asnLabel,
    tls_version: cf.tlsVersion ?? null,
    tls_cipher: cf.tlsCipher ?? null,
    http_protocol: cf.httpProtocol ?? null,
    client_tcp_rtt_ms: typeof cf.clientTcpRtt === "number" ? cf.clientTcpRtt : null,
    ja4: cf.botManagement?.ja4 ?? null,
    ja3_hash: cf.botManagement?.ja3Hash ?? null,
    headers: {
      user_agent: request.headers.get("user-agent"),
      accept_language: request.headers.get("accept-language"),
      sec_ch_ua: request.headers.get("sec-ch-ua"),
      sec_ch_ua_platform: request.headers.get("sec-ch-ua-platform"),
    },
  };
}

async function verifySignedLicenseToken(
  rawKey: string,
  secret: string
): Promise<{ valid: boolean; status: string; expiresAt: string | null }> {
  const trimmed = rawKey.trim();
  if (!trimmed.startsWith("hlw_lic_")) {
    return { valid: false, status: "invalid", expiresAt: null };
  }
  const rest = trimmed.slice("hlw_lic_".length);
  const dotIdx = rest.indexOf(".");
  if (dotIdx <= 0) {
    return { valid: false, status: "invalid", expiresAt: null };
  }
  const payloadB64 = rest.slice(0, dotIdx);
  const sigHex = rest.slice(dotIdx + 1).toLowerCase();
  const enc = new TextEncoder();
  const key = await crypto.subtle.importKey(
    "raw",
    enc.encode(secret),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"]
  );
  const macBuf = await crypto.subtle.sign("HMAC", key, enc.encode(payloadB64));
  const expectedHex = Array.from(new Uint8Array(macBuf))
    .map(b => b.toString(16).padStart(2, "0"))
    .join("");
  if (sigHex.length !== expectedHex.length) {
    return { valid: false, status: "invalid", expiresAt: null };
  }
  let diff = 0;
  for (let i = 0; i < expectedHex.length; i++) {
    diff |= sigHex.charCodeAt(i) ^ expectedHex.charCodeAt(i);
  }
  if (diff !== 0) {
    return { valid: false, status: "invalid", expiresAt: null };
  }
  try {
    const normalizedB64 = payloadB64.replace(/-/g, "+").replace(/_/g, "/");
    const jsonStr = atob(normalizedB64);
    const parsed = JSON.parse(jsonStr) as { exp?: number; status?: string };
    const expiresAt = typeof parsed.exp === "number" ? new Date(parsed.exp * 1000).toISOString() : null;
    const expired = typeof parsed.exp === "number" && parsed.exp * 1000 <= Date.now();
    const status = expired ? "canceled" : (parsed.status ?? "active");
    return {
      valid: !expired && (status === "active" || status === "trialing"),
      status,
      expiresAt,
    };
  } catch {
    return { valid: false, status: "invalid", expiresAt: null };
  }
}

const SALES_RELEASE_READY = false;

// Only builds that run on the stated platform are served. The Windows client
// has no Hollow service yet, so its archive is deliberately not routed (404).
// Re-add "/downloads/Hollow-Windows-x64.zip" once a working Windows build exists.
const DOWNLOAD_TARGETS: Record<string, string> = {
  "/downloads/Hollow-macOS.zip": "Hollow-macOS.zip",
  "/downloads/mac": "Hollow-macOS.zip",
};

// Download paths that used to be published and must now answer 404 instead of
// falling through to the single-page app.
const RETIRED_DOWNLOADS = new Set(["/downloads/Hollow-Windows-x64.zip", "/downloads/windows"]);

const ASSET_CONTENT_TYPES: Record<string, string> = {
  ".html": "text/html; charset=utf-8",
  ".js": "application/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".webp": "image/webp",
  ".mp4": "video/mp4",
  ".webm": "video/webm",
  ".svg": "image/svg+xml",
  ".ico": "image/x-icon",
  ".txt": "text/plain; charset=utf-8",
};

const KNOWN_SPA_PATHS = new Set(["/", "/orders", "/terms", "/privacy"]);

const CSP_POLICY = [
  "default-src 'self'",
  "script-src 'self' 'unsafe-inline' https://static.cloudflareinsights.com",
  "style-src 'self' 'unsafe-inline' https://fonts.googleapis.com",
  "font-src 'self' https://fonts.gstatic.com data:",
  "img-src 'self' data: blob:",
  "connect-src 'self' https://cloudflareinsights.com",
  "frame-ancestors 'none'",
  "base-uri 'self'",
  "object-src 'none'",
].join("; ");

/** Only safe public client config keys reach the browser. */
function publicConfigScript(env: Env): string {
  const payload = {
    projectId: env.MANUS_PROJECT_ID ?? "",
    oauthPortalUrl: env.MANUS_OAUTH_PORTAL_URL ?? "",
    apiUrl: env.MANUS_API_URL ?? "",
    apiBrowserKey: env.MANUS_API_BROWSER_KEY ?? "",
  };
  return `window.__MANUS_CONFIG__=${JSON.stringify(payload).replaceAll("<", "\\u003c")};`;
}

function applySecurityHeaders(
  response: Response,
  extraHeaders?: Record<string, string>,
  overrideStatus?: number
): Response {
  const headers = new Headers(response.headers);
  headers.set("X-Content-Type-Options", "nosniff");
  headers.set("Referrer-Policy", "strict-origin-when-cross-origin");
  headers.set("X-Frame-Options", "DENY");
  headers.set("Strict-Transport-Security", "max-age=31536000; includeSubDomains");
  if (!headers.has("Content-Security-Policy")) {
    headers.set("Content-Security-Policy", CSP_POLICY);
  }
  if (extraHeaders) {
    for (const [key, value] of Object.entries(extraHeaders)) {
      headers.set(key, value);
    }
  }
  return new Response(response.body, {
    status: overrideStatus ?? response.status,
    statusText: overrideStatus === 404 ? "Not Found" : response.statusText,
    headers,
  });
}

function guessContentType(key: string): string {
  const dot = key.lastIndexOf(".");
  if (dot === -1) return "application/octet-stream";
  return ASSET_CONTENT_TYPES[key.slice(dot).toLowerCase()] ?? "application/octet-stream";
}

function isKnownSpaRoute(pathname: string): boolean {
  const normalized = pathname.length > 1 ? pathname.replace(/\/+$/, "") : pathname;
  return KNOWN_SPA_PATHS.has(normalized);
}

// ---------------------------------------------------------------------------
// Lightweight native tRPC wire-compatible edge handler (zero zod/trpc bloat)
// ---------------------------------------------------------------------------

interface TrpcSingleOutcome {
  httpStatus: number;
  payload: unknown;
}

function trpcOk(data: unknown): TrpcSingleOutcome {
  return { httpStatus: 200, payload: { result: { data: { json: data } } } };
}

function trpcErr(
  httpStatus: number,
  code: string,
  jsonRpcCode: number,
  message: string,
  path: string
): TrpcSingleOutcome {
  return {
    httpStatus,
    payload: {
      error: {
        json: {
          message,
          code: jsonRpcCode,
          data: { code, httpStatus, path },
        },
      },
    },
  };
}

function unwrapSuperjson(raw: unknown): unknown {
  if (raw && typeof raw === "object" && "json" in (raw as Record<string, unknown>)) {
    return (raw as Record<string, unknown>).json;
  }
  return raw;
}

async function handleTrpc(request: Request, url: URL): Promise<Response> {
  const procPath = url.pathname.replace(/^\/api\/trpc\/?/, "");
  const isBatch = url.searchParams.get("batch") === "1";
  const procedures = procPath ? procPath.split(",") : [];
  if (procedures.length === 0) {
    return applySecurityHeaders(
      new Response(JSON.stringify(trpcErr(404, "NOT_FOUND", -32004, "Missing procedure", "").payload), {
        status: 404,
        headers: { "Content-Type": "application/json; charset=utf-8", "Cache-Control": "no-store" },
      })
    );
  }

  let parsedInput: unknown = undefined;
  try {
    if (request.method === "GET") {
      const rawInput = url.searchParams.get("input");
      if (rawInput) parsedInput = JSON.parse(rawInput);
    } else if (request.method === "POST") {
      const text = await request.text();
      if (text.trim().length > 0) parsedInput = JSON.parse(text);
    } else {
      return applySecurityHeaders(
        new Response("Method Not Allowed", { status: 405, headers: { Allow: "GET, POST" } })
      );
    }
  } catch {
    const err = trpcErr(400, "BAD_REQUEST", -32600, "Invalid JSON input", procPath);
    return applySecurityHeaders(
      new Response(JSON.stringify(isBatch ? [err.payload] : err.payload), {
        status: 400,
        headers: { "Content-Type": "application/json; charset=utf-8", "Cache-Control": "no-store" },
      })
    );
  }

  const resHeaders = new Headers({
    "Content-Type": "application/json; charset=utf-8",
    "Cache-Control": "no-store",
  });
  const isHttps = url.protocol === "https:";
  const outcomes: TrpcSingleOutcome[] = [];

  for (let i = 0; i < procedures.length; i++) {
    const proc = procedures[i];
    const itemRaw =
      isBatch && parsedInput && typeof parsedInput === "object"
        ? (parsedInput as Record<string, unknown>)[String(i)]
        : parsedInput;
    const input = unwrapSuperjson(itemRaw);

    if (proc === "system.health") {
      if (request.method !== "GET") {
        outcomes.push(trpcErr(405, "METHOD_NOT_SUPPORTED", -32005, "Use GET for query", proc));
      } else {
        const ts =
          input && typeof input === "object"
            ? (input as Record<string, unknown>).timestamp
            : undefined;
        if (typeof ts !== "number" || !Number.isFinite(ts) || ts < 0) {
          outcomes.push(
            trpcErr(400, "BAD_REQUEST", -32600, "timestamp must be a non-negative number", proc)
          );
        } else {
          outcomes.push(trpcOk({ ok: true }));
        }
      }
    } else if (proc === "auth.me") {
      outcomes.push(trpcOk(null));
    } else if (proc === "auth.logout") {
      if (request.method !== "POST") {
        outcomes.push(trpcErr(405, "METHOD_NOT_SUPPORTED", -32005, "Use POST for mutation", proc));
      } else {
        const attrs = [
          `${COOKIE_NAME}=`,
          "Path=/",
          "Max-Age=0",
          "HttpOnly",
          "SameSite=Lax",
          ...(isHttps ? ["Secure"] : []),
        ];
        resHeaders.append("Set-Cookie", attrs.join("; "));
        outcomes.push(trpcOk({ success: true }));
      }
    } else if (proc === "purchase.availability") {
      outcomes.push(trpcOk({ available: SALES_RELEASE_READY }));
    } else if (proc === "purchase.history") {
      outcomes.push(trpcErr(401, "UNAUTHORIZED", -32001, UNAUTHED_ERR_MSG, proc));
    } else {
      outcomes.push(trpcErr(404, "NOT_FOUND", -32004, `No procedure found on path "${proc}"`, proc));
    }
  }

  const allSameStatus = outcomes.every(o => o.httpStatus === outcomes[0].httpStatus);
  const status = allSameStatus ? outcomes[0].httpStatus : 207;
  const body = isBatch ? outcomes.map(o => o.payload) : outcomes[0].payload;
  return applySecurityHeaders(new Response(JSON.stringify(body), { status, headers: resHeaders }));
}

// ---------------------------------------------------------------------------
// Static asset fallback from R2 (SITE_ASSETS)
// ---------------------------------------------------------------------------

async function serveSiteAssetFromR2(request: Request, bucket: R2BucketBinding): Promise<Response> {
  if (request.method !== "GET" && request.method !== "HEAD") {
    return new Response("Method Not Allowed", {
      status: 405,
      headers: { Allow: "GET, HEAD" },
    });
  }

  const url = new URL(request.url);
  let decodedPath: string;
  try {
    decodedPath = decodeURIComponent(url.pathname);
  } catch {
    return new Response("Bad Request", { status: 400 });
  }
  if (
    decodedPath.includes("\0") ||
    decodedPath.includes("\\") ||
    decodedPath.split("/").some(seg => seg === "..")
  ) {
    return new Response("Bad Request", { status: 400 });
  }

  const cleanPath = decodedPath.replace(/^\/+/, "");
  const hasFileExtension = /\.[a-z0-9]+$/i.test(cleanPath);

  const candidateKeys: string[] = [];
  if (!cleanPath) {
    candidateKeys.push("index.html");
  } else {
    candidateKeys.push(cleanPath);
    if (!hasFileExtension) {
      candidateKeys.push(`${cleanPath.replace(/\/+$/, "")}/index.html`);
      candidateKeys.push("index.html");
    }
  }

  for (const key of candidateKeys) {
    const rangeHeader = request.method === "GET" ? request.headers.get("range") : null;
    if (rangeHeader) {
      const meta = await bucket.head(key);
      if (!meta) continue;
      const parsed = parseSingleByteRange(rangeHeader, meta.size);
      if (parsed.kind === "unsatisfiable") {
        return new Response("Range Not Satisfiable", {
          status: 416,
          headers: {
            "Content-Range": `bytes */${meta.size}`,
            "Accept-Ranges": "bytes",
          },
        });
      }
      if (parsed.kind === "valid") {
        const ranged = await bucket.get(key, {
          range: new Headers({ range: `bytes=${parsed.range.start}-${parsed.range.end}` }),
        });
        if (!ranged || !("body" in ranged)) continue;
        const headers = new Headers();
        ranged.writeHttpMetadata(headers);
        if (!headers.has("Content-Type")) {
          headers.set("Content-Type", guessContentType(key));
        }
        headers.set("ETag", ranged.httpEtag);
        headers.set("Accept-Ranges", "bytes");
        headers.set("Content-Range", `bytes ${parsed.range.start}-${parsed.range.end}/${ranged.size}`);
        headers.set("Content-Length", String(parsed.range.length));
        headers.set("Cache-Control", "public, max-age=300");
        return new Response((ranged as R2ObjectBodyLike).body, { status: 206, headers });
      }
    }

    const object =
      request.method === "HEAD" ? await bucket.head(key) : await bucket.get(key);
    if (!object) continue;

    const headers = new Headers();
    object.writeHttpMetadata(headers);
    if (!headers.has("Content-Type")) {
      headers.set("Content-Type", guessContentType(key));
    }
    headers.set("ETag", object.httpEtag);
    headers.set("Accept-Ranges", "bytes");
    headers.set("Content-Length", String(object.size));
    if (key.startsWith("assets/")) {
      headers.set("Cache-Control", "public, max-age=31536000, immutable");
    } else if (key === "index.html") {
      headers.set("Cache-Control", "no-cache");
    } else {
      headers.set("Cache-Control", "public, max-age=300");
    }

    const isSpaNotFound = key === "index.html" && !isKnownSpaRoute(decodedPath);
    const status = isSpaNotFound ? 404 : 200;
    if (isSpaNotFound) {
      headers.set("X-Robots-Tag", "noindex, nofollow");
    }

    if (request.method === "HEAD") {
      return new Response(null, { status, headers });
    }
    const body = "body" in object ? (object as R2ObjectBodyLike).body : null;
    return new Response(body, { status, headers });
  }

  return new Response("Not Found", {
    status: 404,
    headers: { "Content-Type": "text/plain; charset=utf-8" },
  });
}

// ---------------------------------------------------------------------------
// R2 Binary Downloads with full HTTP Range (offset/length + suffix + 416)
// ---------------------------------------------------------------------------

interface ParsedByteRange {
  start: number;
  end: number;
  length: number;
}

function parseSingleByteRange(
  header: string,
  totalSize: number
): { kind: "valid"; range: ParsedByteRange } | { kind: "unsatisfiable" } | { kind: "ignore" } {
  const trimmed = header.trim();
  if (!trimmed.toLowerCase().startsWith("bytes=")) return { kind: "ignore" };
  const spec = trimmed.slice(6).trim();
  if (!spec || spec.includes(",")) return { kind: "ignore" };
  const dash = spec.indexOf("-");
  if (dash === -1) return { kind: "ignore" };
  const startStr = spec.slice(0, dash).trim();
  const endStr = spec.slice(dash + 1).trim();

  if (totalSize <= 0) return { kind: "unsatisfiable" };

  if (startStr === "") {
    if (!/^\d+$/.test(endStr)) return { kind: "ignore" };
    const suffix = Number(endStr);
    if (suffix <= 0) return { kind: "unsatisfiable" };
    const len = Math.min(suffix, totalSize);
    const start = totalSize - len;
    return { kind: "valid", range: { start, end: totalSize - 1, length: len } };
  }

  if (!/^\d+$/.test(startStr)) return { kind: "ignore" };
  const start = Number(startStr);
  if (start >= totalSize) return { kind: "unsatisfiable" };

  if (endStr === "") {
    return {
      kind: "valid",
      range: { start, end: totalSize - 1, length: totalSize - start },
    };
  }

  if (!/^\d+$/.test(endStr)) return { kind: "ignore" };
  const end = Math.min(Number(endStr), totalSize - 1);
  if (end < start) return { kind: "unsatisfiable" };
  return { kind: "valid", range: { start, end, length: end - start + 1 } };
}

async function handleDownload(request: Request, env: Env, objectKey: string): Promise<Response> {
  if (request.method !== "GET" && request.method !== "HEAD") {
    return applySecurityHeaders(
      new Response("Method Not Allowed", {
        status: 405,
        headers: { Allow: "GET, HEAD" },
      })
    );
  }

  if (!env.DOWNLOADS) {
    return applySecurityHeaders(
      new Response("Downloads storage not configured.", {
        status: 503,
        headers: { "Content-Type": "text/plain; charset=utf-8" },
      })
    );
  }

  if (request.method === "HEAD") {
    const object = await env.DOWNLOADS.head(objectKey);
    if (!object) {
      return applySecurityHeaders(new Response("Download not found.", { status: 404 }));
    }
    const headers = new Headers();
    object.writeHttpMetadata(headers);
    if (!headers.has("Content-Type")) headers.set("Content-Type", "application/zip");
    if (!headers.has("Content-Disposition")) {
      headers.set("Content-Disposition", `attachment; filename="${objectKey}"`);
    }
    headers.set("ETag", object.httpEtag);
    headers.set("Accept-Ranges", "bytes");
    headers.set("Content-Length", String(object.size));
    headers.set("Cache-Control", "public, max-age=300");
    return applySecurityHeaders(new Response(null, { status: 200, headers }));
  }

  const rangeHeader = request.headers.get("range");
  let explicitRange: ParsedByteRange | undefined;
  if (rangeHeader) {
    const meta = await env.DOWNLOADS.head(objectKey);
    if (!meta) {
      return applySecurityHeaders(new Response("Download not found.", { status: 404 }));
    }
    const parsed = parseSingleByteRange(rangeHeader, meta.size);
    if (parsed.kind === "unsatisfiable") {
      return applySecurityHeaders(
        new Response("Range Not Satisfiable", {
          status: 416,
          headers: {
            "Content-Range": `bytes */${meta.size}`,
            "Accept-Ranges": "bytes",
          },
        })
      );
    }
    if (parsed.kind === "valid") {
      explicitRange = parsed.range;
    }
  }

  const object = await env.DOWNLOADS.get(objectKey, {
    onlyIf: request.headers,
    range: explicitRange
      ? new Headers({ range: `bytes=${explicitRange.start}-${explicitRange.end}` })
      : undefined,
  });
  if (!object) {
    return applySecurityHeaders(new Response("Download not found.", { status: 404 }));
  }

  const headers = new Headers();
  object.writeHttpMetadata(headers);
  if (!headers.has("Content-Type")) headers.set("Content-Type", "application/zip");
  if (!headers.has("Content-Disposition")) {
    headers.set("Content-Disposition", `attachment; filename="${objectKey}"`);
  }
  headers.set("ETag", object.httpEtag);
  headers.set("Accept-Ranges", "bytes");
  headers.set("Cache-Control", "public, max-age=300");

  const hasBody = "body" in object && object.body !== undefined;
  if (!hasBody) {
    return applySecurityHeaders(new Response(undefined, { status: 412, headers }));
  }

  let status = 200;
  if (explicitRange) {
    const r = object.range;
    let start = explicitRange.start;
    let len = explicitRange.length;
    if (r) {
      if (typeof r.suffix === "number") {
        len = Math.min(r.suffix, object.size);
        start = Math.max(0, object.size - len);
      } else if (typeof r.offset === "number") {
        start = r.offset;
        len = typeof r.length === "number" ? r.length : Math.max(0, object.size - start);
      }
    }
    headers.set("Content-Range", `bytes ${start}-${start + len - 1}/${object.size}`);
    headers.set("Content-Length", String(len));
    status = 206;
  } else {
    headers.set("Content-Length", String(object.size));
  }

  return applySecurityHeaders(
    new Response((object as R2ObjectBodyLike).body, { status, headers })
  );
}

export default {
  async fetch(
    request: Request,
    env: Env,
    _ctx: WorkerExecutionContext
  ): Promise<Response> {
    try {
      const url = new URL(request.url);

      if (url.pathname === "/google0c977c446dda27b3.html") {
        const body = "google-site-verification: google0c977c446dda27b3.html";
        return applySecurityHeaders(
          new Response(request.method === "HEAD" ? null : body, {
            status: 200,
            headers: {
              "Content-Type": "text/html; charset=utf-8",
              "Cache-Control": "public, max-age=300",
            },
          })
        );
      }

      if (url.pathname === "/api/health") {
        return applySecurityHeaders(
          new Response(
            JSON.stringify({ status: "ok", runtime: "cloudflare-workers" }),
            {
              status: 200,
              headers: {
                "Content-Type": "application/json; charset=utf-8",
                "Cache-Control": "no-store",
              },
            }
          )
        );
      }

      if (url.pathname === "/api/echo") {
        return applySecurityHeaders(
          new Response(JSON.stringify(buildEchoResponse(request)), {
            status: 200,
            headers: {
              "Content-Type": "application/json; charset=utf-8",
              "Cache-Control": "no-store",
            },
          })
        );
      }

      if (url.pathname === "/api/releases/latest") {
        return applySecurityHeaders(
          new Response(
            JSON.stringify({
              version: "0.1.0",
              channel: "preview",
              macosDownloadUrl: "/downloads/Hollow-macOS.zip",
              publishedAt: "2026-11-27T00:00:00Z",
              notes:
                "10-Gate Coherence Audit, Multi-Stage Proxy Probe, Stage-0 IP-Class Veto, Cookie Jar Grader & 70 MCP Tools",
            }),
            {
              status: 200,
              headers: {
                "Content-Type": "application/json; charset=utf-8",
                "Cache-Control": "public, max-age=300",
              },
            }
          )
        );
      }

      if (url.pathname === "/api/license/verify") {
        if (request.method !== "POST") {
          return applySecurityHeaders(
            new Response(JSON.stringify({ error: "Method Not Allowed" }), {
              status: 405,
              headers: {
                "Content-Type": "application/json; charset=utf-8",
                Allow: "POST",
              },
            })
          );
        }
        let licenseKey = "";
        try {
          const parsed = (await request.json()) as { licenseKey?: unknown };
          if (typeof parsed.licenseKey === "string") licenseKey = parsed.licenseKey;
        } catch {
          return applySecurityHeaders(
            new Response(JSON.stringify({ valid: false, status: "invalid", expiresAt: null }), {
              status: 400,
              headers: { "Content-Type": "application/json; charset=utf-8", "Cache-Control": "no-store" },
            })
          );
        }
        if (!env.HOLLOW_LICENSE_SIGNING_SECRET) {
          return applySecurityHeaders(
            new Response(
              JSON.stringify({
                valid: false,
                status: SALES_RELEASE_READY ? "unavailable" : "preview_unlocked",
                expiresAt: null,
              }),
              {
                status: 200,
                headers: { "Content-Type": "application/json; charset=utf-8", "Cache-Control": "no-store" },
              }
            )
          );
        }
        const verdict = await verifySignedLicenseToken(licenseKey, env.HOLLOW_LICENSE_SIGNING_SECRET);
        return applySecurityHeaders(
          new Response(JSON.stringify(verdict), {
            status: 200,
            headers: { "Content-Type": "application/json; charset=utf-8", "Cache-Control": "no-store" },
          })
        );
      }

      if (RETIRED_DOWNLOADS.has(url.pathname)) {
        return applySecurityHeaders(
          new Response("This download isn't available yet. Windows is coming later.", {
            status: 404,
            headers: { "Content-Type": "text/plain; charset=utf-8", "X-Robots-Tag": "noindex" },
          })
        );
      }

      const downloadKey = DOWNLOAD_TARGETS[url.pathname];
      if (downloadKey) {
        return await handleDownload(request, env, downloadKey);
      }

      if (url.pathname === "/api/platform/config.js") {
        return applySecurityHeaders(
          new Response(publicConfigScript(env), {
            status: 200,
            headers: {
              "Content-Type": "application/javascript; charset=utf-8",
              "Cache-Control": "no-store",
            },
          })
        );
      }

      if (url.pathname === "/api/stripe/webhook") {
        return applySecurityHeaders(
          new Response("Webhook not configured.", {
            status: 503,
            headers: { "Content-Type": "text/plain; charset=utf-8" },
          })
        );
      }

      if (url.pathname.startsWith("/api/trpc")) {
        return await handleTrpc(request, url);
      }

      const assetResponse = env.ASSETS
        ? await env.ASSETS.fetch(request)
        : env.SITE_ASSETS
          ? await serveSiteAssetFromR2(request, env.SITE_ASSETS)
          : new Response("Assets binding not configured.", { status: 503 });

      if (url.pathname === "/orders" || url.pathname.startsWith("/orders/")) {
        return applySecurityHeaders(assetResponse, {
          "X-Robots-Tag": "noindex, nofollow",
        });
      }

      const hasFileExtension = /\.[a-z0-9]+$/i.test(url.pathname);
      if (
        env.ASSETS &&
        !hasFileExtension &&
        !isKnownSpaRoute(url.pathname) &&
        assetResponse.status === 200
      ) {
        return applySecurityHeaders(
          assetResponse,
          { "X-Robots-Tag": "noindex, nofollow" },
          404
        );
      }

      return applySecurityHeaders(assetResponse);
    } catch (error) {
      console.error(
        "Worker request failed:",
        error instanceof Error ? error.message : "unknown error"
      );
      return new Response(JSON.stringify({ error: "Internal server error" }), {
        status: 500,
        headers: {
          "Content-Type": "application/json; charset=utf-8",
          "X-Content-Type-Options": "nosniff",
        },
      });
    }
  },
};
