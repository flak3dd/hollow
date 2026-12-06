import { MAC_FAQS } from "./macCopy";
import {
  PRODUCT_PAGES,
  productPageFor,
  type ProductPageCopy,
  type ProductPageKind,
} from "./productPages";

export const SITE_ORIGIN = "https://hollowbrowser.com";
export const META_PIXEL_ID = "2185965598683269";
export const FACEBOOK_DOMAIN_VERIFICATION = "jwm1nnehlo3f94e3zsneq61mj2d8bg";
/** Google Tag Manager container for hollowbrowser.com (Google Ads / gtag). */
export const GTM_CONTAINER_ID = "GTM-KDWF33G2";
/** dataLayer event fired when a Hollow-macOS.dmg download link is clicked. */
export const MAC_DOWNLOAD_EVENT = "hollow_download";
/** Google Ads account loaded directly via gtag.js, alongside the GTM container. */
export const GOOGLE_ADS_ID = "AW-18594227848";
/** Download conversion sent on the same click as MAC_DOWNLOAD_EVENT. */
export const GOOGLE_ADS_CONVERSION_SEND_TO =
  "AW-18594227848/ZfaOCN-o-cIdEIjNtaJF";

export const CANONICAL_ORIGIN = SITE_ORIGIN;
export const CANONICAL_HOST = "hollowbrowser.com";
export const MAC_PATH = "/antidetect-browser-for-mac";
/** `/mac` and `/macos` permanently redirect to the Mac landing page. */
export const MAC_ALIAS_PATHS = ["/mac", "/macos"] as const;

export const OG_IMAGE_PATH = "/og-image.png";
export const OG_IMAGE_WIDTH = 1200;
export const OG_IMAGE_HEIGHT = 630;
export const OG_IMAGE_TYPE = "image/png";
export const OG_IMAGE_ALT = "Hollow — Isolated Browser Profiles for macOS";

export type RouteKind =
  | "home"
  | "terms"
  | "privacy"
  | "orders"
  | "mac"
  | "product"
  | "notfound";

export interface RouteSeo {
  path: string;
  kind: RouteKind;
  title: string;
  description: string;
  h1: string;
  canonical: string | null;
  indexable: boolean;
  jsonLd: unknown | null;
  fallbackMain: string;
}

export const PRODUCT_PATHS = [
  "/automation",
  "/integrations",
  "/self-host",
  "/download",
  "/pricing",
] as const satisfies readonly `/${ProductPageKind}`[];

export const INDEXABLE_PATHS = [
  "/",
  ...PRODUCT_PATHS,
  "/terms",
  "/privacy",
  MAC_PATH,
] as const;

const HOME_TITLE = "Hollow — Isolated Browser Profiles for macOS";
const HOME_DESCRIPTION =
  "Run isolated Mac browser profiles with Chrome 146 presets, a 53-check audit, proxies, native Grok Build agents, a 4-tier harness, and 76 MCP tools.";

export const homepageJsonLd = {
  "@context": "https://schema.org",
  "@graph": [
    {
      "@type": "Organization",
      "@id": `${SITE_ORIGIN}/#organization`,
      name: "Hollow",
      url: `${SITE_ORIGIN}/`,
      logo: `${SITE_ORIGIN}/icon-512.png`,
    },
    {
      "@type": "WebSite",
      "@id": `${SITE_ORIGIN}/#website`,
      name: "Hollow",
      url: `${SITE_ORIGIN}/`,
      description: HOME_DESCRIPTION,
      publisher: { "@id": `${SITE_ORIGIN}/#organization` },
    },
    {
      "@type": "SoftwareApplication",
      "@id": `${SITE_ORIGIN}/#software`,
      name: "Hollow",
      description: HOME_DESCRIPTION,
      url: `${SITE_ORIGIN}/`,
      applicationCategory: "UtilitiesApplication",
      operatingSystem: "macOS",
      downloadUrl: `${SITE_ORIGIN}/downloads/Hollow-macOS.dmg`,
      image: `${SITE_ORIGIN}${OG_IMAGE_PATH}`,
      publisher: { "@id": `${SITE_ORIGIN}/#organization` },
    },
  ],
};

