import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import express from "express";
import { describe, expect, it } from "vitest";
import { applyDocumentShell, renderRouteMarkup } from "../client/src/prerender";
import { serveStatic } from "./_core/vite";
import { MAC_FAQS } from "../shared/macCopy";
import {
  FACEBOOK_DOMAIN_VERIFICATION,
  GOOGLE_ADS_CONVERSION_SEND_TO,
  GOOGLE_ADS_ID,
  GTM_CONTAINER_ID,
  INDEXABLE_PAGES,
  MAC_DOWNLOAD_EVENT,
  MAC_PAGE,
  META_PIXEL_ID,
  ORDERS_PAGE,
  PRIVACY_PAGE,
  TERMS_PAGE,
  canonicalUrl,
} from "../shared/seo";

const SHELL = `<!doctype html>
<html lang="en">
  <head>
    <title>Hollow — Browser Profiles for macOS &amp; Windows</title>
    <meta name="description" content="Configure browser profiles, user agents, fingerprint signals and cookies with Hollow for macOS and Windows." />
    <meta property="og:title" content="Hollow — Browser Profiles for macOS &amp; Windows" />
    <meta property="og:description" content="Custom user agents." />
    <meta name="twitter:title" content="Hollow — Browser Profiles for macOS &amp; Windows" />
    <meta name="twitter:description" content="Custom user agents." />
    <link rel="canonical" href="https://hollowbrowser.com/" />
  </head>
  <body>
    <div id="root"><main class="fallback"><h1>Undetectable Autonomous AI Browser</h1></main></div>
    <script type="module" src="/assets/index-test.js"></script>
  </body>
</html>
`;

