import { COOKIE_NAME, UNAUTHED_ERR_MSG } from "../shared/const";
import {
  type BillingEnv,
  type D1DatabaseBinding,
  handleBillingConfig,
  handleCheckoutStatus,
  handleCreateCheckout,
  handleCreatePortal,
  handleRequestPortalLink,
  handleResendKeyEmail,
  handleStripeWebhook,
  handleTrialStart,
  handleVerifyLicense,
  isBillingConfigured,
} from "./billing";
import { handleCreateLead } from "./leads";
import {
  CANONICAL_HOST,
  CANONICAL_ORIGIN,
  WELL_KNOWN_STATIC_PATHS,
  applyRouteHtml,
  ensureFacebookTags,
  ensureGoogleTag,
  isDocumentPath,
  isKnownHtmlRoute,
  isMacAlias,
  looksLikeHtmlDocument,
  normalizePathname,
  robotsTxt,
  routeSeo,
  sitemapXml,
} from "../shared/seo";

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

export type { D1DatabaseBinding } from "./billing";

export interface Env extends BillingEnv {
  ASSETS?: AssetsBinding;
  SITE_ASSETS?: R2BucketBinding;
  DOWNLOADS?: R2BucketBinding;
  MANUS_PROJECT_ID?: string;
  MANUS_OAUTH_PORTAL_URL?: string;
  MANUS_API_URL?: string;
  MANUS_API_BROWSER_KEY?: string;
}

// Only builds that run on the stated platform are served. The Windows client
// has no Hollow service yet, so its archive is deliberately not routed (404).
// Re-add "/downloads/Hollow-Windows-x64.zip" once a working Windows build exists.
const DOWNLOAD_TARGETS: Record<string, string> = {
  "/downloads/Hollow-macOS.dmg": "Hollow-macOS.dmg",
  "/downloads/Hollow-macOS.zip": "Hollow-macOS.zip",
  "/downloads/mac": "Hollow-macOS.dmg",
};

// Download paths that used to be published and must now answer 404 instead of
// falling through to the single-page app.
const RETIRED_DOWNLOADS = new Set([
  "/downloads/Hollow-Windows-x64.zip",
  "/downloads/windows",
]);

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
  ".xml": "application/xml; charset=utf-8",
  ".woff2": "font/woff2",
  ".vtt": "text/vtt; charset=utf-8",
  ".webmanifest": "application/manifest+json",
};

export const CSP_POLICY = [
  "default-src 'self'",
  // Keep 'unsafe-inline': adding a script hash would make supporting
  // browsers ignore 'unsafe-inline' (CSP3), which would break other
  // inline scripts already allowed by this policy. Do not add 'unsafe-eval'.
  // Google hosts cover container GTM-KDWF33G2, gtag.js for AW-18594227848,
  // and the download conversion beacon (googleadservices, google.com/pagead,
  // googleads.g.doubleclick.net).
  "script-src 'self' 'unsafe-inline' https://static.cloudflareinsights.com https://connect.facebook.net https://www.googletagmanager.com https://www.google-analytics.com https://*.google-analytics.com https://*.analytics.google.com https://www.googleadservices.com https://googleads.g.doubleclick.net https://pagead2.googlesyndication.com https://www.google.com",
  "style-src 'self' 'unsafe-inline'",
  "font-src 'self' data:",
  "img-src 'self' data: blob: https://www.facebook.com https://connect.facebook.net https://www.googletagmanager.com https://www.google-analytics.com https://*.google-analytics.com https://*.analytics.google.com https://www.googleadservices.com https://googleads.g.doubleclick.net https://*.g.doubleclick.net https://pagead2.googlesyndication.com https://www.google.com https://www.google.com.au https://www.google.co.uk https://www.google.ca https://www.google.de https://www.google.fr https://www.google.nl https://www.google.es https://www.google.it https://www.google.ie https://www.google.se https://www.google.ch https://www.google.pl https://www.google.be https://www.google.at https://www.google.co.nz https://www.google.co.jp https://www.google.com.sg https://www.google.co.in https://www.google.com.br https://www.google.com.mx",
  "connect-src 'self' https://cloudflareinsights.com https://www.facebook.com https://connect.facebook.net https://www.googletagmanager.com https://www.google-analytics.com https://*.google-analytics.com https://analytics.google.com https://*.analytics.google.com https://www.googleadservices.com https://googleads.g.doubleclick.net https://*.g.doubleclick.net https://pagead2.googlesyndication.com https://ad.doubleclick.net https://www.google.com",
  "frame-src https://www.googletagmanager.com",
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
  headers.set(
    "Strict-Transport-Security",
    "max-age=31536000; includeSubDomains"
  );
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
  return (
    ASSET_CONTENT_TYPES[key.slice(dot).toLowerCase()] ??
    "application/octet-stream"
  );
}

