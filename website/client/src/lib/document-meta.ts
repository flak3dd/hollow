import { useEffect } from "react";
import {
  OG_IMAGE_ALT,
  OG_IMAGE_HEIGHT,
  OG_IMAGE_PATH,
  OG_IMAGE_TYPE,
  OG_IMAGE_WIDTH,
  absoluteUrl,
  routeSeo,
} from "@shared/seo";

function setMeta(
  attr: "name" | "property",
  key: string,
  content: string | null
) {
  const selector = `meta[${attr}="${key}"]`;
  const existing = document.head.querySelectorAll(selector);
  if (content == null) {
    existing.forEach(node => node.remove());
    return;
  }
  let el = existing[0] as HTMLMetaElement | undefined;
  if (!el) {
    el = document.createElement("meta");
    el.setAttribute(attr, key);
    document.head.appendChild(el);
  }
  el.setAttribute("content", content);
  for (let i = 1; i < existing.length; i++) existing[i].remove();
}

function setLinkCanonical(href: string | null) {
  const existing = document.head.querySelectorAll('link[rel="canonical"]');
  if (href == null) {
    existing.forEach(node => node.remove());
    return;
  }
  let el = existing[0] as HTMLLinkElement | undefined;
  if (!el) {
    el = document.createElement("link");
    el.rel = "canonical";
    document.head.appendChild(el);
  }
  el.href = href;
  for (let i = 1; i < existing.length; i++) existing[i].remove();
}

function setJsonLd(data: unknown | null) {
  const existing = document.head.querySelectorAll(
    'script[type="application/ld+json"]'
  );
  existing.forEach(node => node.remove());
  if (data == null) return;
  const script = document.createElement("script");
  script.type = "application/ld+json";
  script.text = JSON.stringify(data).replaceAll("<", "\\u003c");
  document.head.appendChild(script);
}

export function useDocumentMeta(pathname: string) {
  useEffect(() => {
    const meta = routeSeo(pathname);
    document.title = meta.title;
    setMeta("name", "description", meta.description);
    setMeta("property", "og:type", "website");
    setMeta("property", "og:site_name", "Hollow");
    setMeta("property", "og:title", meta.title);
    setMeta("property", "og:description", meta.description);
    setMeta("property", "og:image", absoluteUrl(OG_IMAGE_PATH));
    setMeta("property", "og:image:width", String(OG_IMAGE_WIDTH));
    setMeta("property", "og:image:height", String(OG_IMAGE_HEIGHT));
    setMeta("property", "og:image:type", OG_IMAGE_TYPE);
    setMeta("property", "og:image:alt", OG_IMAGE_ALT);
    setMeta("property", "og:url", meta.canonical);
    setMeta("name", "twitter:card", "summary_large_image");
    setMeta("name", "twitter:title", meta.title);
    setMeta("name", "twitter:description", meta.description);
    setMeta("name", "twitter:image", absoluteUrl(OG_IMAGE_PATH));
    setMeta("name", "twitter:image:alt", OG_IMAGE_ALT);
    setMeta("name", "robots", meta.indexable ? null : "noindex, nofollow");
    setLinkCanonical(meta.canonical);
    setJsonLd(meta.jsonLd);
  }, [pathname]);
}
