import { createElement, type ReactElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { httpBatchLink } from "@trpc/client";
import { Router } from "wouter";
import superjson from "superjson";
import { trpc } from "@/lib/trpc";
import Home from "@/pages/Home";
import Mac from "@/pages/Mac";
import NotFound from "@/pages/NotFound";
import Orders from "@/pages/Orders";
import Privacy from "@/pages/Privacy";
import Terms from "@/pages/Terms";
import ProductPage from "@/pages/ProductPage";
import {
  HOME_PAGE,
  MAC_PAGE,
  NOT_FOUND_PAGE,
  ORDERS_PAGE,
  PRIVACY_PAGE,
  PRODUCT_PAGE_META,
  PRODUCT_PATHS,
  TERMS_PAGE,
  absoluteAssetUrl,
  canonicalUrl,
  ensureFacebookTags,
  ensureGoogleTag,
  type PageMeta,
} from "@shared/seo";

const PAGES_BY_PATH: Record<string, PageMeta> = {
  "/": HOME_PAGE,
  "/terms": TERMS_PAGE,
  "/privacy": PRIVACY_PAGE,
  "/antidetect-browser-for-mac": MAC_PAGE,
  "/orders": ORDERS_PAGE,
  "/404": NOT_FOUND_PAGE,
  ...PRODUCT_PAGE_META,
};

export const PRERENDER_OUTPUTS: { path: string; outfile: string }[] = [
  { path: "/terms", outfile: "terms/index.html" },
  { path: "/privacy", outfile: "privacy/index.html" },
  {
    path: "/antidetect-browser-for-mac",
    outfile: "antidetect-browser-for-mac/index.html",
  },
  { path: "/orders", outfile: "orders/index.html" },
  ...PRODUCT_PATHS.map(path => ({
    path,
    outfile: `${path.slice(1)}/index.html`,
  })),
  { path: "/404", outfile: "404.html" },
  // Write the homepage last so a leftover SSR of "/" cannot be used as the
  // document shell for the other routes.
  { path: "/", outfile: "index.html" },
];

function pageFor(path: string): PageMeta {
  const page = PAGES_BY_PATH[path];
  if (!page) throw new Error(`No prerender metadata for ${path}`);
  return page;
}

function treeFor(path: string): ReactElement {
  switch (path) {
    case "/":
      return createElement(Home);
    case "/terms":
      return createElement(Terms);
    case "/privacy":
      return createElement(Privacy);
    case "/antidetect-browser-for-mac":
      return createElement(Mac);
    case "/orders":
      return createElement(Orders);
    case "/404":
      return createElement(NotFound);
    default:
      if ((PRODUCT_PATHS as readonly string[]).includes(path)) {
        return createElement(ProductPage, { path });
      }
      throw new Error(`No prerender view for ${path}`);
  }
}

export function renderRouteMarkup(path: string): string {
  const queryClient = new QueryClient({
    defaultOptions: {
      queries: {
        retry: false,
        enabled: false,
        refetchOnWindowFocus: false,
      },
    },
  });
  const trpcClient = trpc.createClient({
    links: [
      httpBatchLink({
        url: "https://hollowbrowser.com/api/trpc",
        transformer: superjson,
      }),
    ],
  });

  return renderToStaticMarkup(
    <trpc.Provider client={trpcClient} queryClient={queryClient}>
      <QueryClientProvider client={queryClient}>
        <Router ssrPath={path}>{treeFor(path)}</Router>
      </QueryClientProvider>
    </trpc.Provider>
  );
}

function escapeHtml(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

function upsertMetaName(html: string, name: string, content: string): string {
  const tag = `<meta name="${name}" content="${escapeHtml(content)}" />`;
  const re = new RegExp(
    `<meta\\s+name=["']${name}["']\\s+content=["'][^"']*["']\\s*/?>`,
    "i"
  );
  if (re.test(html)) return html.replace(re, tag);
  return html.replace("</head>", `    ${tag}\n  </head>`);
}

function upsertMetaProperty(
  html: string,
  property: string,
  content: string
): string {
  const tag = `<meta property="${property}" content="${escapeHtml(content)}" />`;
  const re = new RegExp(
    `<meta\\s+property=["']${property}["']\\s+content=["'][^"']*["']\\s*/?>`,
    "i"
  );
  if (re.test(html)) return html.replace(re, tag);
  return html.replace("</head>", `    ${tag}\n  </head>`);
}

function upsertCanonical(html: string, href: string): string {
  const tag = `<link rel="canonical" href="${escapeHtml(href)}" />`;
  const re = /<link\s+rel=["']canonical["']\s+href=["'][^"']*["']\s*\/?>/i;
  if (re.test(html)) return html.replace(re, tag);
  return html.replace("</head>", `    ${tag}\n  </head>`);
}

function upsertJsonLd(html: string, data: unknown | undefined): string {
  const re =
    /\s*<script type="application\/ld\+json" id="hollow-jsonld">[\s\S]*?<\/script>/i;
  const without = html.replace(re, "");
  if (data === undefined) return without;
  const json = JSON.stringify(data).replaceAll("<", "\\u003c");
  const tag = `<script type="application/ld+json" id="hollow-jsonld">${json}</script>`;
  return without.replace("</head>", `    ${tag}\n  </head>`);
}

function upsertPreloadImage(html: string, path: string): string {
  const re = /\s*<link\s+rel=["']preload["']\s+as=["']image["'][^>]*>/i;
  const without = html.replace(re, "");
  if (path !== "/") return without;
  return without.replace(
    "</head>",
    `    <link rel="preload" as="image" href="/manus-storage/hollow-hero-stack.webp?v=2" />\n  </head>`
  );
}

function removeMetaName(html: string, name: string): string {
  return html.replace(
    new RegExp(
      `\\s*<meta\\s+name=["']${name}["']\\s+content=["'][^"']*["']\\s*/?>`,
      "i"
    ),
    ""
  );
}

function closeMatchingDiv(html: string, start: number): number {
  const tagEnd = html.indexOf(">", start);
  if (tagEnd === -1) return -1;
  const re = /<\/div\b[^>]*>|<div\b[^>]*>/gi;
  re.lastIndex = tagEnd + 1;
  let depth = 1;
  let match: RegExpExecArray | null;
  while ((match = re.exec(html))) {
    if (match[0].startsWith("</")) {
      depth -= 1;
      if (depth === 0) return match.index;
    } else {
      depth += 1;
    }
  }
  return -1;
}

export function applyDocumentShell(
  shell: string,
  path: string,
  markup: string
): string {
  const page = pageFor(path);
  const open = '<div id="root">';
  const start = shell.indexOf(open);
  if (start === -1) throw new Error('Built HTML is missing <div id="root">');
  const close = closeMatchingDiv(shell, start);
  if (close === -1) throw new Error("Built HTML has an unclosed #root");

  let html = shell.slice(0, start + open.length) + markup + shell.slice(close);
  html = html.replace(
    /<title>[\s\S]*?<\/title>/i,
    `<title>${escapeHtml(page.title)}</title>`
  );
  html = upsertMetaName(html, "description", page.description);
  html = upsertMetaProperty(html, "og:title", page.title);
  html = upsertMetaProperty(html, "og:description", page.description);
  html = upsertMetaName(html, "twitter:card", "summary_large_image");
  html = upsertMetaName(html, "twitter:title", page.title);
  html = upsertMetaName(html, "twitter:description", page.description);
  const imageUrl = absoluteAssetUrl(page.image.path);
  if (page.canonical) {
    html = upsertMetaProperty(html, "og:url", canonicalUrl(page.path));
  } else {
    html = html.replace(
      /\s*<meta\s+property=["']og:url["']\s+content=["'][^"']*["']\s*\/?>/i,
      ""
    );
  }
  html = upsertMetaProperty(html, "og:image", imageUrl);
  html = upsertMetaProperty(html, "og:image:width", String(page.image.width));
  html = upsertMetaProperty(html, "og:image:height", String(page.image.height));
  html = upsertMetaProperty(html, "og:image:alt", page.image.alt);
  html = upsertMetaName(html, "twitter:image", imageUrl);
  html = upsertMetaName(html, "twitter:image:alt", page.image.alt);
  html = upsertJsonLd(html, page.jsonLd);
  html = upsertPreloadImage(html, page.path);
  if (page.robots) html = upsertMetaName(html, "robots", page.robots);
  else html = removeMetaName(html, "robots");
  if (page.canonical) html = upsertCanonical(html, canonicalUrl(page.path));
  else {
    html = html.replace(
      /\s*<link\s+rel=["']canonical["']\s+href=["'][^"']*["']\s*\/?>/i,
      ""
    );
  }
  return ensureGoogleTag(ensureFacebookTags(html));
}
