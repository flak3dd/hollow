import { describe, expect, it } from "vitest";
import worker, { type Env, type R2BucketBinding, type WorkerExecutionContext } from "../worker/index";

function createTestR2(files: Record<string, Uint8Array>): R2BucketBinding {
  return {
    async head(key) {
      const data = files[key];
      if (!data) return null;
      return {
        key,
        size: data.byteLength,
        httpEtag: `"etag-${key}"`,
        writeHttpMetadata(headers) {
          headers.set("Content-Type", "application/zip");
          headers.set("Content-Disposition", `attachment; filename="${key}"`);
        },
      };
    },
    async get(key, options) {
      const data = files[key];
      if (!data) return null;
      let slice = data;
      let range: { offset: number; length: number } | undefined;
      const rangeHeader = options?.range?.get("range");
      if (rangeHeader) {
        const match = /^bytes=(\d+)-(\d*)$/.exec(rangeHeader);
        if (match) {
          const start = Number(match[1]);
          const end = match[2] ? Math.min(Number(match[2]), data.byteLength - 1) : data.byteLength - 1;
          slice = data.subarray(start, end + 1);
          range = { offset: start, length: slice.byteLength };
        }
      }
      return {
        key,
        size: data.byteLength,
        httpEtag: `"etag-${key}"`,
        range,
        body: new ReadableStream({
          start(controller) {
            controller.enqueue(slice);
            controller.close();
          },
        }),
        writeHttpMetadata(headers) {
          headers.set("Content-Type", "application/zip");
          headers.set("Content-Disposition", `attachment; filename="${key}"`);
        },
      };
    },
  };
}

function createTestEnv(downloads?: R2BucketBinding): Env {
  return {
    MANUS_PROJECT_ID: "pub_project",
    MANUS_OAUTH_PORTAL_URL: "https://oauth.example",
    DOWNLOADS: downloads ?? createTestR2({
      "Hollow-macOS.zip": new TextEncoder().encode("MACZIPBYTES"),
      "Hollow-Windows-x64.zip": new TextEncoder().encode("WINZIPBYTES"),
    }),
    ASSETS: {
      async fetch(input) {
        const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
        return new Response(`asset:${new URL(url).pathname}`, {
          status: 200,
          headers: { "Content-Type": "text/html; charset=utf-8" },
        });
      },
    },
  };
}

const dummyCtx: WorkerExecutionContext = {
  waitUntil() {},
};

