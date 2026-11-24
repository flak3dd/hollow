/** Canonical host for the public marketing site. */
export const CANONICAL_ORIGIN = "https://hollowbrowser.com";

export const CANONICAL_HOST = "hollowbrowser.com";

export type PublicPath = "/" | "/terms" | "/privacy" | "/orders" | "/404";

export interface PageMeta {
  path: PublicPath;
  title: string;
  description: string;
  robots?: "noindex, nofollow";
  /** Listed in sitemap.xml and safe for Google to index. */
  indexable: boolean;
  /** Emit a self-referencing canonical URL. */
  canonical: boolean;
}

export const HOME_PAGE: PageMeta = {
  path: "/",
  title: "Hollow — Browser Profiles for macOS & Windows",
  description:
    "Configure browser profiles, user agents, fingerprint signals and cookies with Hollow for macOS and Windows.",
  indexable: true,
  canonical: true,
};

export const TERMS_PAGE: PageMeta = {
  path: "/terms",
  title: "Terms of Service — Hollow",
  description:
    "Terms of Service for Hollow: access to hollowbrowser.com, downloads, subscriptions, and the desktop application for macOS and Windows.",
  indexable: true,
  canonical: true,
};

export const PRIVACY_PAGE: PageMeta = {
  path: "/privacy",
  title: "Privacy Policy — Hollow",
  description:
    "Privacy Policy for Hollow: what stays on your device, what the website processes, and how to reach us about your data.",
  indexable: true,
  canonical: true,
};

export const ORDERS_PAGE: PageMeta = {
  path: "/orders",
  title: "Purchase history — Hollow",
  description:
    "Purchase history for a Hollow account. Paid subscriptions and account sign-in are not enabled yet.",
  robots: "noindex, nofollow",
  indexable: false,
  canonical: true,
};

export const NOT_FOUND_PAGE: PageMeta = {
  path: "/404",
  title: "Page not found — Hollow",
  description:
    "The page you are looking for doesn't exist on hollowbrowser.com.",
  robots: "noindex, nofollow",
  indexable: false,
  canonical: false,
};

/** Routes that render a real document. `/404` is only the not-found template. */
export const PUBLIC_PAGES: readonly PageMeta[] = [
  HOME_PAGE,
  TERMS_PAGE,
  PRIVACY_PAGE,
  ORDERS_PAGE,
];

export const INDEXABLE_PAGES: readonly PageMeta[] = PUBLIC_PAGES.filter(
  page => page.indexable
);

export function canonicalUrl(path: string): string {
  if (path === "/" || path === "") return `${CANONICAL_ORIGIN}/`;
  const normalized = path.startsWith("/") ? path : `/${path}`;
  return `${CANONICAL_ORIGIN}${normalized}`;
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