const HOME_FALLBACK = `<main class="fallback">
        <a href="#inside">Hollow</a>
        <h1>Separate browser profiles you can actually verify.</h1>
        <p>
          Hollow gives your Mac separate browser profiles—each with its own
          Chrome 146 device preset, optional Hollow Engine build, proxy, and
          encrypted cookies—plus native Grok Build (Grok 4.6 and 4.5 over ACP),
          a four-tier AI harness, and 76 MCP tools. A 7-day trial needs no card.
          A Windows client and an iOS companion are in preview.
        </p>
        <nav>
          <a href="#inside">Inside Hollow</a> ·
          <a href="#grok-build">Grok Build</a> ·
          <a href="/automation">Automation</a> ·
          <a href="/integrations">Integrations</a> ·
          <a href="/self-host">Self-host</a> ·
          <a href="/pricing">Pricing</a> ·
          <a href="/download">Download</a>
        </nav>
        <section id="grok-build">
          <h2>Native Grok Build integration (Tier 1 ACP)</h2>
          <p>
            Run xAI Grok Build (grok agent stdio) inside a macOS Seatbelt
            sandbox (hollow-grok.sb) per profile, with xAI OAuth sign-in for
            Grok 4.6 and Grok 4.5, persistent GROK.md memory, read-only SKILL.md
            playbooks, Plan Mode step approval, and a 14-tool worker MCP fence.
          </p>
        </section>
        <section id="inside">
          <h2>A closer look at Hollow for macOS</h2>
          <img
            src="/manus-storage/screen-workspace-light.webp"
            alt="Hollow on macOS in light mode using sample data"
          />
          <p>
            Screenshots show the real Hollow Mac app using sample data.
          </p>
        </section>
        <section id="profile-settings">
          <h2>Profile settings</h2>
          <img
            src="/manus-storage/screen-profile-browser.webp"
            alt="Hollow Profile Settings Device tab showing 48 Chrome 146 presets and hardware controls"
          />
          <p>
            Pick from 48 Chrome 146 device presets or the optional Hollow Engine
            build, adjust CPU, memory, WebGL, and user-agent settings, lock a
            proxy to each profile, import encrypted cookies, and run a quick
            health check before you browse.
          </p>
        </section>
        <section id="automation">
          <h2>Built-in AI agents, MCP &amp; local API</h2>
          <img
            src="/manus-storage/screen-profile-agent.webp"
            alt="Hollow macOS Profile Agent running live"
          />
          <p>
            Run multi-step tasks inside any profile. Hollow tries a recorded
            playbook, then native Tier 1 Grok Build (Grok 4.6 and 4.5 over ACP
            in a Seatbelt-fenced grok_workspace), then Claude, Codex, or
            OpenCode, then your own model (Ollama, vLLM, LM Studio, OpenRouter,
            or OpenAI). Connect Claude Desktop, Cursor, or Codex with 76 MCP
            tools (hollow-mcp), or script everything over the local API
            (127.0.0.1:8787).
          </p>
        </section>
        <section id="availability">
          <h2>Availability</h2>
          <p>
            <a href="/downloads/Hollow-macOS.dmg"
              >Download for macOS (.dmg)</a
            >: for Macs with Apple silicon (M1 or later). The app is Developer
            ID signed but not yet notarized, so choose Open Anyway on first
            launch. Windows is a developer preview built from source, and the
            iOS companion pairs over an HTTPS tunnel; neither is on sale.
          </p>
          <p>
            Hollow is US$9.99 a month through Stripe Checkout (plus any local
            tax calculated at checkout), and you get your Access Key right after
            payment.
          </p>
        </section>
        <footer>
          <p>
            <a href="/terms">Terms of Service</a> ·
            <a href="/privacy">Privacy Policy</a>
          </p>
        </footer>
      </main>`;

const TERMS_FALLBACK = `<main class="fallback">
        <p><a href="/">Hollow</a></p>
        <h1>Terms of Service.</h1>
        <p>
          These Terms of Service (&ldquo;Terms&rdquo;) govern your access to
          <a href="https://hollowbrowser.com">hollowbrowser.com</a>, software
          downloads, subscriptions, and the Hollow desktop application for
          macOS, with Windows coming later (collectively, the
          &ldquo;Service&rdquo;).
        </p>
        <p>Effective: November 23, 2026.</p>
        <nav aria-label="Terms sections">
          <ul>
            <li>Acceptance</li>
            <li>The Service</li>
            <li>Accounts &amp; Keys</li>
            <li>Pricing &amp; Billing</li>
            <li>License</li>
            <li>Acceptable Use</li>
            <li>Third-Party Services</li>
            <li>Local Data</li>
            <li>Intellectual Property</li>
            <li>Disclaimers</li>
            <li>Liability</li>
            <li>Termination</li>
            <li>Changes &amp; Contact</li>
          </ul>
        </nav>
        <p>Questions: <a href="mailto:support@hollowbrowser.com">support@hollowbrowser.com</a>.</p>
        <footer>
          <p>
            <a href="/">Home</a> ·
            <a href="/privacy">Privacy Policy</a>
          </p>
        </footer>
      </main>`;

