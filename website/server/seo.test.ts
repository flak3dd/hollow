import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import worker, { type Env, type WorkerExecutionContext } from "../worker/index";
import {
  FACEBOOK_DOMAIN_VERIFICATION,
  GOOGLE_ADS_CONVERSION_SEND_TO,
  GOOGLE_ADS_ID,
  GTM_CONTAINER_ID,
  GTM_HEAD_SNIPPET,
  GTM_NOSCRIPT_SNIPPET,
  INDEXABLE_PATHS,
  MAC_DOWNLOAD_EVENT,
  META_PIXEL_ID,
  SITE_ORIGIN,
  applyRouteHtml,
  ensureGoogleTag,
  homepageJsonLd,
  looksLikeHtmlDocument,
  robotsTxt,
  routeSeo,
  sitemapXml,
} from "../shared/seo";

const dummyCtx: WorkerExecutionContext = {
  waitUntil() {},
};

const shellPath = path.resolve(import.meta.dirname, "../client/index.html");
const homepageShell = readFileSync(shellPath, "utf8");

function createEnv(html = homepageShell): Env {
  return {
    MANUS_PROJECT_ID: "pub_project",
    ASSETS: {
      async fetch(input) {
        const url =
          typeof input === "string"
            ? input
            : input instanceof URL
              ? input.toString()
              : input.url;
        const pathname = new URL(url).pathname;
        if (pathname === "/favicon.ico") {
          return new Response("icon-bytes", {
            status: 200,
            headers: { "Content-Type": "image/x-icon" },
          });
        }
        if (pathname === "/manifest.json") {
          return new Response('{"name":"Hollow"}', {
            status: 200,
            headers: { "Content-Type": "application/manifest+json" },
          });
        }
        return new Response(html, {
          status: 200,
          headers: { "Content-Type": "text/html; charset=utf-8" },
        });
      },
    },
  };
}

async function get(pathname: string, env?: Env, method = "GET") {
  return worker.fetch(
    new Request(`https://hollowbrowser.com${pathname}`, { method }),
    env ?? createEnv(),
    dummyCtx
  );
}

describe("route SEO helpers", () => {
  it("lists only the public indexable URLs in the sitemap", () => {
    const xml = sitemapXml();
    expect(xml).toContain('<?xml version="1.0" encoding="UTF-8"?>');
    expect(xml).toContain(`${SITE_ORIGIN}/`);
    expect(xml).toContain(`${SITE_ORIGIN}/terms`);
    expect(xml).toContain(`${SITE_ORIGIN}/privacy`);
    expect(xml).not.toContain("/orders");
    expect(xml).not.toContain("/downloads/");
    expect(xml).not.toContain("/blog");
    expect(INDEXABLE_PATHS).toEqual([
      "/",
      "/automation",
      "/integrations",
      "/self-host",
      "/download",
      "/pricing",
      "/terms",
      "/privacy",
      "/antidetect-browser-for-mac",
    ]);
  });

  it("declares the sitemap from a plain-text robots.txt", () => {
    const body = robotsTxt();
    expect(body).toContain("User-agent: *");
    expect(body).toContain("Allow: /");
    expect(body).toContain(`Sitemap: ${SITE_ORIGIN}/sitemap.xml`);
  });

  it("rewrites the homepage shell into unique heads and bodies, and is idempotent", () => {
    expect(looksLikeHtmlDocument(homepageShell)).toBe(true);
    for (const path of ["/", "/terms", "/privacy", "/orders", "/blog"]) {
      const meta = routeSeo(path);
      const once = applyRouteHtml(homepageShell, meta);
      const twice = applyRouteHtml(once, meta);
      expect(once).toBe(twice);
      expect(once).toContain(`<title>${meta.title}</title>`);
      expect(once).toContain(`content="${meta.description}"`);
      expect(once).toContain(`<h1>${meta.h1}</h1>`);
      if (meta.canonical) {
        expect(once).toContain(`rel="canonical" href="${meta.canonical}"`);
        expect(once).toContain(`property="og:url"`);
        expect(once).toContain(`content="${meta.canonical}"`);
      }
      expect(once).toContain('property="og:image"');
      expect(once).toContain(`${SITE_ORIGIN}/og-image.png`);
      expect(once).toContain('name="twitter:card"');
      expect(once).toContain("summary_large_image");
      if (path === "/") {
        expect(once).toContain("application/ld+json");
        expect(once).toContain("SoftwareApplication");
        expect(once).toContain("Organization");
        expect(once).toContain("WebSite");
        expect(once).not.toContain('name="robots"');
      } else if (meta.jsonLd) {
        expect(once).toContain("application/ld+json");
      } else {
        expect(once).not.toContain("application/ld+json");
      }
      if (!meta.indexable) {
        expect(once).toContain('name="robots"');
        expect(once).toContain("noindex, nofollow");
      }
    }
    const terms = applyRouteHtml(homepageShell, routeSeo("/terms"));
    const home = applyRouteHtml(homepageShell, routeSeo("/"));
    expect(terms).not.toBe(home);
    expect(terms).not.toContain(
      "Separate browser profiles you can actually verify."
    );
    expect(home).toContain(
      "Separate browser profiles you can actually verify."
    );
    expect(JSON.stringify(homepageJsonLd)).toContain("macOS");
    expect(JSON.stringify(homepageJsonLd)).not.toContain("offers");
  });
});