describe("prerendered route HTML", () => {
  const home = renderRouteMarkup("/");
  const terms = renderRouteMarkup("/terms");
  const privacy = renderRouteMarkup("/privacy");
  const orders = renderRouteMarkup("/orders");
  const missing = renderRouteMarkup("/404");

  it("gives each real route unique body copy without executing JavaScript", () => {
    expect(home).toContain("Separate browser profiles");
    expect(home).toContain("you can actually verify");
    expect(terms).toContain("Terms of Service");
    expect(terms).toContain("Acceptable Use");
    expect(terms).not.toContain("Undetectable Autonomous");
    expect(privacy).toContain("Privacy Policy");
    expect(privacy).toContain("Zero cloud profile harvesting");
    expect(privacy).not.toContain("Undetectable Autonomous");
    expect(orders).toContain("Purchase history");
    expect(orders).toContain("not enabled");
    expect(orders).not.toContain("Undetectable Autonomous");
    expect(missing).toContain("Page not found.");
    expect(missing).not.toContain("Undetectable Autonomous");
  });

  it("writes a unique title, description, and self-referencing canonical into the shell", () => {
    const termsDoc = applyDocumentShell(SHELL, "/terms", terms);
    expect(termsDoc).toContain(`<title>${TERMS_PAGE.title}</title>`);
    expect(termsDoc).toContain(`content="${TERMS_PAGE.description}"`);
    expect(termsDoc).toContain(
      `rel="canonical" href="${canonicalUrl("/terms")}"`
    );
    expect(termsDoc).toContain("Acceptable Use");
    expect(termsDoc).not.toContain("Undetectable Autonomous");
    expect(termsDoc).toContain("/assets/index-test.js");
    expect(termsDoc).not.toContain('name="robots"');

    const privacyDoc = applyDocumentShell(SHELL, "/privacy", privacy);
    expect(privacyDoc).toContain(`<title>${PRIVACY_PAGE.title}</title>`);
    expect(privacyDoc).toContain(`href="${canonicalUrl("/privacy")}"`);
    expect(privacyDoc).not.toContain(canonicalUrl("/terms"));

    const ordersDoc = applyDocumentShell(SHELL, "/orders", orders);
    expect(ordersDoc).toContain(`<title>${ORDERS_PAGE.title}</title>`);
    expect(ordersDoc).toContain('name="robots" content="noindex, nofollow"');
    expect(ordersDoc).toContain(`href="${canonicalUrl("/orders")}"`);

    const missingDoc = applyDocumentShell(SHELL, "/404", missing);
    expect(missingDoc).toContain("<title>Page not found — Hollow</title>");
    expect(missingDoc).toContain('name="robots" content="noindex, nofollow"');
    expect(missingDoc).not.toContain('rel="canonical"');

    const homeDoc = applyDocumentShell(SHELL, "/", home);
    expect(homeDoc).toContain(
      'rel="canonical" href="https://hollowbrowser.com/"'
    );
    expect(homeDoc).toContain("you can actually verify");
    expect(homeDoc).toContain('type="application/ld+json"');
    expect(JSON.parse(jsonLd(homeDoc))["@graph"]).toEqual(
      expect.arrayContaining([
        expect.objectContaining({ "@type": "Organization" }),
        expect.objectContaining({ "@type": "WebSite" }),
        expect.objectContaining({ "@type": "SoftwareApplication" }),
      ])
    );

    const mac = renderRouteMarkup("/antidetect-browser-for-mac");
    expect(mac).toContain("Anti-detect browser for Mac");
    expect(mac).toContain("does not guarantee anonymity");
    expect(mac).toContain("does not certify stealth");
    expect(mac.match(/<h1[\s>]/g)?.length).toBe(1);
    for (const item of MAC_FAQS) {
      expect(mac).toContain(escapeHtmlText(item.q));
      for (const part of item.a.split("`")) {
        if (part) expect(mac).toContain(escapeHtmlText(part));
      }
    }
    const macDoc = applyDocumentShell(
      SHELL,
      "/antidetect-browser-for-mac",
      mac
    );
    expect(macDoc).toContain(`<title>${MAC_PAGE.title}</title>`);
    expect(macDoc).toContain(`content="${MAC_PAGE.description}"`);
    expect(macDoc).toContain(
      `rel="canonical" href="${canonicalUrl("/antidetect-browser-for-mac")}"`
    );
    expect(macDoc).not.toContain("<title>Isolated Browser Profiles");
    const macLd = JSON.parse(jsonLd(macDoc));
    const types = macLd["@graph"].map(
      (node: { "@type": string }) => node["@type"]
    );
    expect(types).toEqual(["SoftwareApplication", "FAQPage"]);
    const faq = macLd["@graph"].find(
      (node: { "@type": string }) => node["@type"] === "FAQPage"
    );
    expect(faq.mainEntity).toHaveLength(MAC_FAQS.length);
    expect(faq.mainEntity[0].acceptedAnswer.text).toBe(
      MAC_FAQS[0].a.replaceAll("`", "")
    );

    const termsLd = JSON.parse(jsonLd(termsDoc));
    expect(termsLd["@type"]).toBe("WebPage");
    const privacyLd = JSON.parse(jsonLd(privacyDoc));
    expect(privacyLd["@type"]).toBe("WebPage");
    expect(privacyLd.url).not.toBe(termsLd.url);
  });

  it("replaces the entire #root even when the shell already has nested divs", () => {
    const nestedShell = `<!doctype html>
<html lang="en">
  <head>
    <title>Hollow — Isolated Browser Profiles for macOS</title>
  </head>
  <body>
    <div id="root"><div id="top" class="site"><h1>Your browser.</h1></div></div>
    <script type="module" src="/assets/index-test.js"></script>
  </body>
</html>
`;
    const terms = renderRouteMarkup("/terms");
    const termsDoc = applyDocumentShell(nestedShell, "/terms", terms);
    expect(termsDoc).toContain("Terms of Service");
    expect(termsDoc).not.toContain("Your browser.");
    expect(termsDoc).toContain("/assets/index-test.js");
    const mac = renderRouteMarkup("/antidetect-browser-for-mac");
    const macDoc = applyDocumentShell(
      nestedShell,
      "/antidetect-browser-for-mac",
      mac
    );
    expect(macDoc).toContain("Anti-detect browser for Mac");
    expect(macDoc).not.toContain("Your browser.");
  });

  it("keeps Google Tag Manager and the macOS download event on prerendered documents", () => {
    const paths = [
      "/",
      "/terms",
      "/privacy",
      "/antidetect-browser-for-mac",
      "/orders",
      "/404",
    ] as const;
    for (const path of paths) {
      const doc = applyDocumentShell(SHELL, path, renderRouteMarkup(path));
      const head = doc.slice(doc.indexOf("<head"), doc.indexOf("</head>"));
      expect(head.indexOf("googletagmanager.com/gtm.js")).toBeGreaterThan(-1);
      expect(head.indexOf("googletagmanager.com/gtm.js")).toBeLessThan(
        head.indexOf("<title")
      );
      expect(head).toContain("function gtag()");
      expect(head.match(/function gtag\(\)/g)).toHaveLength(1);
      expect(head).toContain(
        `https://www.googletagmanager.com/gtag/js?id=${GOOGLE_ADS_ID}`
      );
      expect(head.match(/gtag\/js\?id=/g)).toHaveLength(1);
      expect(head).toContain(`gtag('config', '${GOOGLE_ADS_ID}')`);
      expect(head).toContain(`send_to: "${GOOGLE_ADS_CONVERSION_SEND_TO}"`);
      expect(head).toContain("gtm.start");
      expect(head).toContain(GTM_CONTAINER_ID);
      expect(head).toContain(MAC_DOWNLOAD_EVENT);
      expect(doc).toMatch(/<body>\s*<!-- Google Tag Manager \(noscript\) -->/);
      expect(doc).toContain(
        `https://www.googletagmanager.com/ns.html?id=${GTM_CONTAINER_ID}`
      );
      expect(doc.match(/googletagmanager\.com\/gtm\.js/g)).toHaveLength(1);
      if (path === "/" || path === "/antidetect-browser-for-mac") {
        expect(renderRouteMarkup(path)).toContain(
          'href="/downloads/Hollow-macOS.dmg"'
        );
      }
    }
  });

  it("keeps the Meta Pixel and domain verification on prerendered documents", () => {
    const paths = [
      "/",
      "/terms",
      "/privacy",
      "/antidetect-browser-for-mac",
      "/404",
    ] as const;
    for (const path of paths) {
      const doc = applyDocumentShell(SHELL, path, renderRouteMarkup(path));
      const head = doc.slice(doc.indexOf("<head"), doc.indexOf("</head>"));
      const body = doc.slice(doc.indexOf("<body"));
      expect(doc).toContain(
        `name="facebook-domain-verification" content="${FACEBOOK_DOMAIN_VERIFICATION}"`
      );
      expect(head).toContain("connect.facebook.net/en_US/fbevents.js");
      expect(head).toContain(`fbq('init', '${META_PIXEL_ID}')`);
      expect(head).toContain("fbq('track', 'PageView')");
      expect(head).not.toMatch(/<noscript>\s*<img\b/i);
      expect(body).toContain(`https://www.facebook.com/tr?id=${META_PIXEL_ID}`);
    }
  });

  it("keeps indexable titles and descriptions within the snippet limits", () => {
    for (const page of INDEXABLE_PAGES) {
      expect(page.title.length).toBeLessThanOrEqual(60);
      // The approved Mac rewrite uses a 209-character description so the
      // price, Apple silicon requirement and MCP count all appear in the
      // snippet. Other indexable routes stay within 155 characters.
      const descriptionLimit =
        page.path === "/antidetect-browser-for-mac" ? 220 : 155;
      expect(page.description.length).toBeLessThanOrEqual(descriptionLimit);
      expect(page.title.length).toBeGreaterThan(10);
      expect(page.description.length).toBeGreaterThan(50);
    }
    const titles = INDEXABLE_PAGES.map(page => page.title);
    expect(new Set(titles).size).toBe(titles.length);
  });

  it("prerenders Grok Build architecture details across /, /automation, /integrations, and /antidetect-browser-for-mac", () => {
    const homeDoc = applyDocumentShell(SHELL, "/", home);
    expect(homeDoc).toContain('id="grok-build"');
    expect(homeDoc).toContain("Grok Build");
    expect(homeDoc).toContain("Grok 4.6");
    expect(homeDoc).toContain("hollow-grok.sb");
    expect(homeDoc).toContain("GROK.md");
    expect(homeDoc).toContain("SKILL.md");

    const automationMarkup = renderRouteMarkup("/automation");
    const automationDoc = applyDocumentShell(
      SHELL,
      "/automation",
      automationMarkup
    );
    expect(automationDoc).toContain('id="grok-build"');
    expect(automationDoc).toContain(
      "Native Grok Build integration (Tier 1 ACP)"
    );
    expect(automationDoc).toContain("hollow-harness.json");
    expect(automationDoc).toContain("hollow-grok.sb");
    expect(automationDoc).toContain("GROK.md");
    expect(automationDoc).toContain("SKILL.md");

    const integrationsMarkup = renderRouteMarkup("/integrations");
    const integrationsDoc = applyDocumentShell(
      SHELL,
      "/integrations",
      integrationsMarkup
    );
    expect(integrationsDoc).toContain("Grok Build (Grok 4.6 / 4.5)");
    expect(integrationsDoc).toContain("grok agent stdio");
    expect(integrationsDoc).toContain("14-tool worker MCP");

    const macMarkup = renderRouteMarkup("/antidetect-browser-for-mac");
    const macDoc = applyDocumentShell(
      SHELL,
      "/antidetect-browser-for-mac",
      macMarkup
    );
    expect(macDoc).toContain("Grok Build");
    expect(macDoc).toContain("grok_workspace");
    expect(macDoc).toContain("GROK.md");
  });
});