const PRIVACY_FALLBACK = `<main class="fallback">
        <p><a href="/">Hollow</a></p>
        <h1>Privacy Policy.</h1>
        <p>
          Hollow is built around a strict local-first architecture. This
          Privacy Policy explains what stays on your device, what limited
          information is processed when you visit
          <a href="https://hollowbrowser.com">hollowbrowser.com</a> or
          purchase a subscription, and the rights you have over your data.
        </p>
        <p>Effective: November 25, 2026.</p>
        <nav aria-label="Privacy sections">
          <ul>
            <li>Scope</li>
            <li>What Stays Local</li>
            <li>Website Data</li>
            <li>Third Parties</li>
            <li>How We Use Data</li>
            <li>Cookies</li>
            <li>Meta Pixel</li>
            <li>Data Sharing</li>
            <li>Retention</li>
            <li>Your Rights</li>
            <li>Security</li>
            <li>Children</li>
            <li>Contact</li>
          </ul>
        </nav>
        <p>Questions: <a href="mailto:privacy@hollowbrowser.com">privacy@hollowbrowser.com</a>.</p>
        <footer>
          <p>
            <a href="/">Home</a> ·
            <a href="/terms">Terms of Service</a>
          </p>
        </footer>
      </main>`;

const ORDERS_FALLBACK = `<main class="fallback">
        <p><a href="/">Hollow</a></p>
        <h1>Purchase history.</h1>
        <p>
          Your confirmed Hollow subscription and Access Key appear here once
          payment is verified by Stripe. A browser redirect alone is not payment
          confirmation. Account sign-in is not enabled yet.
        </p>
        <p><a href="/">Back to Hollow</a></p>
      </main>`;

const NOTFOUND_FALLBACK = `<main class="fallback">
        <p><a href="/">Hollow</a></p>
        <h1>Page not found.</h1>
        <p>The page you are looking for doesn&rsquo;t exist. It may have been moved or deleted.</p>
        <p><a href="/">Back to Hollow</a></p>
      </main>`;

const MAC_TITLE = "Anti-detect browser for Mac | Hollow";
const MAC_DESCRIPTION =
  "Hollow is a Mac anti-detect browser for Apple silicon (macOS 14+): unlimited separate profiles on your disk, a 53-check coherence audit, a four-tier AI harness, and 76 MCP tools. 7-day trial, then US$9.99 a month.";

const MAC_FALLBACK = `<main class="fallback">
        <p><a href="/">Hollow</a></p>
        <h1>Anti-detect browser for Mac</h1>
        <p>
          Hollow is an anti-detect browser made for Apple silicon Macs:
          unlimited separate profiles with device and proxy controls, an
          optional Hollow Engine build, a four-tier AI harness, and 76 MCP
          tools. Start a 7-day trial with no card, then US$9.99 a month.
        </p>
        <p><a href="/downloads/Hollow-macOS.dmg">Download for macOS</a></p>
        <p><a href="/">Back to Hollow</a></p>
      </main>`;

const HOME_SEO: RouteSeo = {
  path: "/",
  kind: "home",
  title: HOME_TITLE,
  description: HOME_DESCRIPTION,
  h1: "Separate browser profiles you can actually verify.",
  canonical: `${SITE_ORIGIN}/`,
  indexable: true,
  jsonLd: homepageJsonLd,
  fallbackMain: HOME_FALLBACK,
};

const TERMS_SEO: RouteSeo = {
  path: "/terms",
  kind: "terms",
  title: "Terms of Service — Hollow",
  description:
    "Terms of Service governing access to hollowbrowser.com, software downloads, subscriptions, and the Hollow desktop application.",
  h1: "Terms of Service.",
  canonical: `${SITE_ORIGIN}/terms`,
  indexable: true,
  jsonLd: null,
  fallbackMain: TERMS_FALLBACK,
};

const PRIVACY_SEO: RouteSeo = {
  path: "/privacy",
  kind: "privacy",
  title: "Privacy Policy — Hollow",
  description:
    "Hollow’s Privacy Policy explains what stays on your device, what the website processes when you visit or subscribe, and the rights you have over your data.",
  h1: "Privacy Policy.",
  canonical: `${SITE_ORIGIN}/privacy`,
  indexable: true,
  jsonLd: null,
  fallbackMain: PRIVACY_FALLBACK,
};

const MAC_SEO: RouteSeo = {
  path: MAC_PATH,
  kind: "mac",
  title: MAC_TITLE,
  description: MAC_DESCRIPTION,
  h1: "Anti-detect browser for Mac",
  canonical: `${SITE_ORIGIN}${MAC_PATH}`,
  indexable: true,
  jsonLd: null, // filled below after macJsonLd() is defined
  fallbackMain: MAC_FALLBACK,
};

const ORDERS_SEO: RouteSeo = {
  path: "/orders",
  kind: "orders",
  title: "Purchase history — Hollow",
  description:
    "Purchase history for your Hollow account. Confirmed purchases will appear here. A checkout return is not payment confirmation.",
  h1: "Purchase history.",
  canonical: `${SITE_ORIGIN}/orders`,
  indexable: false,
  jsonLd: null,
  fallbackMain: ORDERS_FALLBACK,
};