function isKnownSpaRoute(pathname: string): boolean {
  return isKnownHtmlRoute(pathname);
}

const NOT_FOUND_HTML = ensureGoogleTag(
  ensureFacebookTags(`<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>Page not found — Hollow</title>
  <meta name="robots" content="noindex, nofollow" />
</head>
<body>
  <main>
    <h1>Page not found.</h1>
    <p>The page you are looking for doesn&rsquo;t exist.</p>
    <p><a href="/">Back to Hollow</a></p>
  </main>
</body>
</html>
`)
);

function notFoundDocument(): Response {
  return new Response(NOT_FOUND_HTML, {
    status: 404,
    headers: {
      "Content-Type": "text/html; charset=utf-8",
      "Cache-Control": "no-store",
    },
  });
}

function isHtmlResponse(response: Response): boolean {
  const type = (response.headers.get("content-type") ?? "").toLowerCase();
  return type.includes("text/html") || type.includes("application/xhtml+xml");
}

function originalScheme(request: Request, url: URL): "http" | "https" {
  const visitor = request.headers.get("CF-Visitor");
  if (visitor) {
    try {
      const parsed = JSON.parse(visitor) as { scheme?: unknown };
      if (parsed.scheme === "http" || parsed.scheme === "https")
        return parsed.scheme;
    } catch {
      // Ignore malformed edge metadata and fall through.
    }
  }
  const forwarded = request.headers
    .get("X-Forwarded-Proto")
    ?.split(",")[0]
    ?.trim()
    .toLowerCase();
  if (forwarded === "http" || forwarded === "https") return forwarded;
  return url.protocol === "http:" ? "http" : "https";
}

function redirectTo(location: string): Response {
  return applySecurityHeaders(
    new Response(null, {
      status: 301,
      headers: {
        Location: location,
        "Cache-Control": "public, max-age=86400",
      },
    })
  );
}

/** 301 www, observed HTTP, and /mac|/macos onto https://hollowbrowser.com. */
function canonicalRedirect(request: Request, url: URL): Response | null {
  if (isMacAlias(url.pathname)) {
    return redirectTo(
      `${CANONICAL_ORIGIN}/antidetect-browser-for-mac${url.search}`
    );
  }
  const host = url.hostname.toLowerCase().replace(/\.+$/, "");
  if (host !== CANONICAL_HOST && host !== `www.${CANONICAL_HOST}`) return null;
  const scheme = originalScheme(request, url);
  if (scheme === "https" && host === CANONICAL_HOST) return null;
  return redirectTo(`${CANONICAL_ORIGIN}${url.pathname}${url.search}`);
}

function discoveryResponse(
  request: Request,
  body: string,
  contentType: string
): Response {
  if (request.method !== "GET" && request.method !== "HEAD") {
    return applySecurityHeaders(
      new Response("Method Not Allowed", {
        status: 405,
        headers: { Allow: "GET, HEAD" },
      })
    );
  }
  return applySecurityHeaders(
    new Response(request.method === "HEAD" ? null : body, {
      status: 200,
      headers: {
        "Content-Type": contentType,
        "Cache-Control": "public, max-age=3600",
      },
    })
  );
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
  if (
    raw &&
    typeof raw === "object" &&
    "json" in (raw as Record<string, unknown>)
  ) {
    return (raw as Record<string, unknown>).json;
  }
  return raw;
}

