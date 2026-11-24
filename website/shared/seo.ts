import { MAC_FAQS } from "./macCopy";

/** Canonical host for the public marketing site. */
export const CANONICAL_ORIGIN = "https://hollowbrowser.com";

export const CANONICAL_HOST = "hollowbrowser.com";

export const MAC_PATH = "/antidetect-browser-for-mac";

export type PublicPath =
  | "/"
  | "/terms"
  | "/privacy"
  | "/orders"
  | "/404"
  | typeof MAC_PATH;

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

const HERO_IMAGE: PageImage = {
  path: "/manus-storage/hollow-promo-hero.webp",
  alt: "Hollow promotional artwork",
  width: 2560,
  height: 1440,
};

const MAC_IMAGE: PageImage = {
  path: "/manus-storage/screen-workspace-light.webp",
  alt: "Hollow's macOS light-mode workspace overview, shown in an offline test state",
  width: 2160,
  height: 1480,
};

const HOME_TITLE = "Isolated Browser Profiles & MCP | Hollow";
const HOME_DESCRIPTION =
  "Hollow is a local-first anti-detect browser with isolated profiles, fingerprint controls, and 65 MCP tools for AI agents on macOS and Windows.";

const TERMS_TITLE = "Terms of Service — Hollow Browser";
const TERMS_DESCRIPTION =
  "Terms for Hollow, an anti-detect browser with isolated profiles for Mac and Windows, covering downloads and the planned subscription.";

const PRIVACY_TITLE = "Privacy Policy — Hollow Browser";
const PRIVACY_DESCRIPTION =
  "Privacy Policy for Hollow's isolated browser profiles on Mac and Windows, and what hollowbrowser.com processes when you visit.";

const MAC_TITLE = "Anti-Detect Browser for Mac | Hollow";
const MAC_DESCRIPTION =
  "Hollow is a local-first anti-detect browser for Mac. Isolated profiles, fingerprint controls and 65 MCP tools for AI agents. Download the macOS app.";

export const HOME_PAGE: PageMeta = {
  path: "/",
  title: HOME_TITLE,
  description: HOME_DESCRIPTION,
  indexable: true,
  canonical: true,
  image: HERO_IMAGE,
  jsonLd: {
    "@context": "https://schema.org",
    "@graph": [
      {
        "@type": "Organization",
        "@id": `${CANONICAL_ORIGIN}/#organization`,
        name: "Hollow",
        url: `${CANONICAL_ORIGIN}/`,
        logo: `${CANONICAL_ORIGIN}/icon-512.png`,
      },
      {
        "@type": "WebSite",
        "@id": `${CANONICAL_ORIGIN}/#website`,
        name: "Hollow",
        url: `${CANONICAL_ORIGIN}/`,
        description: HOME_DESCRIPTION,
        publisher: { "@id": `${CANONICAL_ORIGIN}/#organization` },
      },
      {
        "@type": "SoftwareApplication",
        name: "Hollow",
        applicationCategory: "BrowserApplication",
        operatingSystem: "macOS, Windows",
        description: HOME_DESCRIPTION,
        url: `${CANONICAL_ORIGIN}/`,
        downloadUrl: `${CANONICAL_ORIGIN}/downloads/Hollow-macOS.zip`,
        offers: plannedOffer(),
        featureList: [
          "Isolated browser profiles",
          "Fingerprint controls",
          "27-check fingerprint inspector",
          "4-pillar, 7-gate coherence audit",
          "65 native stdio MCP tools",
          "Loopback API at 127.0.0.1:8787",
          "Cookie Studio",
        ],
      },
    ],
  },
};

export const TERMS_PAGE: PageMeta = {
  path: "/terms",
  title: TERMS_TITLE,
  description: TERMS_DESCRIPTION,
  indexable: true,
  canonical: true,
  image: HERO_IMAGE,
  jsonLd: webPageLd(TERMS_TITLE, TERMS_DESCRIPTION, "/terms"),
};

export const PRIVACY_PAGE: PageMeta = {
  path: "/privacy",
  title: PRIVACY_TITLE,
  description: PRIVACY_DESCRIPTION,
  indexable: true,
  canonical: true,
  image: HERO_IMAGE,
  jsonLd: webPageLd(PRIVACY_TITLE, PRIVACY_DESCRIPTION, "/privacy"),
};