function escapeHtmlText(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll("'", "&#x27;");
}

function jsonLd(html: string): string {
  const match = html.match(
    /<script type="application\/ld\+json" id="hollow-jsonld">([\s\S]*?)<\/script>/
  );
  if (!match) throw new Error("missing JSON-LD");
  return match[1];
}

describe("static server routes", () => {
  it("serves prerendered HTML and returns 404 for unknown paths", async () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "hollow-site-"));
    fs.writeFileSync(
      path.join(dir, "index.html"),
      "<title>Home</title><h1>Home</h1>"
    );
    fs.mkdirSync(path.join(dir, "terms"));
    fs.writeFileSync(
      path.join(dir, "terms", "index.html"),
      "<title>Terms</title>"
    );
    fs.writeFileSync(path.join(dir, "404.html"), "<title>Missing</title>");
    fs.writeFileSync(path.join(dir, "robots.txt"), "User-agent: *\n");
    fs.writeFileSync(
      path.join(dir, "_headers"),
      "/*\n  X-Frame-Options: DENY\n"
    );

    const app = express();
    serveStatic(app, dir);
    const server = app.listen(0);
    await new Promise<void>(resolve => server.once("listening", resolve));
    const port = (server.address() as { port: number }).port;
    try {
      const home = await fetch(`http://127.0.0.1:${port}/`);
      expect(home.status).toBe(200);
      expect(await home.text()).toContain("<title>Home</title>");

      const terms = await fetch(`http://127.0.0.1:${port}/terms`);
      expect(terms.status).toBe(200);
      expect(await terms.text()).toContain("<title>Terms</title>");

      const macAlias = await fetch(`http://127.0.0.1:${port}/mac?from=nav`, {
        redirect: "manual",
      });
      expect(macAlias.status).toBe(301);
      expect(macAlias.headers.get("location")).toContain(
        "/antidetect-browser-for-mac?from=nav"
      );

      const blog = await fetch(`http://127.0.0.1:${port}/blog`);
      expect(blog.status).toBe(404);
      expect(blog.headers.get("x-robots-tag")).toBe("noindex, nofollow");
      expect(await blog.text()).toContain("<title>Missing</title>");

      const literal = await fetch(`http://127.0.0.1:${port}/404`);
      expect(literal.status).toBe(404);

      const robots = await fetch(`http://127.0.0.1:${port}/robots.txt`);
      expect(robots.status).toBe(200);
      expect(robots.headers.get("content-type")).toContain("text/plain");

      const hidden = await fetch(`http://127.0.0.1:${port}/_headers`);
      expect(hidden.status).toBe(404);
      expect(await hidden.text()).toBe("Not Found");
    } finally {
      await new Promise<void>(resolve => server.close(() => resolve()));
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
});