async function handleTrpc(
  request: Request,
  url: URL,
  env: Env
): Promise<Response> {
  const procPath = url.pathname.replace(/^\/api\/trpc\/?/, "");
  const isBatch = url.searchParams.get("batch") === "1";
  const procedures = procPath ? procPath.split(",") : [];
  if (procedures.length === 0) {
    return applySecurityHeaders(
      new Response(
        JSON.stringify(
          trpcErr(404, "NOT_FOUND", -32004, "Missing procedure", "").payload
        ),
        {
          status: 404,
          headers: {
            "Content-Type": "application/json; charset=utf-8",
            "Cache-Control": "no-store",
          },
        }
      )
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
        new Response("Method Not Allowed", {
          status: 405,
          headers: { Allow: "GET, POST" },
        })
      );
    }
  } catch {
    const err = trpcErr(
      400,
      "BAD_REQUEST",
      -32600,
      "Invalid JSON input",
      procPath
    );
    return applySecurityHeaders(
      new Response(JSON.stringify(isBatch ? [err.payload] : err.payload), {
        status: 400,
        headers: {
          "Content-Type": "application/json; charset=utf-8",
          "Cache-Control": "no-store",
        },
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
        outcomes.push(
          trpcErr(
            405,
            "METHOD_NOT_SUPPORTED",
            -32005,
            "Use GET for query",
            proc
          )
        );
      } else {
        const ts =
          input && typeof input === "object"
            ? (input as Record<string, unknown>).timestamp
            : undefined;
        if (typeof ts !== "number" || !Number.isFinite(ts) || ts < 0) {
          outcomes.push(
            trpcErr(
              400,
              "BAD_REQUEST",
              -32600,
              "timestamp must be a non-negative number",
              proc
            )
          );
        } else {
          outcomes.push(trpcOk({ ok: true }));
        }
      }
    } else if (proc === "auth.me") {
      outcomes.push(trpcOk(null));
    } else if (proc === "auth.logout") {
      if (request.method !== "POST") {
        outcomes.push(
          trpcErr(
            405,
            "METHOD_NOT_SUPPORTED",
            -32005,
            "Use POST for mutation",
            proc
          )
        );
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
      outcomes.push(trpcOk({ available: isBillingConfigured(env) }));
    } else if (proc === "purchase.history") {
      outcomes.push(
        trpcErr(401, "UNAUTHORIZED", -32001, UNAUTHED_ERR_MSG, proc)
      );
    } else {
      outcomes.push(
        trpcErr(
          404,
          "NOT_FOUND",
          -32004,
          `No procedure found on path "${proc}"`,
          proc
        )
      );
    }
  }

  const allSameStatus = outcomes.every(
    o => o.httpStatus === outcomes[0].httpStatus
  );
  const status = allSameStatus ? outcomes[0].httpStatus : 207;
  const body = isBatch ? outcomes.map(o => o.payload) : outcomes[0].payload;
  return applySecurityHeaders(
    new Response(JSON.stringify(body), { status, headers: resHeaders })
  );
}

// ---------------------------------------------------------------------------
// Static asset fallback from R2 (SITE_ASSETS)
// ---------------------------------------------------------------------------

async function serveSiteAssetFromR2(
  request: Request,
  bucket: R2BucketBinding
): Promise<Response> {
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
  const normalizedPath =
    decodedPath.length > 1 ? decodedPath.replace(/\/+$/, "") : decodedPath;
  const knownRoute = isKnownSpaRoute(normalizedPath);

  const candidateKeys: string[] = [];
  if (!cleanPath) {
    candidateKeys.push("index.html");
  } else {
    candidateKeys.push(cleanPath);
    if (!hasFileExtension) {
      const stem = cleanPath.replace(/\/+$/, "");
      candidateKeys.push(`${stem}.html`);
      candidateKeys.push(`${stem}/index.html`);
      // Unknown routes must not fall through to the homepage document.
      candidateKeys.push(knownRoute ? "index.html" : "404.html");
    }
  }

  for (const key of candidateKeys) {
    const rangeHeader =
      request.method === "GET" ? request.headers.get("range") : null;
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
          range: new Headers({
            range: `bytes=${parsed.range.start}-${parsed.range.end}`,
          }),
        });
        if (!ranged || !("body" in ranged)) continue;
        const headers = new Headers();
        ranged.writeHttpMetadata(headers);
        if (!headers.has("Content-Type")) {
          headers.set("Content-Type", guessContentType(key));
        }
        headers.set("ETag", ranged.httpEtag);
        headers.set("Accept-Ranges", "bytes");
        headers.set(
          "Content-Range",
          `bytes ${parsed.range.start}-${parsed.range.end}/${ranged.size}`
        );
        headers.set("Content-Length", String(parsed.range.length));
        headers.set("Cache-Control", "public, max-age=300");
        return new Response((ranged as R2ObjectBodyLike).body, {
          status: 206,
          headers,
        });
      }
    }

    const object =
      request.method === "HEAD"
        ? await bucket.head(key)
        : await bucket.get(key);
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

    const isNotFoundDocument = key === "404.html";
    const status = isNotFoundDocument ? 404 : 200;
    if (isNotFoundDocument) {
      headers.set("X-Robots-Tag", "noindex, nofollow");
      headers.set("Cache-Control", "no-store");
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
):
  | { kind: "valid"; range: ParsedByteRange }
  | { kind: "unsatisfiable" }
  | { kind: "ignore" } {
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

async function handleDownload(
  request: Request,
  env: Env,
  objectKey: string
): Promise<Response> {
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
      return applySecurityHeaders(
        new Response("Download not found.", { status: 404 })
      );
    }
    const headers = new Headers();
    object.writeHttpMetadata(headers);
    const defaultMime = objectKey.endsWith(".dmg")
      ? "application/x-apple-diskimage"
      : "application/zip";
    if (
      !headers.has("Content-Type") ||
      headers.get("Content-Type") === "application/octet-stream"
    ) {
      headers.set("Content-Type", defaultMime);
    }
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
      return applySecurityHeaders(
        new Response("Download not found.", { status: 404 })
      );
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
      ? new Headers({
          range: `bytes=${explicitRange.start}-${explicitRange.end}`,
        })
      : undefined,
  });
  if (!object) {
    return applySecurityHeaders(
      new Response("Download not found.", { status: 404 })
    );
  }

  const headers = new Headers();
  object.writeHttpMetadata(headers);
  const defaultMime = objectKey.endsWith(".dmg")
    ? "application/x-apple-diskimage"
    : "application/zip";
  if (!headers.has("Content-Type")) headers.set("Content-Type", defaultMime);
  if (!headers.has("Content-Disposition")) {
    headers.set("Content-Disposition", `attachment; filename="${objectKey}"`);
  }
  headers.set("ETag", object.httpEtag);
  headers.set("Accept-Ranges", "bytes");
  headers.set("Cache-Control", "public, max-age=300");

  const hasBody = "body" in object && object.body !== undefined;
  if (!hasBody) {
    return applySecurityHeaders(
      new Response(undefined, { status: 412, headers })
    );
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
        len =
          typeof r.length === "number"
            ? r.length
            : Math.max(0, object.size - start);
      }
    }
    headers.set(
      "Content-Range",
      `bytes ${start}-${start + len - 1}/${object.size}`
    );
    headers.set("Content-Length", String(len));
    status = 206;
  } else {
    headers.set("Content-Length", String(object.size));
  }

  return applySecurityHeaders(
    new Response((object as R2ObjectBodyLike).body, { status, headers })
  );
}