export const MAC_PAGE: PageMeta = {
  path: MAC_PATH,
  title: MAC_TITLE,
  description: MAC_DESCRIPTION,
  indexable: true,
  canonical: true,
  image: MAC_IMAGE,
  jsonLd: {
    "@context": "https://schema.org",
    "@graph": [
      {
        "@type": "SoftwareApplication",
        name: "Hollow",
        applicationCategory: "BrowserApplication",
        operatingSystem: "macOS",
        description: MAC_DESCRIPTION,
        url: canonicalUrl(MAC_PATH),
        downloadUrl: `${CANONICAL_ORIGIN}/downloads/Hollow-macOS.zip`,
        offers: plannedOffer(),
        featureList: [
          "Isolated browser profiles",
          "Hardware blueprints and crowd presets",
          "27-check fingerprint inspector",
          "4-pillar, 7-gate coherence audit",
          "Cookie Studio",
          "Proxy route locks and geo identities",
          "65 native stdio MCP tools",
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
            text: item.a,
          },
        })),
      },
    ],
  },
};

export const ORDERS_PAGE: PageMeta = {
  path: "/orders",
  title: "Purchase history — Hollow",
  description:
    "Purchase history for a Hollow account. Paid subscriptions and account sign-in are not enabled yet.",
  robots: "noindex, nofollow",
  indexable: false,
  canonical: true,
  image: HERO_IMAGE,
};

export const NOT_FOUND_PAGE: PageMeta = {
  path: "/404",
  title: "Page not found — Hollow",
  description: "The page you are looking for doesn't exist on hollowbrowser.com.",
  robots: "noindex, nofollow",
  indexable: false,
  canonical: false,
  image: HERO_IMAGE,
};

/** Routes that render a real document. `/404` is only the not-found template. */
export const PUBLIC_PAGES: readonly PageMeta[] = [
  HOME_PAGE,
  TERMS_PAGE,
  PRIVACY_PAGE,
  MAC_PAGE,
  ORDERS_PAGE,
];

export const INDEXABLE_PAGES: readonly PageMeta[] = PUBLIC_PAGES.filter(
  page => page.indexable
);

/** `/mac` and `/macos` permanently redirect to the Mac landing page. */
export const MAC_ALIAS_PATHS = ["/mac", "/macos"] as const;

export function isMacAlias(pathname: string): boolean {
  const normalized =
    pathname.length > 1 ? pathname.replace(/\/+$/, "") : pathname;
  return (MAC_ALIAS_PATHS as readonly string[]).includes(normalized);
}

function plannedOffer() {
  return {
    "@type": "Offer",
    price: "9.99",
    priceCurrency: "USD",
    description:
      "Planned subscription of US$9.99 per month. Paid checkout is not active yet. An access key is intended after purchase.",
  };
}

function webPageLd(name: string, description: string, path: string) {
  return {
    "@context": "https://schema.org",
    "@type": "WebPage",
    name,
    description,
    url: canonicalUrl(path),
    inLanguage: "en",
    isPartOf: {
      "@type": "WebSite",
      name: "Hollow",
      url: `${CANONICAL_ORIGIN}/`,
    },
  };
}

export function canonicalUrl(path: string): string {
  if (path === "/" || path === "") return `${CANONICAL_ORIGIN}/`;
  const normalized = path.startsWith("/") ? path : `/${path}`;
  return `${CANONICAL_ORIGIN}${normalized}`;
}

export function absoluteAssetUrl(path: string): string {
  return `${CANONICAL_ORIGIN}${path.startsWith("/") ? path : `/${path}`}`;
}

export function isKnownHtmlRoute(pathname: string): boolean {
  const normalized =
    pathname.length > 1 ? pathname.replace(/\/+$/, "") : pathname;
  return PUBLIC_PAGES.some(page => page.path === normalized);
}

function xmlEscape(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;");
}

export function robotsTxt(): string {
  return [
    "User-agent: *",
    "Allow: /",
    "",
    `Sitemap: ${CANONICAL_ORIGIN}/sitemap.xml`,
    "",
  ].join("\n");
}

export function sitemapXml(): string {
  const urls = INDEXABLE_PAGES.map(
    page =>
      `  <url>\n    <loc>${xmlEscape(canonicalUrl(page.path))}</loc>\n  </url>`
  ).join("\n");
  return `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${urls}\n</urlset>\n`;
}
