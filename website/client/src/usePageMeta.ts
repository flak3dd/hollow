import { useEffect } from "react";
import { absoluteAssetUrl, canonicalUrl, type PageMeta } from "@shared/seo";

function upsertMeta(attr: "name" | "property", key: string, content: string) {
  const selector = `meta[${attr}="${CSS.escape(key)}"]`;
  let el = document.head.querySelector<HTMLMetaElement>(selector);
  if (!el) {
    el = document.createElement("meta");
    el.setAttribute(attr, key);
    document.head.appendChild(el);
  }
  el.setAttribute("content", content);
}

/** Keep the document head aligned with the route after client navigations. */
export function usePageMeta(page: PageMeta) {
  useEffect(() => {
    document.title = page.title;
    upsertMeta("name", "description", page.description);
    upsertMeta("property", "og:title", page.title);
    upsertMeta("property", "og:description", page.description);
    upsertMeta("name", "twitter:card", "summary_large_image");
    upsertMeta("name", "twitter:title", page.title);
    upsertMeta("name", "twitter:description", page.description);

    const imageUrl = absoluteAssetUrl(page.image.path);
    if (page.canonical) {
      upsertMeta("property", "og:url", canonicalUrl(page.path));
    } else {
      document.head.querySelector('meta[property="og:url"]')?.remove();
    }
    upsertMeta("property", "og:image", imageUrl);
    upsertMeta("property", "og:image:width", String(page.image.width));
    upsertMeta("property", "og:image:height", String(page.image.height));
    upsertMeta("property", "og:image:alt", page.image.alt);
    upsertMeta("name", "twitter:image", imageUrl);
    upsertMeta("name", "twitter:image:alt", page.image.alt);

    const existing = document.head.querySelector<HTMLLinkElement>(
      'link[rel="canonical"]'
    );
    if (page.canonical) {
      const link = existing ?? document.createElement("link");
      link.rel = "canonical";
      link.href = canonicalUrl(page.path);
      if (!existing) document.head.appendChild(link);
    } else {
      existing?.remove();
    }

    if (page.robots) upsertMeta("name", "robots", page.robots);
    else document.head.querySelector('meta[name="robots"]')?.remove();

    const previous = document.getElementById("hollow-jsonld");
    if (page.jsonLd) {
      const script = previous ?? document.createElement("script");
      script.id = "hollow-jsonld";
      script.setAttribute("type", "application/ld+json");
      script.textContent = JSON.stringify(page.jsonLd);
      if (!previous) document.head.appendChild(script);
    } else {
      previous?.remove();
    }
  }, [page]);
}
