import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { robotsTxt, sitemapXml } from "../shared/seo";
import worker, {
  CSP_POLICY,
  type Env,
  type R2BucketBinding,
  type WorkerExecutionContext,
} from "../worker/index";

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
          headers.set(
            "Content-Type",
            key.endsWith(".dmg")
              ? "application/x-apple-diskimage"
              : "application/zip"
          );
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
          const end = match[2]
            ? Math.min(Number(match[2]), data.byteLength - 1)
            : data.byteLength - 1;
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
          headers.set(
            "Content-Type",
            key.endsWith(".dmg")
              ? "application/x-apple-diskimage"
              : "application/zip"
          );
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
    DOWNLOADS:
      downloads ??
      createTestR2({
        "Hollow-macOS.dmg": new TextEncoder().encode("MACDMGBYTES"),
        "Hollow-macOS.zip": new TextEncoder().encode("MACZIPBYTES"),
        "Hollow-Windows-x64.zip": new TextEncoder().encode("WINZIPBYTES"),
      }),
    ASSETS: {
      async fetch(input) {
        const url =
          typeof input === "string"
            ? input
            : input instanceof URL
              ? input.toString()
              : input.url;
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
    expect(availRes.headers.get("Strict-Transport-Security")).toContain(
      "max-age=31536000"
    );
    expect(availRes.headers.get("Content-Security-Policy")).toContain(
      "frame-ancestors 'none'"
    );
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
    const meJson = (await meRes.json()) as {
      result?: { data?: { json?: unknown } };
    };
    expect(meJson.result?.data?.json).toBeNull();

    const batchRes = await worker.fetch(
      new Request(
        "https://hollow.example/api/trpc/auth.me,purchase.availability?batch=1"
      ),
      createTestEnv(),
      dummyCtx
    );
    expect(batchRes.status).toBe(200);
    const batchJson = (await batchRes.json()) as Array<{
      result?: { data?: { json?: unknown } };
    }>;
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

  it("serves the macOS DMG and ZIP archives from R2 with suffix ranges, 416, and HEAD support, and does not serve Windows", async () => {
    const dmgRes = await worker.fetch(
      new Request("https://hollow.example/downloads/Hollow-macOS.dmg"),
      createTestEnv(),
      dummyCtx
    );
    expect(dmgRes.status).toBe(200);
    expect(dmgRes.headers.get("Content-Type")).toBe(
      "application/x-apple-diskimage"
    );
    expect(dmgRes.headers.get("Content-Disposition")).toContain(
      "Hollow-macOS.dmg"
    );
    expect(await dmgRes.text()).toBe("MACDMGBYTES");

    const macAliasRes = await worker.fetch(
      new Request("https://hollow.example/downloads/mac"),
      createTestEnv(),
      dummyCtx
    );
    expect(macAliasRes.status).toBe(200);
    expect(macAliasRes.headers.get("Content-Disposition")).toContain(
      "Hollow-macOS.dmg"
    );
    expect(await macAliasRes.text()).toBe("MACDMGBYTES");

    const macRes = await worker.fetch(
      new Request("https://hollow.example/downloads/Hollow-macOS.zip"),
      createTestEnv(),
      dummyCtx
    );
    expect(macRes.status).toBe(200);
    expect(macRes.headers.get("Content-Type")).toBe("application/zip");
    expect(macRes.headers.get("Content-Disposition")).toContain(
      "Hollow-macOS.zip"
    );
    expect(await macRes.text()).toBe("MACZIPBYTES");

    const winHead = await worker.fetch(
      new Request("https://hollow.example/downloads/Hollow-macOS.zip", {
        method: "HEAD",
      }),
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

    for (const path of [
      "/downloads/Hollow-Windows-x64.zip",
      "/downloads/windows",
    ]) {
      const winRes = await worker.fetch(
        new Request(`https://hollow.example${path}`),
        createTestEnv(),
        dummyCtx
      );
      expect(winRes.status).toBe(404);
      expect(winRes.headers.get("Content-Type") ?? "").not.toContain(
        "application/zip"
      );
    }
  });

  it("returns HTTP 404 with noindex on unknown routes and does not reuse the homepage", async () => {
    const nfAssets = await worker.fetch(
      new Request("https://hollow.example/404"),
      createTestEnv(),
      dummyCtx
    );
    expect(nfAssets.status).toBe(404);
    expect(nfAssets.headers.get("X-Robots-Tag")).toBe("noindex, nofollow");

    for (const path of ["/blog", "/roadmap", "/docs", "/features", "/faq"]) {
      const res = await worker.fetch(
        new Request(`https://hollow.example${path}`),
        createTestEnv(),
        dummyCtx
      );
      expect(res.status).toBe(404);
      expect(res.headers.get("X-Robots-Tag")).toBe("noindex, nofollow");
      const body = await res.text();
      expect(body).toContain("Page not found");
      expect(body).not.toContain(`asset:${path}`);
    }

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
    expect(await nfR2.text()).toBe("Not Found");

    const styled = createTestR2({
      "index.html": new TextEncoder().encode("<html>Hollow</html>"),
      "404.html": new TextEncoder().encode("<html>Missing</html>"),
      "terms/index.html": new TextEncoder().encode("<html>Terms page</html>"),
    });
    const pricing = await worker.fetch(
      new Request("https://hollow.example/roadmap"),
      { SITE_ASSETS: styled },
      dummyCtx
    );
    expect(pricing.status).toBe(404);
    expect(await pricing.text()).toBe("<html>Missing</html>");

    const terms = await worker.fetch(
      new Request("https://hollow.example/terms"),
      { SITE_ASSETS: styled },
      dummyCtx
    );
    expect(terms.status).toBe(200);
    expect(await terms.text()).toBe("<html>Terms page</html>");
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
      new Request("https://hollow.example/api/stripe/webhook", {
        method: "POST",
      }),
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

  it("serves robots.txt and sitemap.xml as discovery files, not the HTML shell", async () => {
    const robots = await worker.fetch(
      new Request("https://hollow.example/robots.txt"),
      createTestEnv(),
      dummyCtx
    );
    expect(robots.status).toBe(200);
    expect(robots.headers.get("Content-Type")).toContain("text/plain");
    const robotsBody = await robots.text();
    expect(robotsBody).toBe(robotsTxt());
    expect(robotsBody).toContain(
      "Sitemap: https://hollowbrowser.com/sitemap.xml"
    );
    expect(robotsBody).not.toContain("<html");

    const sitemap = await worker.fetch(
      new Request("https://hollowbrowser.com/sitemap.xml"),
      createTestEnv(),
      dummyCtx
    );
    expect(sitemap.status).toBe(200);
    expect(sitemap.headers.get("Content-Type")).toContain("application/xml");
    const xml = await sitemap.text();
    expect(xml).toBe(sitemapXml());
    expect(xml).toContain("https://hollowbrowser.com/</loc>");
    expect(xml).toContain("https://hollowbrowser.com/terms</loc>");
    expect(xml).toContain("https://hollowbrowser.com/privacy</loc>");
    expect(xml).toContain(
      "https://hollowbrowser.com/antidetect-browser-for-mac</loc>"
    );
    expect(xml).not.toContain("/orders");
    expect(xml).not.toContain("/blog");
    expect(xml).toContain("https://hollowbrowser.com/pricing</loc>");
    expect(xml).not.toContain("/docs");

    const head = await worker.fetch(
      new Request("https://hollowbrowser.com/robots.txt", { method: "HEAD" }),
      createTestEnv(),
      dummyCtx
    );
    expect(head.status).toBe(200);
    expect(await head.text()).toBe("");
  });

  it("301s www and http onto the https apex and sends HSTS", async () => {
    const www = await worker.fetch(
      new Request("https://www.hollowbrowser.com/terms?ref=nav"),
      createTestEnv(),
      dummyCtx
    );
    expect(www.status).toBe(301);
    expect(www.headers.get("Location")).toBe(
      "https://hollowbrowser.com/terms?ref=nav"
    );
    expect(www.headers.get("Strict-Transport-Security")).toBe(
      "max-age=31536000; includeSubDomains"
    );

    const http = await worker.fetch(
      new Request("http://hollowbrowser.com/privacy"),
      createTestEnv(),
      dummyCtx
    );
    expect(http.status).toBe(301);
    expect(http.headers.get("Location")).toBe(
      "https://hollowbrowser.com/privacy"
    );

    const both = await worker.fetch(
      new Request("http://www.hollowbrowser.com/docs"),
      createTestEnv(),
      dummyCtx
    );
    expect(both.status).toBe(301);
    expect(both.headers.get("Location")).toBe("https://hollowbrowser.com/docs");

    const visitor = await worker.fetch(
      new Request("https://hollowbrowser.com/", {
        headers: { "CF-Visitor": '{"scheme":"http"}' },
      }),
      createTestEnv(),
      dummyCtx
    );
    expect(visitor.status).toBe(301);
    expect(visitor.headers.get("Location")).toBe("https://hollowbrowser.com/");

    const forwarded = await worker.fetch(
      new Request("https://hollowbrowser.com/terms", {
        headers: { "X-Forwarded-Proto": "http" },
      }),
      createTestEnv(),
      dummyCtx
    );
    expect(forwarded.status).toBe(301);

    const mac = await worker.fetch(
      new Request("https://hollowbrowser.com/mac"),
      createTestEnv(),
      dummyCtx
    );
    expect(mac.status).toBe(301);
    expect(mac.headers.get("Location")).toBe(
      "https://hollowbrowser.com/antidetect-browser-for-mac"
    );

    const macos = await worker.fetch(
      new Request("https://www.hollowbrowser.com/macos/?ref=old"),
      createTestEnv(),
      dummyCtx
    );
    expect(macos.status).toBe(301);
    expect(macos.headers.get("Location")).toBe(
      "https://hollowbrowser.com/antidetect-browser-for-mac?ref=old"
    );

    const apex = await worker.fetch(
      new Request("https://hollowbrowser.com/"),
      createTestEnv(),
      dummyCtx
    );
    expect(apex.status).toBe(200);
    expect(apex.headers.get("Strict-Transport-Security")).toContain(
      "includeSubDomains"
    );

    const localHttp = await worker.fetch(
      new Request("https://hollow.example/terms", {
        headers: { "X-Forwarded-Proto": "http" },
      }),
      createTestEnv(),
      dummyCtx
    );
    expect(localHttp.status).toBe(200);
  });

  it("serves real icon and manifest bytes and 404s when those paths are the HTML shell", async () => {
    const shell = await worker.fetch(
      new Request("https://hollow.example/favicon.ico"),
      createTestEnv(),
      dummyCtx
    );
    expect(shell.status).toBe(404);
    expect(await shell.text()).not.toContain("asset:/favicon.ico");

    const env = createTestEnv();
    env.ASSETS = {
      async fetch(input) {
        const raw =
          typeof input === "string"
            ? input
            : input instanceof URL
              ? input.toString()
              : input.url;
        const pathname = new URL(raw).pathname;
        if (pathname === "/apple-touch-icon.png") {
          return new Response(new Uint8Array([0x89, 0x50, 0x4e, 0x47]), {
            status: 200,
            headers: { "Content-Type": "image/png" },
          });
        }
        if (pathname === "/manifest.json") {
          return new Response(JSON.stringify({ name: "Hollow" }), {
            status: 200,
            headers: { "Content-Type": "application/manifest+json" },
          });
        }
        return new Response("<html>shell</html>", {
          status: 200,
          headers: { "Content-Type": "text/html; charset=utf-8" },
        });
      },
    };

    const icon = await worker.fetch(
      new Request("https://hollow.example/apple-touch-icon.png"),
      env,
      dummyCtx
    );
    expect(icon.status).toBe(200);
    expect(icon.headers.get("Content-Type")).toBe("image/png");

    const manifest = await worker.fetch(
      new Request("https://hollow.example/manifest.json"),
      env,
      dummyCtx
    );
    expect(manifest.status).toBe(200);
    expect(manifest.headers.get("Content-Type")).toContain("manifest+json");
    expect(await manifest.text()).toContain("Hollow");
  });

  it("publishes robots, sitemap, icons, and the same security headers as the worker", () => {
    const pub = path.resolve(import.meta.dirname, "../client/public");
    expect(fs.readFileSync(path.join(pub, "robots.txt"), "utf8")).toBe(
      robotsTxt()
    );
    const sitemap = fs.readFileSync(path.join(pub, "sitemap.xml"), "utf8");
    expect(sitemap).toBe(sitemapXml());
    const ico = fs.readFileSync(path.join(pub, "favicon.ico"));
    expect(Buffer.compare(ico.subarray(0, 4), Buffer.from([0, 0, 1, 0]))).toBe(
      0
    );
    const png = fs.readFileSync(path.join(pub, "apple-touch-icon.png"));
    expect(
      Buffer.compare(png.subarray(0, 4), Buffer.from([0x89, 0x50, 0x4e, 0x47]))
    ).toBe(0);
    const manifest = JSON.parse(
      fs.readFileSync(path.join(pub, "manifest.json"), "utf8")
    ) as {
      icons?: unknown[];
    };
    expect(manifest.icons?.length).toBeGreaterThan(0);
    const headers = fs.readFileSync(path.join(pub, "_headers"), "utf8");
    expect(headers).toContain(
      "Strict-Transport-Security: max-age=31536000; includeSubDomains"
    );
    expect(headers).toContain(CSP_POLICY);
    expect(CSP_POLICY).toContain("https://connect.facebook.net");
    expect(CSP_POLICY).toContain("https://www.facebook.com");
    expect(CSP_POLICY).toMatch(
      /script-src[^;]*https:\/\/connect\.facebook\.net/
    );
    expect(CSP_POLICY).toMatch(/img-src[^;]*https:\/\/www\.google\.com\.au/);
    expect(CSP_POLICY).toMatch(/img-src[^;]*https:\/\/www\.google\.co\.uk/);
    expect(CSP_POLICY).toMatch(/img-src[^;]*https:\/\/www\.google\.de/);
    expect(CSP_POLICY).toMatch(/img-src[^;]*https:\/\/www\.google\.ca/);
    expect(CSP_POLICY).toMatch(/img-src[^;]*https:\/\/www\.google\.co\.jp/);
    expect(CSP_POLICY).toMatch(/img-src[^;]*https:\/\/www\.facebook\.com/);
    expect(CSP_POLICY).toMatch(/img-src[^;]*https:\/\/connect\.facebook\.net/);
    expect(CSP_POLICY).toMatch(/connect-src[^;]*https:\/\/www\.facebook\.com/);
    expect(CSP_POLICY).toMatch(
      /connect-src[^;]*https:\/\/connect\.facebook\.net/
    );
    expect(CSP_POLICY).toContain("https://www.googletagmanager.com");
    expect(CSP_POLICY).toContain("https://www.google-analytics.com");
    expect(CSP_POLICY).toContain("https://*.google-analytics.com");
    expect(CSP_POLICY).toContain("https://*.analytics.google.com");
    expect(CSP_POLICY).toContain("https://www.googleadservices.com");
    expect(CSP_POLICY).toContain("https://googleads.g.doubleclick.net");
    expect(CSP_POLICY).toContain("https://pagead2.googlesyndication.com");
    expect(CSP_POLICY).toContain("https://ad.doubleclick.net");
    expect(CSP_POLICY).toMatch(
      /script-src[^;]*https:\/\/www\.googletagmanager\.com/
    );
    expect(CSP_POLICY).toMatch(
      /script-src[^;]*https:\/\/www\.google-analytics\.com/
    );
    expect(CSP_POLICY).toMatch(
      /script-src[^;]*https:\/\/www\.googleadservices\.com/
    );
    expect(CSP_POLICY).toMatch(
      /img-src[^;]*https:\/\/www\.googletagmanager\.com/
    );
    expect(CSP_POLICY).toMatch(
      /img-src[^;]*https:\/\/www\.google-analytics\.com/
    );
    expect(CSP_POLICY).toMatch(
      /connect-src[^;]*https:\/\/www\.googleadservices\.com/
    );
    expect(CSP_POLICY).toMatch(
      /connect-src[^;]*https:\/\/googleads\.g\.doubleclick\.net/
    );
    expect(CSP_POLICY).toMatch(
      /frame-src[^;]*https:\/\/www\.googletagmanager\.com/
    );
    expect(CSP_POLICY).not.toContain("unsafe-eval");
    expect(headers).toContain("X-Robots-Tag: noindex, nofollow");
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
    expect(await res.text()).toBe(
      "google-site-verification: google0c977c446dda27b3.html"
    );
  });
});