function fallbackInline(text: string): string {
  return text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replace(/`([^`]+)`/g, "<code>$1</code>");
}

/** Static HTML for crawlers and no-JS visitors, built from the same copy as the page. */
function productFallback(page: ProductPageCopy): string {
  const parts: string[] = [
    `<main class="fallback">`,
    `        <p><a href="/">Hollow</a></p>`,
    `        <h1>${fallbackInline(page.h1)}</h1>`,
    ...page.lead.map(p => `        <p>${fallbackInline(p)}</p>`),
  ];
  for (const section of page.sections) {
    parts.push(`        <section id="${section.id}">`);
    parts.push(`          <h2>${fallbackInline(section.heading)}</h2>`);
    for (const p of section.paragraphs ?? []) {
      parts.push(`          <p>${fallbackInline(p)}</p>`);
    }
    const items = [...(section.steps ?? []), ...(section.bullets ?? [])];
    if (items.length) {
      parts.push(
        `          <ul>${items.map(i => `<li>${fallbackInline(i)}</li>`).join("")}</ul>`
      );
    }
    if (section.table) {
      parts.push(
        `          <ul>${section.table.rows
          .map(r => `<li>${r.map(fallbackInline).join(" — ")}</li>`)
          .join("")}</ul>`
      );
    }
    parts.push(`        </section>`);
  }
  parts.push(
    `        <p><a href="/downloads/Hollow-macOS.dmg">Download for macOS</a> · <a href="/pricing">Pricing</a> · <a href="/">Back to Hollow</a></p>`,
    `      </main>`
  );
  return parts.join("\n");
}

function productSeo(page: ProductPageCopy): RouteSeo {
  return {
    path: page.path,
    kind: "product",
    title: page.title,
    description: page.description,
    h1: page.h1,
    canonical: `${SITE_ORIGIN}${page.path}`,
    indexable: true,
    jsonLd: null, // filled below after webPageLd() is defined
    fallbackMain: productFallback(page),
  };
}

const PRODUCT_SEO_BY_PATH = new Map<string, RouteSeo>(
  PRODUCT_PAGES.map(page => [page.path, productSeo(page)])
);

const NOTFOUND_SEO: RouteSeo = {
  path: "/404",
  kind: "notfound",
  title: "Page not found — Hollow",
  description: "This page was not found on hollowbrowser.com.",
  h1: "Page not found.",
  canonical: null,
  indexable: false,
  jsonLd: null,
  fallbackMain: NOTFOUND_FALLBACK,
};

export function normalizePathname(pathname: string): string {
  let path = pathname || "/";
  try {
    path = decodeURIComponent(path);
  } catch {
    // keep the raw path if it is not valid URI encoding
  }
  const q = path.indexOf("?");
  if (q !== -1) path = path.slice(0, q);
  const h = path.indexOf("#");
  if (h !== -1) path = path.slice(0, h);
  if (path.length > 1) path = path.replace(/\/+$/, "");
  return path === "" ? "/" : path;
}

export function absoluteUrl(path: string): string {
  if (path.startsWith("http://") || path.startsWith("https://")) return path;
  const suffix = path.startsWith("/") ? path : `/${path}`;
  return `${SITE_ORIGIN}${suffix}`;
}

export function robotsTxt(): string {
  return [
    "User-agent: *",
    "Allow: /",
    "Disallow: /api/",
    "Disallow: /orders",
    "Disallow: /downloads/",
    "",
    `Sitemap: ${SITE_ORIGIN}/sitemap.xml`,
    "",
  ].join("\n");
}

export function sitemapXml(): string {
  const urls = INDEXABLE_PATHS.map(path => {
    const loc = path === "/" ? `${SITE_ORIGIN}/` : `${SITE_ORIGIN}${path}`;
    return `  <url>\n    <loc>${loc}</loc>\n  </url>`;
  });
  return [
    '<?xml version="1.0" encoding="UTF-8"?>',
    '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">',
    ...urls,
    "</urlset>",
    "",
  ].join("\n");
}

export function routeSeo(pathname: string): RouteSeo {
  const path = normalizePathname(pathname);
  if (path === "/") return HOME_SEO;
  if (path === "/terms") return TERMS_SEO;
  if (path === "/privacy") return PRIVACY_SEO;
  if (path === MAC_PATH) return MAC_SEO;
  if (path === "/orders") return ORDERS_SEO;
  const product = PRODUCT_SEO_BY_PATH.get(path);
  if (product) return product;
  return NOTFOUND_SEO;
}

export function isDocumentPath(pathname: string): boolean {
  const path = normalizePathname(pathname);
  if (path.startsWith("/api/") || path === "/api") return false;
  if (path.startsWith("/downloads/") || path === "/downloads") return false;
  if (/\.[a-z0-9]+$/i.test(path)) return false;
  return true;
}

export const PRERENDER_PATHS = [
  "/",
  ...PRODUCT_PATHS,
  "/terms",
  "/privacy",
  MAC_PATH,
  "/orders",
] as const;

function escapeAttr(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll('"', "&quot;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;");
}

function escapeHtml(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;");
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function insertBeforeHeadClose(html: string, snippet: string): string {
  if (/<\/head>/i.test(html)) {
    return html.replace(/<\/head>/i, `    ${snippet}\n  </head>`);
  }
  return snippet + html;
}

function upsertTitle(html: string, title: string): string {
  const tag = `<title>${escapeHtml(title)}</title>`;
  if (/<title\b[^>]*>[\s\S]*?<\/title>/i.test(html)) {
    return html.replace(/<title\b[^>]*>[\s\S]*?<\/title>/i, tag);
  }
  return insertBeforeHeadClose(html, tag);
}

function metaTag(
  attr: "name" | "property",
  key: string,
  content: string
): string {
  return `<meta ${attr}="${key}" content="${escapeAttr(content)}" />`;
}

function upsertMeta(
  html: string,
  attr: "name" | "property",
  key: string,
  content: string
): string {
  const keyRe = escapeRegExp(key);
  const re = new RegExp(
    `<meta\\s+[^>]*(?:${attr}=["']${keyRe}["'][^>]*content=["'][^"']*["']|content=["'][^"']*["'][^>]*${attr}=["']${keyRe}["'])[^>]*\\/?>`,
    "i"
  );
  const tag = metaTag(attr, key, content);
  if (re.test(html)) return html.replace(re, tag);
  return insertBeforeHeadClose(html, tag);
}

