import { createElement, type ReactElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { httpBatchLink } from "@trpc/client";
import { Router } from "wouter";
import superjson from "superjson";
import { trpc } from "@/lib/trpc";
import Home from "@/pages/Home";
import NotFound from "@/pages/NotFound";
import Orders from "@/pages/Orders";
import Privacy from "@/pages/Privacy";
import Terms from "@/pages/Terms";
import {
  HOME_PAGE,
  NOT_FOUND_PAGE,
  ORDERS_PAGE,
  PRIVACY_PAGE,
  TERMS_PAGE,
  canonicalUrl,
  type PageMeta,
} from "@shared/seo";

const PAGES_BY_PATH: Record<string, PageMeta> = {
  "/": HOME_PAGE,
  "/terms": TERMS_PAGE,
  "/privacy": PRIVACY_PAGE,
  "/orders": ORDERS_PAGE,
  "/404": NOT_FOUND_PAGE,
};

export const PRERENDER_OUTPUTS: { path: string; outfile: string }[] = [
  { path: "/", outfile: "index.html" },
  { path: "/terms", outfile: "terms/index.html" },
  { path: "/privacy", outfile: "privacy/index.html" },
  { path: "/orders", outfile: "orders/index.html" },
  { path: "/404", outfile: "404.html" },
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
    case "/orders":
      return createElement(Orders);
    case "/404":
      return createElement(NotFound);
    default:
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

function removeMetaName(html: string, name: string): string {
  return html.replace(
    new RegExp(
      `\\s*<meta\\s+name=["']${name}["']\\s+content=["'][^"']*["']\\s*/?>`,
      "i"
    ),
    ""
  );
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
  const close = shell.indexOf("</div>", start);
  if (close === -1) throw new Error("Built HTML has an unclosed #root");

  let html = shell.slice(0, start + open.length) + markup + shell.slice(close);
  html = html.replace(
    /<title>[\s\S]*?<\/title>/i,
    `<title>${escapeHtml(page.title)}</title>`
  );
  html = upsertMetaName(html, "description", page.description);
  html = upsertMetaProperty(html, "og:title", page.title);
  html = upsertMetaProperty(html, "og:description", page.description);
  html = upsertMetaName(html, "twitter:title", page.title);
  html = upsertMetaName(html, "twitter:description", page.description);
  if (page.robots) html = upsertMetaName(html, "robots", page.robots);
  else html = removeMetaName(html, "robots");
  if (page.canonical) html = upsertCanonical(html, canonicalUrl(page.path));
  else {
    html = html.replace(
      /\s*<link\s+rel=["']canonical["']\s+href=["'][^"']*["']\s*\/?>/i,
      ""
    );
  }
  return html;
}