async function fetchFromAssets(
  env: Env,
  request: Request,
  pathname: string
): Promise<Response> {
  const url = new URL(request.url);
  url.pathname = pathname;
  url.search = "";
  const candidate = new Request(url, { method: "GET" });
  if (env.ASSETS) return env.ASSETS.fetch(candidate);
  if (env.SITE_ASSETS) return serveSiteAssetFromR2(candidate, env.SITE_ASSETS);
  return new Response("Assets binding not configured.", { status: 503 });
}

async function followAssetRedirects(
  env: Env,
  request: Request,
  response: Response,
  hops = 0
): Promise<Response> {
  if (hops >= 3) return response;
  if (response.status < 300 || response.status >= 400) return response;
  const location = response.headers.get("Location");
  if (!location) return response;
  const next = await fetchFromAssets(
    env,
    request,
    new URL(location, request.url).pathname
  );
  return followAssetRedirects(env, request, next, hops + 1);
}

async function loadDocumentShell(
  request: Request,
  env: Env,
  pathname: string,
  fallback: Response
): Promise<Response> {
  const normalized = normalizePathname(pathname);
  const candidates = [pathname];
  if (normalized !== "/") {
    candidates.push(`${normalized}/`, `${normalized}/index.html`);
  }
  candidates.push("/index.html", "/");
  const seen = new Set<string>();
  for (const candidate of candidates) {
    if (seen.has(candidate)) continue;
    seen.add(candidate);
    const response = await followAssetRedirects(
      env,
      request,
      await fetchFromAssets(env, request, candidate)
    );
    if (response.ok && isHtmlResponse(response)) return response;
  }
  return followAssetRedirects(env, request, fallback);
}