function removeMeta(
  html: string,
  attr: "name" | "property",
  key: string
): string {
  const keyRe = escapeRegExp(key);
  const re = new RegExp(
    `\\s*<meta\\s+[^>]*(?:${attr}=["']${keyRe}["'][^>]*|[^>]*${attr}=["']${keyRe}["'][^>]*)\\/?>`,
    "gi"
  );
  return html.replace(re, "");
}

function upsertLink(
  html: string,
  rel: string,
  href: string,
  extras?: Record<string, string>
): string {
  const extra = extras
    ? Object.entries(extras)
        .map(([k, v]) => ` ${k}="${escapeAttr(v)}"`)
        .join("")
    : "";
  const tag = `<link rel="${rel}" href="${escapeAttr(href)}"${extra} />`;
  const re = new RegExp(
    `<link\\s+[^>]*rel=["']${escapeRegExp(rel)}["'][^>]*\\/?>`,
    "i"
  );
  if (re.test(html)) return html.replace(re, tag);
  return insertBeforeHeadClose(html, tag);
}

function upsertJsonLd(html: string, data: unknown | null): string {
  const re =
    /<script\s+type=["']application\/ld\+json["']>\s*[\s\S]*?<\/script>/i;
  if (data == null) {
    return html.replace(re, "");
  }
  const json = JSON.stringify(data).replaceAll("<", "\\u003c");
  const tag = `<script type="application/ld+json">${json}</script>`;
  if (re.test(html)) return html.replace(re, tag);
  return insertBeforeHeadClose(html, tag);
}

function replaceFallbackMain(html: string, main: string): string {
  if (/<main class="fallback">[\s\S]*?<\/main>/i.test(html)) {
    return html.replace(/<main class="fallback">[\s\S]*?<\/main>/i, main);
  }
  return html;
}

export function looksLikeHtmlDocument(html: string): boolean {
  return /<html[\s>]/i.test(html) && /<head[\s>]/i.test(html);
}

export const META_PIXEL_SNIPPET = `<!-- Meta Pixel Code -->
<script>
!function(f,b,e,v,n,t,s)
{if(f.fbq)return;n=f.fbq=function(){n.callMethod?
n.callMethod.apply(n,arguments):n.queue.push(arguments)};
if(!f._fbq)f._fbq=n;n.push=n;n.loaded=!0;n.version='2.0';
n.queue=[];t=b.createElement(e);t.async=!0;
t.src=v;s=b.getElementsByTagName(e)[0];
s.parentNode.insertBefore(t,s)}(window, document,'script',
'https://connect.facebook.net/en_US/fbevents.js');
fbq('init', '${META_PIXEL_ID}');
fbq('track', 'PageView');
</script>
<!-- End Meta Pixel Code -->`;

export const META_PIXEL_NOSCRIPT_SNIPPET = `<!-- Meta Pixel Code (noscript) -->
<noscript><img height="1" width="1" style="display:none"
src="https://www.facebook.com/tr?id=${META_PIXEL_ID}&ev=PageView&noscript=1"
/></noscript>
<!-- End Meta Pixel Code (noscript) -->`;

function insertBeforeBodyClose(html: string, snippet: string): string {
  if (!/<\/body>/i.test(html)) return html;
  return html.replace(/<\/body>/i, match => `    ${snippet}\n  ${match}`);
}

/** Ensure the domain-verification meta and Meta Pixel survive prerender and worker injection. */
export function ensureFacebookTags(html: string): string {
  if (!looksLikeHtmlDocument(html)) return html;
  let out = upsertMeta(
    html,
    "name",
    "facebook-domain-verification",
    FACEBOOK_DOMAIN_VERIFICATION
  );
  if (!out.includes("connect.facebook.net/en_US/fbevents.js")) {
    out = insertBeforeHeadClose(out, META_PIXEL_SNIPPET);
  }
  if (!out.includes(`facebook.com/tr?id=${META_PIXEL_ID}`)) {
    out = insertBeforeBodyClose(out, META_PIXEL_NOSCRIPT_SNIPPET);
  }
  return out;
}

/**
 * One gtag stub, then gtag.js for the Google Ads ID, then the GTM container.
 * The click listener records hollow_download and sends the Ads conversion
 * with a beacon on Hollow-macOS.dmg / Hollow-macOS.zip / /downloads/mac links.
 * It does not call preventDefault, so the download starts even if the conversion
 * request is slow or blocked.
 * Installed by ensureGoogleTag from the Vite HTML transform, prerender, and worker.
 */
export const GTM_HEAD_SNIPPET = `<!-- Google tag (gtag.js) -->
<script async src="https://www.googletagmanager.com/gtag/js?id=${GOOGLE_ADS_ID}"></script>
<script>
window.dataLayer = window.dataLayer || [];
function gtag(){dataLayer.push(arguments);}
gtag('js', new Date());
gtag('config', '${GOOGLE_ADS_ID}');
</script>
<!-- Google Tag Manager -->
<script>(function(w,d,s,l,i){w[l]=w[l]||[];w[l].push({'gtm.start':
new Date().getTime(),event:'gtm.js'});var f=d.getElementsByTagName(s)[0],
j=d.createElement(s),dl=l!='dataLayer'?'&l='+l:'';j.async=true;j.src=
'https://www.googletagmanager.com/gtm.js?id='+i+dl;f.parentNode.insertBefore(j,f);
})(window,document,'script','dataLayer','${GTM_CONTAINER_ID}');</script>
<!-- End Google Tag Manager -->
<script>
document.addEventListener("click", function (event) {
  var node = event.target;
  while (node && node !== document) {
    if (node.tagName === "A") {
      var href = node.getAttribute("href") || "";
      var path = href.split("#")[0].split("?")[0];
      if (
        path === "/downloads/Hollow-macOS.dmg" ||
        path === "${SITE_ORIGIN}/downloads/Hollow-macOS.dmg" ||
        path === "/downloads/Hollow-macOS.zip" ||
        path === "${SITE_ORIGIN}/downloads/Hollow-macOS.zip" ||
        path === "/downloads/mac"
      ) {
        window.dataLayer = window.dataLayer || [];
        window.dataLayer.push({ event: "${MAC_DOWNLOAD_EVENT}", platform: "macos" });
        if (typeof window.gtag === "function") {
          window.gtag("event", "conversion", {
            send_to: "${GOOGLE_ADS_CONVERSION_SEND_TO}",
            transport_type: "beacon"
          });
        }
      }
      break;
    }
    node = node.parentNode;
  }
});
</script>`;

export const GTM_NOSCRIPT_SNIPPET = `<!-- Google Tag Manager (noscript) -->
<noscript><iframe src="https://www.googletagmanager.com/ns.html?id=${GTM_CONTAINER_ID}"
height="0" width="0" style="display:none;visibility:hidden"></iframe></noscript>
<!-- End Google Tag Manager (noscript) -->`;

function insertHighInHead(html: string, snippet: string): string {
  const charset = html.match(/<meta\s+charset\s*=\s*["'][^"']+["']\s*\/?>/i);
  if (charset && charset.index !== undefined) {
    const at = charset.index + charset[0].length;
    return `${html.slice(0, at)}\n    ${snippet}\n${html.slice(at)}`;
  }
  return html.replace(/<head\b[^>]*>/i, match => `${match}\n    ${snippet}\n`);
}

/** Runs before the pixel and GTM so /orders PageView does not include session_id. */
export const ORDERS_URL_STRIP_SNIPPET = `<!-- hollow-orders-url-strip -->
<script>
(function () {
  try {
    var url = new URL(location.href);
    var path = url.pathname.replace(/\\/$/, "") || "/";
    if (path !== "/orders") return;
    var sessionId = url.searchParams.get("session_id");
    var checkout = url.searchParams.get("checkout");
    if (sessionId) sessionStorage.setItem("hollow-checkout-session", sessionId);
    if (checkout) sessionStorage.setItem("hollow-checkout-state", checkout);
    if (url.search) history.replaceState(null, "", url.pathname);
  } catch (e) {}
})();
</script>`;

export function ensureOrdersUrlStrip(html: string): string {
  if (!looksLikeHtmlDocument(html)) return html;
  if (html.includes("hollow-orders-url-strip")) return html;
  return insertHighInHead(html, ORDERS_URL_STRIP_SNIPPET);
}

function insertAfterBodyOpen(html: string, snippet: string): string {
  if (!/<body\b[^>]*>/i.test(html)) return html;
  return html.replace(/<body\b[^>]*>/i, match => `${match}\n    ${snippet}\n`);
}

/** Install GTM once, as high in <head> as the charset declaration allows. */
export function ensureGoogleTag(html: string): string {
  if (!looksLikeHtmlDocument(html)) return html;
  let out = html;
  if (!out.includes("googletagmanager.com/gtm.js")) {
    out = insertHighInHead(out, GTM_HEAD_SNIPPET);
  }
  if (!out.includes("googletagmanager.com/ns.html")) {
    out = insertAfterBodyOpen(out, GTM_NOSCRIPT_SNIPPET);
  }
  return out;
}

export function applyRouteHtml(html: string, meta: RouteSeo): string {
  if (!looksLikeHtmlDocument(html)) return html;

  let out = html;
  out = upsertTitle(out, meta.title);
  out = upsertMeta(out, "name", "description", meta.description);
  out = upsertMeta(out, "property", "og:type", "website");
  out = upsertMeta(out, "property", "og:site_name", "Hollow");
  out = upsertMeta(out, "property", "og:title", meta.title);
  out = upsertMeta(out, "property", "og:description", meta.description);
  out = upsertMeta(out, "property", "og:image", absoluteUrl(OG_IMAGE_PATH));
  out = upsertMeta(out, "property", "og:image:width", String(OG_IMAGE_WIDTH));
  out = upsertMeta(out, "property", "og:image:height", String(OG_IMAGE_HEIGHT));
  out = upsertMeta(out, "property", "og:image:type", OG_IMAGE_TYPE);
  out = upsertMeta(out, "property", "og:image:alt", OG_IMAGE_ALT);
  out = upsertMeta(out, "name", "twitter:card", "summary_large_image");
  out = upsertMeta(out, "name", "twitter:title", meta.title);
  out = upsertMeta(out, "name", "twitter:description", meta.description);
  out = upsertMeta(out, "name", "twitter:image", absoluteUrl(OG_IMAGE_PATH));
  out = upsertMeta(out, "name", "twitter:image:alt", OG_IMAGE_ALT);

  if (meta.canonical) {
    out = upsertMeta(out, "property", "og:url", meta.canonical);
    out = upsertLink(out, "canonical", meta.canonical);
  } else {
    out = removeMeta(out, "property", "og:url");
    out = out.replace(/<link\s+[^>]*rel=["']canonical["'][^>]*\/?>/gi, "");
  }

  if (meta.indexable) {
    out = removeMeta(out, "name", "robots");
  } else {
    out = upsertMeta(out, "name", "robots", "noindex, nofollow");
  }

  out = upsertJsonLd(out, meta.jsonLd);
  out = replaceFallbackMain(out, meta.fallbackMain);
  out = ensureFacebookTags(out);
  out = ensureGoogleTag(out);
  // After the tags so this script is inserted above GTM and the pixel.
  out = ensureOrdersUrlStrip(out);
  return out;
}

export const WELL_KNOWN_STATIC_PATHS = new Set([
  "/favicon.ico",
  "/apple-touch-icon.png",
  "/manifest.json",
  "/icon-192.png",
  "/icon-512.png",
  "/og-image.png",
]);

export type PublicPath =
  | "/"
  | "/terms"
  | "/privacy"
  | "/orders"
  | "/404"
  | typeof MAC_PATH
  | (typeof PRODUCT_PATHS)[number];

export interface PageImage {
  path: string;
  alt: string;
  width: number;
  height: number;
}

export interface PageMeta {
  path: PublicPath;
  title: string;
  description: string;
  robots?: "noindex, nofollow";
  /** Listed in sitemap.xml and safe for Google to index. */
  indexable: boolean;
  /** Emit a self-referencing canonical URL. */
  canonical: boolean;
  image: PageImage;
  jsonLd?: unknown;
}

export const SOCIAL_IMAGE: PageImage = {
  path: OG_IMAGE_PATH,
  alt: OG_IMAGE_ALT,
  width: OG_IMAGE_WIDTH,
  height: OG_IMAGE_HEIGHT,
};

export function canonicalUrl(path: string): string {
  return absoluteUrl(path === "/" ? "/" : path);
}

export function absoluteAssetUrl(path: string): string {
  return absoluteUrl(path);
}

export function isMacAlias(pathname: string): boolean {
  const path = normalizePathname(pathname);
  return (MAC_ALIAS_PATHS as readonly string[]).includes(path);
}

export function isKnownHtmlRoute(pathname: string): boolean {
  const path = normalizePathname(pathname);
  return (
    path === "/" ||
    path === "/terms" ||
    path === "/privacy" ||
    path === "/orders" ||
    path === MAC_PATH ||
    path === "/404" ||
    (PRODUCT_PATHS as readonly string[]).includes(path)
  );
}

function webPageLd(name: string, description: string, path: string) {
  return {
    "@context": "https://schema.org",
    "@type": "WebPage",
    name,
    description,
    url: canonicalUrl(path),
    isPartOf: { "@id": `${SITE_ORIGIN}/#website` },
  };
}

function macJsonLd() {
  return {
    "@context": "https://schema.org",
    "@graph": [
      {
        "@type": "SoftwareApplication",
        name: "Hollow",
        applicationCategory: "BrowserApplication",
        operatingSystem: "macOS",
        description: MAC_DESCRIPTION,
        url: canonicalUrl(MAC_PATH),
        downloadUrl: `${SITE_ORIGIN}/downloads/Hollow-macOS.dmg`,
        image: `${SITE_ORIGIN}${OG_IMAGE_PATH}`,
        featureList: [
          "Isolated browser profiles",
          "48 Chrome 146 hardware blueprints and 30 crowd presets",
          "Opt-in Hollow Engine Chromium 146 native startup fingerprinting",
          "53-check coherence audit",
          "4-pillar, 10-gate coherence audit with 1-click auto-fix",
          "Cookie Studio",
          "Proxy route locks and geo identities",
          "Native Grok Build (Grok 4.6/4.5) over ACP with Seatbelt-fenced workspaces and 4-tier harness",
          "76 native stdio MCP tools",
          "Loopback API at 127.0.0.1:8787",
        ],
      },
      {
        "@type": "FAQPage",
        url: canonicalUrl(MAC_PATH),
        mainEntity: MAC_FAQS.map(item => ({
          "@type": "Question",
          name: item.q,
          acceptedAnswer: {
            "@type": "Answer",
            // FAQPage text matches the visible answers, without markdown
            // backticks used for <code> on the page.
            text: item.a.replaceAll("`", ""),
          },
        })),
      },
    ],
  };
}

function toPageMeta(seo: RouteSeo, path: PublicPath): PageMeta {
  return {
    path,
    title: seo.title,
    description: seo.description,
    robots: seo.indexable ? undefined : "noindex, nofollow",
    indexable: seo.indexable,
    canonical: seo.canonical != null,
    image: SOCIAL_IMAGE,
    jsonLd: seo.jsonLd ?? undefined,
  };
}

// Attach JSON-LD that prerender.tsx reads from the PAGE constants.
MAC_SEO.jsonLd = macJsonLd();
TERMS_SEO.jsonLd = webPageLd(TERMS_SEO.title, TERMS_SEO.description, "/terms");
PRIVACY_SEO.jsonLd = webPageLd(
  PRIVACY_SEO.title,
  PRIVACY_SEO.description,
  "/privacy"
);

for (const seo of PRODUCT_SEO_BY_PATH.values()) {
  seo.jsonLd = webPageLd(seo.title, seo.description, seo.path);
}

export const HOME_PAGE: PageMeta = toPageMeta(HOME_SEO, "/");
export const TERMS_PAGE: PageMeta = toPageMeta(TERMS_SEO, "/terms");
export const PRIVACY_PAGE: PageMeta = toPageMeta(PRIVACY_SEO, "/privacy");
export const MAC_PAGE: PageMeta = toPageMeta(MAC_SEO, MAC_PATH);
export const ORDERS_PAGE: PageMeta = toPageMeta(ORDERS_SEO, "/orders");
export const NOT_FOUND_PAGE: PageMeta = toPageMeta(NOTFOUND_SEO, "/404");

/** Page metadata for the product pages, keyed by path. */
export const PRODUCT_PAGE_META: Readonly<Record<string, PageMeta>> =
  Object.fromEntries(
    PRODUCT_PATHS.map(path => [
      path,
      toPageMeta(PRODUCT_SEO_BY_PATH.get(path)!, path),
    ])
  );

export function productPageMeta(path: string): PageMeta {
  const meta = PRODUCT_PAGE_META[path];
  if (!meta || !productPageFor(path)) {
    throw new Error(`No product page for ${path}`);
  }
  return meta;
}

/** Routes that render a real document. `/404` is only the not-found template. */
export const PUBLIC_PAGES: readonly PageMeta[] = [
  HOME_PAGE,
  ...PRODUCT_PATHS.map(path => PRODUCT_PAGE_META[path]),
  TERMS_PAGE,
  PRIVACY_PAGE,
  MAC_PAGE,
  ORDERS_PAGE,
];

export const INDEXABLE_PAGES: readonly PageMeta[] = PUBLIC_PAGES.filter(
  page => page.indexable
);
