import { useEffect } from "react";
import { canonicalUrl, type PageMeta } from "@shared/seo";

function upsertMeta(name: string, content: string) {
  const selector = `meta[name="${CSS.escape(name)}"]`;
  let el = document.head.querySelector<HTMLMetaElement>(selector);
  if (!el) {
    el = document.createElement("meta");
    el.setAttribute("name", name);
    document.head.appendChild(el);
  }
  el.setAttribute("content", content);
}

/** Keep the document head aligned with the route after client navigations. */
export function usePageMeta(page: PageMeta) {
  useEffect(() => {
    document.title = page.title;
    upsertMeta("description", page.description);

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

    if (page.robots) upsertMeta("robots", page.robots);
    else document.head.querySelector('meta[name="robots"]')?.remove();
  }, [page]);
}