async function respondWithDocument(
  request: Request,
  env: Env,
  assetResponse: Response,
  pathname: string
): Promise<Response> {
  const meta = routeSeo(pathname);
  const status = meta.kind === "notfound" ? 404 : 200;
  const extra: Record<string, string> = {};
  if (!meta.indexable) {
    extra["X-Robots-Tag"] = "noindex, nofollow";
  }

  const shell = await loadDocumentShell(request, env, pathname, assetResponse);
  const bytes = new Uint8Array(await shell.arrayBuffer());
  const text = new TextDecoder().decode(bytes);
  const redirect = shell.status >= 300 && shell.status < 400;
  const hasDocument = looksLikeHtmlDocument(text);
  const usableBody = bytes.byteLength > 0 && !redirect;

  if (request.method === "HEAD") {
    const headers = new Headers(shell.headers);
    if (hasDocument || isHtmlResponse(shell)) {
      headers.set("Content-Type", "text/html; charset=utf-8");
      headers.set("Cache-Control", "no-cache");
    }
    headers.delete("Location");
    return applySecurityHeaders(new Response(null, { status, headers }), extra);
  }

  if (hasDocument) {
    const body = applyRouteHtml(text, meta);
    const headers = new Headers(shell.headers);
    headers.set("Content-Type", "text/html; charset=utf-8");
    headers.set("Cache-Control", "no-cache");
    headers.delete("Content-Length");
    headers.delete("Location");
    return applySecurityHeaders(new Response(body, { status, headers }), extra);
  }

  // Unknown routes must not reuse a 200 SPA shell or test stub body.
  // A genuine asset 404 is passed through by the fetch handler.
  if (meta.kind === "notfound") {
    return applySecurityHeaders(notFoundDocument(), extra);
  }

  if (usableBody) {
    const headers = new Headers(shell.headers);
    headers.delete("Location");
    return applySecurityHeaders(
      new Response(bytes, { status, headers }),
      extra
    );
  }

  // Empty asset redirects should never be promoted to HTTP 200 with no body.
  const generated = applyRouteHtml(
    '<!doctype html><html lang="en"><head><meta charset="UTF-8" /><title></title></head><body><div id="root"></div></body></html>',
    meta
  );
  return applySecurityHeaders(
    new Response(generated, {
      status,
      headers: {
        "Content-Type": "text/html; charset=utf-8",
        "Cache-Control": "no-cache",
      },
    }),
    extra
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

      const redirect = canonicalRedirect(request, url);
      if (redirect) return redirect;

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

      if (url.pathname === "/robots.txt") {
        return discoveryResponse(
          request,
          robotsTxt(),
          "text/plain; charset=utf-8"
        );
      }
      if (url.pathname === "/sitemap.xml") {
        return discoveryResponse(
          request,
          sitemapXml(),
          "application/xml; charset=utf-8"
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

      if (url.pathname === "/api/releases/latest") {
        return applySecurityHeaders(
          new Response(
            JSON.stringify({
              version: "0.1.0",
              channel: "release",
              macosDownloadUrl: "/downloads/Hollow-macOS.dmg",
              macosZipDownloadUrl: "/downloads/Hollow-macOS.zip",
              publishedAt: "2026-11-29T08:24:05Z",
              notes:
                "Mirrored Agent Cockpit, Per-Account E2EE Memory Cloud, 48 Chrome 146 Device Blueprints & Full-Stack Coherence Hardening",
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

      if (RETIRED_DOWNLOADS.has(url.pathname)) {
        return applySecurityHeaders(
          new Response(
            "This download isn't available yet. Windows is coming later.",
            {
              status: 404,
              headers: {
                "Content-Type": "text/plain; charset=utf-8",
                "X-Robots-Tag": "noindex",
              },
            }
          )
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

      if (url.pathname === "/api/billing/config") {
        if (request.method !== "GET" && request.method !== "HEAD") {
          return applySecurityHeaders(
            new Response("Method Not Allowed", {
              status: 405,
              headers: { Allow: "GET, HEAD" },
            })
          );
        }
        return applySecurityHeaders(handleBillingConfig(env));
      }

      if (url.pathname === "/api/billing/checkout") {
        return applySecurityHeaders(await handleCreateCheckout(request, env));
      }

      if (url.pathname === "/api/billing/checkout-status") {
        if (request.method !== "GET") {
          return applySecurityHeaders(
            new Response("Method Not Allowed", {
              status: 405,
              headers: { Allow: "GET" },
            })
          );
        }
        return applySecurityHeaders(await handleCheckoutStatus(url, env));
      }

      if (url.pathname === "/api/billing/portal") {
        return applySecurityHeaders(await handleCreatePortal(request, env));
      }

      if (url.pathname === "/api/billing/portal-link") {
        return applySecurityHeaders(
          await handleRequestPortalLink(request, env)
        );
      }

      if (url.pathname === "/api/billing/resend-email") {
        return applySecurityHeaders(await handleResendKeyEmail(request, env));
      }

      if (url.pathname === "/api/license/verify") {
        return applySecurityHeaders(await handleVerifyLicense(request, env));
      }

      if (url.pathname === "/api/trial/start") {
        return applySecurityHeaders(await handleTrialStart(request, env));
      }

      if (url.pathname === "/api/leads") {
        return applySecurityHeaders(await handleCreateLead(request, env));
      }

      if (url.pathname === "/api/stripe/webhook") {
        return applySecurityHeaders(await handleStripeWebhook(request, env));
      }

      if (url.pathname.startsWith("/api/trpc")) {
        return await handleTrpc(request, url, env);
      }

      const assetResponse = env.ASSETS
        ? await env.ASSETS.fetch(request)
        : env.SITE_ASSETS
          ? await serveSiteAssetFromR2(request, env.SITE_ASSETS)
          : new Response("Assets binding not configured.", { status: 503 });

      const pathname = normalizePathname(url.pathname);
      if (WELL_KNOWN_STATIC_PATHS.has(pathname)) {
        if (assetResponse.ok && isHtmlResponse(assetResponse)) {
          return applySecurityHeaders(notFoundDocument(), {
            "X-Robots-Tag": "noindex, nofollow",
          });
        }
        if (pathname === "/manifest.json" && assetResponse.ok) {
          return applySecurityHeaders(assetResponse, {
            "Content-Type": "application/manifest+json",
          });
        }
        return applySecurityHeaders(assetResponse);
      }

      if (isDocumentPath(url.pathname)) {
        const meta = routeSeo(url.pathname);
        if (meta.kind === "notfound" && assetResponse.status === 404) {
          return applySecurityHeaders(assetResponse, {
            "X-Robots-Tag": "noindex, nofollow",
            "Cache-Control": "no-store",
          });
        }
        return await respondWithDocument(
          request,
          env,
          assetResponse,
          url.pathname
        );
      }

      const hasFileExtension = /\.[a-z0-9]+$/i.test(url.pathname);
      // A missing image, icon, or manifest must not come back as the HTML shell.
      if (
        hasFileExtension &&
        !/\.html?$/i.test(url.pathname) &&
        assetResponse.status === 200 &&
        isHtmlResponse(assetResponse)
      ) {
        return applySecurityHeaders(notFoundDocument(), {
          "X-Robots-Tag": "noindex, nofollow",
        });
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