describe("worker crawl and document responses", () => {
  it("serves a real robots.txt as text/plain with a Sitemap line", async () => {
    const res = await get("/robots.txt");
    expect(res.status).toBe(200);
    expect(res.headers.get("Content-Type")).toContain("text/plain");
    expect(res.headers.get("Content-Type")).not.toContain("text/html");
    const body = await res.text();
    expect(body).toBe(robotsTxt());
  });

  it("serves a real sitemap.xml listing only indexable URLs", async () => {
    const res = await get("/sitemap.xml");
    expect(res.status).toBe(200);
    expect(res.headers.get("Content-Type")).toContain("application/xml");
    const body = await res.text();
    expect(body).toBe(sitemapXml());
  });

  it("returns HTTP 404 with a unique not-found body for unknown routes", async () => {
    for (const path of [
      "/blog",
      "/roadmap",
      "/docs",
      "/features",
      "/faq",
      "/404",
    ]) {
      const res = await get(path);
      expect(res.status).toBe(404);
      expect(res.headers.get("X-Robots-Tag")).toBe("noindex, nofollow");
      const body = await res.text();
      expect(body).toContain("<title>Page not found — Hollow</title>");
      expect(body).toContain("<h1>Page not found.</h1>");
      expect(body).not.toContain("Undetectable Autonomous AI Browser");
      expect(body).toContain('name="robots"');
    }
  });

  it("injects unique title, description, canonical and H1 on public routes", async () => {
    const cases = [
      {
        path: "/",
        title: "Hollow — Isolated Browser Profiles for macOS",
        h1: "Separate browser profiles you can actually verify.",
        canonical: `${SITE_ORIGIN}/`,
      },
      {
        path: "/terms",
        title: "Terms of Service — Hollow",
        h1: "Terms of Service.",
        canonical: `${SITE_ORIGIN}/terms`,
      },
      {
        path: "/privacy",
        title: "Privacy Policy — Hollow",
        h1: "Privacy Policy.",
        canonical: `${SITE_ORIGIN}/privacy`,
      },
      {
        path: "/antidetect-browser-for-mac",
        title: "Anti-detect browser for Mac | Hollow",
        h1: "Anti-detect browser for Mac",
        canonical: `${SITE_ORIGIN}/antidetect-browser-for-mac`,
      },
    ];
    for (const item of cases) {
      const res = await get(item.path);
      expect(res.status).toBe(200);
      expect(res.headers.get("X-Robots-Tag")).toBeNull();
      const body = await res.text();
      expect(body).toContain(`<title>${item.title}</title>`);
      expect(body).toContain(`<h1>${item.h1}</h1>`);
      expect(body).toContain(`rel="canonical" href="${item.canonical}"`);
      expect(body).toContain(`property="og:url"`);
      expect(body).toContain(`content="${item.canonical}"`);
      expect(body).toContain("summary_large_image");
      expect(body).toContain(`${SITE_ORIGIN}/og-image.png`);
      if (item.path === "/") {
        expect(body).toContain("application/ld+json");
        expect(body).toContain("SoftwareApplication");
        expect(body).toContain("Organization");
      } else {
        expect(body).not.toContain("Undetectable Autonomous AI Browser");
        if (item.path === "/antidetect-browser-for-mac") {
          expect(body).toContain("application/ld+json");
          expect(body).toContain("FAQPage");
        } else if (item.path === "/terms" || item.path === "/privacy") {
          expect(body).toContain("application/ld+json");
          expect(body).toContain("WebPage");
        } else {
          expect(body).not.toContain("application/ld+json");
        }
      }
    }
  });

  it("gives /orders a unique title, keeps noindex, and omits JSON-LD", async () => {
    const res = await get("/orders");
    expect(res.status).toBe(200);
    expect(res.headers.get("X-Robots-Tag")).toBe("noindex, nofollow");
    const body = await res.text();
    expect(body).toContain("<title>Purchase history — Hollow</title>");
    expect(body).toContain("<h1>Purchase history.</h1>");
    expect(body).not.toContain("Undetectable Autonomous AI Browser");
    expect(body).toContain("noindex, nofollow");
    expect(body).not.toContain("application/ld+json");
  });

  it("installs Google Tag Manager once, under the charset and directly after body", () => {
    const bare = `<!doctype html><html lang="en"><head><meta charset="UTF-8" /><title>T</title></head><body><div id="root"></div></body></html>`;
    const html = ensureGoogleTag(bare);
    const charsetAt = html.indexOf('charset="UTF-8"');
    const gtmAt = html.indexOf("googletagmanager.com/gtm.js");
    const titleAt = html.indexOf("<title>");
    expect(charsetAt).toBeGreaterThan(-1);
    expect(gtmAt).toBeGreaterThan(charsetAt);
    expect(gtmAt).toBeLessThan(titleAt);
    expect(html).toContain("function gtag()");
    expect(html.match(/function gtag\(\)/g)).toHaveLength(1);
    expect(html).toContain(
      `https://www.googletagmanager.com/gtag/js?id=${GOOGLE_ADS_ID}`
    );
    expect(html.match(/gtag\/js\?id=/g)).toHaveLength(1);
    expect(html).toContain(`gtag('config', '${GOOGLE_ADS_ID}')`);
    expect(html).toContain(`send_to: "${GOOGLE_ADS_CONVERSION_SEND_TO}"`);
    expect(html).toContain('transport_type: "beacon"');
    expect(html).not.toContain("preventDefault");
    expect(html).toContain("gtm.start");
    expect(html).toContain(GTM_CONTAINER_ID);
    expect(html).toContain(MAC_DOWNLOAD_EVENT);
    expect(html).toContain('platform: "macos"');
    expect(html).toContain('path === "/downloads/Hollow-macOS.dmg"');
    expect(html).toContain('path === "/downloads/Hollow-macOS.zip"');
    expect(html).toMatch(/<body>\s*<!-- Google Tag Manager \(noscript\) -->/);
    expect(html).toContain(
      `https://www.googletagmanager.com/ns.html?id=${GTM_CONTAINER_ID}`
    );
    expect(ensureGoogleTag(html)).toBe(html);

    const withShell = ensureGoogleTag(homepageShell);
    const head = withShell.slice(
      withShell.indexOf("<head"),
      withShell.indexOf("</head>")
    );
    expect(head.indexOf('charset="UTF-8"')).toBeLessThan(
      head.indexOf("googletagmanager.com/gtm.js")
    );
    expect(head.indexOf("googletagmanager.com/gtm.js")).toBeLessThan(
      head.indexOf("<title")
    );
    expect(withShell).toContain(GTM_HEAD_SNIPPET);
    expect(withShell).toContain(GTM_NOSCRIPT_SNIPPET);
    expect(withShell).toMatch(
      /<body>\s*<!-- Google Tag Manager \(noscript\) -->/
    );
    expect(ensureGoogleTag(withShell)).toBe(withShell);
  });

  it("strips the orders query before the pixel and Google tag can see session_id", () => {
    const bare = `<!doctype html><html lang="en"><head><meta charset="UTF-8" /><title>T</title></head><body><div id="root"></div></body></html>`;
    const html = applyRouteHtml(bare, routeSeo("/orders"));
    const stripAt = html.indexOf("hollow-orders-url-strip");
    const gtmAt = html.indexOf("googletagmanager.com/gtm.js");
    const pixelAt = html.indexOf("fbq('track', 'PageView')");
    expect(stripAt).toBeGreaterThan(-1);
    expect(stripAt).toBeLessThan(gtmAt);
    expect(stripAt).toBeLessThan(pixelAt);
    expect(html).toContain("hollow-checkout-session");
    expect(html).toContain('path !== "/orders"');
  });

  it("includes the Google Tag Manager container on public routes and 404s", async () => {
    const paths = [
      "/",
      "/terms",
      "/privacy",
      "/antidetect-browser-for-mac",
      "/orders",
      "/this-page-does-not-exist-gtm",
    ];
    for (const path of paths) {
      const res = await get(path);
      if (path.startsWith("/this-page")) expect(res.status).toBe(404);
      else expect(res.status).toBe(200);
      const body = await res.text();
      expect(body).toContain(GTM_CONTAINER_ID);
      expect(body).toContain("https://www.googletagmanager.com/gtm.js");
      expect(body).toContain("gtm.start");
      expect(body).toContain("function gtag()");
      expect(body.match(/function gtag\(\)/g)).toHaveLength(1);
      expect(body).toContain(
        `https://www.googletagmanager.com/gtag/js?id=${GOOGLE_ADS_ID}`
      );
      expect(body.match(/gtag\/js\?id=/g)).toHaveLength(1);
      expect(body).toContain(`gtag('config', '${GOOGLE_ADS_ID}')`);
      expect(body).toContain(`send_to: "${GOOGLE_ADS_CONVERSION_SEND_TO}"`);
      expect(body.match(/send_to:/g)).toHaveLength(1);
      expect(body).toContain(MAC_DOWNLOAD_EVENT);
      expect(body).toContain(
        `https://www.googletagmanager.com/ns.html?id=${GTM_CONTAINER_ID}`
      );
      expect(body.match(/googletagmanager\.com\/gtm\.js/g)).toHaveLength(1);
    }
  });

  it("includes the Meta Pixel and Facebook domain verification on public routes and 404s", async () => {
    const paths = [
      "/",
      "/terms",
      "/privacy",
      "/antidetect-browser-for-mac",
      "/this-page-does-not-exist-pixel",
    ];
    for (const path of paths) {
      const res = await get(path);
      if (path.startsWith("/this-page")) expect(res.status).toBe(404);
      else expect(res.status).toBe(200);
      const body = await res.text();
      expect(body).toContain(
        `name="facebook-domain-verification" content="${FACEBOOK_DOMAIN_VERIFICATION}"`
      );
      expect(body).toContain("connect.facebook.net/en_US/fbevents.js");
      expect(body).toContain(`fbq('init', '${META_PIXEL_ID}')`);
      expect(body).toContain("fbq('track', 'PageView')");
      expect(body).toContain(`https://www.facebook.com/tr?id=${META_PIXEL_ID}`);
      expect(body).toContain("ev=PageView");
      expect(body).toContain("<!-- Meta Pixel Code -->");
    }
  });

  it("serves a real favicon and manifest instead of the HTML shell", async () => {
    const icon = await get("/favicon.ico");
    expect(icon.status).toBe(200);
    expect(icon.headers.get("Content-Type")).toContain("image/x-icon");
    expect(await icon.text()).toBe("icon-bytes");

    const manifest = await get("/manifest.json");
    expect(manifest.status).toBe(200);
    expect(manifest.headers.get("Content-Type")).toContain(
      "application/manifest+json"
    );
    expect(await manifest.text()).toContain("Hollow");
  });
});