describe("cloudflare worker handler", () => {
  it("serves health probe with security headers", async () => {
    const res = await worker.fetch(
      new Request("https://hollow.example/api/health"),
      createTestEnv(),
      dummyCtx
    );
    expect(res.status).toBe(200);
    expect(res.headers.get("X-Content-Type-Options")).toBe("nosniff");
    expect(res.headers.get("X-Frame-Options")).toBe("DENY");
    expect(await res.json()).toEqual({
      status: "ok",
      runtime: "cloudflare-workers",
    });
  });

  it("serves only public config fields without caching or private secrets", async () => {
    const env = {
      ...createTestEnv(),
      STRIPE_SECRET_KEY: "sk_live_should_never_leak",
      DATABASE_URL: "mysql://secret",
    } as Env;
    const res = await worker.fetch(
      new Request("https://hollow.example/api/platform/config.js"),
      env,
      dummyCtx
    );
    expect(res.status).toBe(200);
    expect(res.headers.get("Cache-Control")).toBe("no-store");
    const body = await res.text();
    expect(body).toContain("window.__MANUS_CONFIG__=");
    expect(body).toContain("pub_project");
    expect(body).not.toContain("sk_live_should_never_leak");
    expect(body).not.toContain("DATABASE_URL");
  });

  it("answers tRPC availability, batch auth.me, logout, and unauthorized history", async () => {
    const availRes = await worker.fetch(
      new Request("https://hollow.example/api/trpc/purchase.availability"),
      createTestEnv(),
      dummyCtx
    );
    expect(availRes.status).toBe(200);
    expect(availRes.headers.get("Strict-Transport-Security")).toContain("max-age=31536000");
    expect(availRes.headers.get("Content-Security-Policy")).toContain("frame-ancestors 'none'");
    const availJson = (await availRes.json()) as {
      result?: { data?: { json?: { available?: boolean } } };
    };
    expect(availJson.result?.data?.json?.available).toBe(false);

    const meRes = await worker.fetch(
      new Request("https://hollow.example/api/trpc/auth.me"),
      createTestEnv(),
      dummyCtx
    );
    expect(meRes.status).toBe(200);
    const meJson = (await meRes.json()) as { result?: { data?: { json?: unknown } } };
    expect(meJson.result?.data?.json).toBeNull();

    const batchRes = await worker.fetch(
      new Request("https://hollow.example/api/trpc/auth.me,purchase.availability?batch=1"),
      createTestEnv(),
      dummyCtx
    );
    expect(batchRes.status).toBe(200);
    const batchJson = (await batchRes.json()) as Array<{ result?: { data?: { json?: unknown } } }>;
    expect(batchJson).toHaveLength(2);
    expect(batchJson[0].result?.data?.json).toBeNull();
    expect(batchJson[1].result?.data?.json).toEqual({ available: false });

    const historyRes = await worker.fetch(
      new Request("https://hollow.example/api/trpc/purchase.history?batch=1"),
      createTestEnv(),
      dummyCtx
    );
    expect(historyRes.status).toBe(401);
  });

  it("serves the macOS archive from R2 with suffix ranges, 416, and HEAD support, and does not serve Windows", async () => {
    const macRes = await worker.fetch(
      new Request("https://hollow.example/downloads/Hollow-macOS.zip"),
      createTestEnv(),
      dummyCtx
    );
    expect(macRes.status).toBe(200);
    expect(macRes.headers.get("Content-Type")).toBe("application/zip");
    expect(macRes.headers.get("Content-Disposition")).toContain("Hollow-macOS.zip");
    expect(await macRes.text()).toBe("MACZIPBYTES");

    const winHead = await worker.fetch(
      new Request("https://hollow.example/downloads/Hollow-macOS.zip", { method: "HEAD" }),
      createTestEnv(),
      dummyCtx
    );
    expect(winHead.status).toBe(200);
    expect(winHead.headers.get("Content-Length")).toBe("11");
    expect(winHead.headers.get("Accept-Ranges")).toBe("bytes");

    const rangeRes = await worker.fetch(
      new Request("https://hollow.example/downloads/Hollow-macOS.zip", {
        headers: { Range: "bytes=0-2" },
      }),
      createTestEnv(),
      dummyCtx
    );
    expect(rangeRes.status).toBe(206);
    expect(rangeRes.headers.get("Content-Range")).toBe("bytes 0-2/11");
    expect(await rangeRes.text()).toBe("MAC");

    const suffixRes = await worker.fetch(
      new Request("https://hollow.example/downloads/Hollow-macOS.zip", {
        headers: { Range: "bytes=-5" },
      }),
      createTestEnv(),
      dummyCtx
    );
    expect(suffixRes.status).toBe(206);
    expect(suffixRes.headers.get("Content-Range")).toBe("bytes 6-10/11");
    expect(await suffixRes.text()).toBe("BYTES");

    const badRange = await worker.fetch(
      new Request("https://hollow.example/downloads/Hollow-macOS.zip", {
        headers: { Range: "bytes=999-1000" },
      }),
      createTestEnv(),
      dummyCtx
    );
    expect(badRange.status).toBe(416);
    expect(badRange.headers.get("Content-Range")).toBe("bytes */11");

    const missingRes = await worker.fetch(
      new Request("https://hollow.example/downloads/Hollow-macOS.zip"),
      createTestEnv(createTestR2({})),
      dummyCtx
    );
    expect(missingRes.status).toBe(404);

    for (const path of ["/downloads/Hollow-Windows-x64.zip", "/downloads/windows"]) {
      const winRes = await worker.fetch(new Request(`https://hollow.example${path}`), createTestEnv(), dummyCtx);
      expect(winRes.status).toBe(404);
      expect(winRes.headers.get("Content-Type") ?? "").not.toContain("application/zip");
    }
  });

  it("returns HTTP 404 with noindex on unknown SPA routes and /404", async () => {
    const nfAssets = await worker.fetch(
      new Request("https://hollow.example/404"),
      createTestEnv(),
      dummyCtx
    );
    expect(nfAssets.status).toBe(404);
    expect(nfAssets.headers.get("X-Robots-Tag")).toBe("noindex, nofollow");

    const siteR2 = createTestR2({
      "index.html": new TextEncoder().encode("<html>Hollow</html>"),
    });
    const nfR2 = await worker.fetch(
      new Request("https://hollow.example/does-not-exist"),
      { SITE_ASSETS: siteR2 },
      dummyCtx
    );
    expect(nfR2.status).toBe(404);
    expect(nfR2.headers.get("X-Robots-Tag")).toBe("noindex, nofollow");
    expect(await nfR2.text()).toBe("<html>Hollow</html>");
  });

  it("marks /orders noindex via ASSETS fallback and returns 503 on unconfigured Stripe webhook", async () => {
    const ordersRes = await worker.fetch(
      new Request("https://hollow.example/orders"),
      createTestEnv(),
      dummyCtx
    );
    expect(ordersRes.status).toBe(200);
    expect(ordersRes.headers.get("X-Robots-Tag")).toBe("noindex, nofollow");
    expect(await ordersRes.text()).toBe("asset:/orders");

    const webhookRes = await worker.fetch(
      new Request("https://hollow.example/api/stripe/webhook", { method: "POST" }),
      createTestEnv(),
      dummyCtx
    );
    expect(webhookRes.status).toBe(503);
  });

  it("serves SPA routes and static files from SITE_ASSETS R2 fallback when ASSETS is absent", async () => {
    const siteR2 = createTestR2({
      "index.html": new TextEncoder().encode("<html>Hollow</html>"),
      "assets/app.js": new TextEncoder().encode("console.log(1);"),
    });
    const env: Env = {
      SITE_ASSETS: siteR2,
      DOWNLOADS: createTestEnv().DOWNLOADS,
    };

    const ordersRes = await worker.fetch(
      new Request("https://hollow.example/orders"),
      env,
      dummyCtx
    );
    expect(ordersRes.status).toBe(200);
    expect(ordersRes.headers.get("X-Robots-Tag")).toBe("noindex, nofollow");
    expect(await ordersRes.text()).toBe("<html>Hollow</html>");

    const jsRes = await worker.fetch(
      new Request("https://hollow.example/assets/app.js"),
      env,
      dummyCtx
    );
    expect(jsRes.status).toBe(200);
    expect(jsRes.headers.get("Cache-Control")).toContain("immutable");

    const missingImg = await worker.fetch(
      new Request("https://hollow.example/missing.png"),
      env,
      dummyCtx
    );
    expect(missingImg.status).toBe(404);
  });

  it("serves /terms and /privacy with HTTP 200 and indexable headers", async () => {
    for (const path of ["/terms", "/terms/", "/privacy", "/privacy/"]) {
      const res = await worker.fetch(
        new Request(`https://hollow.example${path}`),
        createTestEnv(),
        dummyCtx
      );
      expect(res.status).toBe(200);
      expect(res.headers.get("X-Robots-Tag")).toBeNull();
    }
  });

  it("serves the Google Search Console verification file directly with HTTP 200", async () => {
    const res = await worker.fetch(
      new Request("https://hollow.example/google0c977c446dda27b3.html"),
      createTestEnv(),
      dummyCtx
    );
    expect(res.status).toBe(200);
    expect(res.headers.get("Content-Type")).toContain("text/html");
    expect(res.headers.get("X-Robots-Tag")).toBeNull();
    expect(await res.text()).toBe("google-site-verification: google0c977c446dda27b3.html");
  });

  it("serves wire & geo echo telemetry on /api/echo and release metadata on /api/releases/latest", async () => {
    const echoReq = new Request("https://hollow.example/api/echo", {
      headers: {
        "cf-connecting-ip": "203.0.113.77",
        "user-agent": "HollowProbe/0.1",
      },
    });
    Object.assign(echoReq, {
      cf: {
        country: "AU",
        city: "Sydney",
        asn: 4804,
        asOrganization: "Optus",
        tlsVersion: "TLSv1.3",
        httpProtocol: "HTTP/2",
        clientTcpRtt: 19,
        botManagement: { ja4: "t13d1516h2_8daaf6152771_e5627efa2ab1" },
      },
    });
    const echoRes = await worker.fetch(echoReq, createTestEnv(), dummyCtx);
    expect(echoRes.status).toBe(200);
    const echoJson = (await echoRes.json()) as Record<string, unknown>;
    expect(echoJson.ip).toBe("203.0.113.77");
    expect(echoJson.country_code).toBe("AU");
    expect(echoJson.as).toBe("AS4804 Optus");
    expect(echoJson.ja4).toBe("t13d1516h2_8daaf6152771_e5627efa2ab1");
    expect(echoJson.client_tcp_rtt_ms).toBe(19);

    const relRes = await worker.fetch(
      new Request("https://hollow.example/api/releases/latest"),
      createTestEnv(),
      dummyCtx
    );
    expect(relRes.status).toBe(200);
    const relJson = (await relRes.json()) as Record<string, unknown>;
    expect(relJson.version).toBe("0.1.0");
    expect(relJson.macosDownloadUrl).toBe("/downloads/Hollow-macOS.zip");
  });
});
