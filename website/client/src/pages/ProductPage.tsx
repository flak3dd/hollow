import { Fragment, useEffect, useState, type ReactNode } from "react";
import { ArrowUpRight, Download } from "lucide-react";
import { productPageMeta } from "@shared/seo";
import { productPageFor, type ProductPageCopy } from "@shared/productPages";
import { PRODUCT_FACTS } from "@shared/productFacts";
import { usePageMeta } from "@/usePageMeta";
import { useCheckout } from "@/lib/checkout";
import { MacDownloadEmailForm } from "@/components/EarlyAccessForm";
import { SiteFooter, SiteHeader } from "@/components/SiteChrome";

const DMG_HREF = "/downloads/Hollow-macOS.dmg";

/** Render copy that uses `code` backticks as <code>. */
function InlineText({ text }: { text: string }) {
  const parts: ReactNode[] = [];
  const re = /`([^`]+)`/g;
  let last = 0;
  let key = 0;
  let match: RegExpExecArray | null;
  while ((match = re.exec(text))) {
    if (match.index > last) {
      parts.push(
        <Fragment key={key++}>{text.slice(last, match.index)}</Fragment>
      );
    }
    parts.push(<code key={key++}>{match[1]}</code>);
    last = match.index + match[0].length;
  }
  if (last < text.length) {
    parts.push(<Fragment key={key++}>{text.slice(last)}</Fragment>);
  }
  return <>{parts}</>;
}

interface ReleaseInfo {
  version?: string;
  publishedAt?: string;
  notes?: string;
}

/** Latest macOS release from the worker's update feed (client-side only). */
function LatestRelease() {
  const [release, setRelease] = useState<ReleaseInfo | null>(null);
  useEffect(() => {
    let cancelled = false;
    fetch("/api/releases/latest")
      .then(r => (r.ok ? r.json() : null))
      .then((data: ReleaseInfo | null) => {
        if (!cancelled && data?.version) setRelease(data);
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, []);
  if (!release) return null;
  const date = release.publishedAt
    ? new Date(release.publishedAt).toLocaleDateString("en-AU", {
        day: "numeric",
        month: "long",
        year: "numeric",
      })
    : null;
  return (
    <p className="product-release" role="status">
      Latest macOS release: v{release.version}
      {date ? ` (${date})` : ""}
      {release.notes ? ` — ${release.notes}` : ""}
    </p>
  );
}

function Actions({ page }: { page: ProductPageCopy }) {
  const checkout = useCheckout();
  const subscribe = page.actions === "download-and-subscribe";
  return (
    <>
      <div className="legal-actions">
        <a
          className="button primary"
          href={DMG_HREF}
          download="Hollow-macOS.dmg"
        >
          <Download size={16} /> Download for macOS
        </a>
        {subscribe ? (
          <button
            type="button"
            className="button secondary"
            onClick={checkout.start}
            disabled={checkout.busy}
          >
            {checkout.busy
              ? "Opening Stripe Checkout…"
              : `Subscribe — ${PRODUCT_FACTS.priceLabel} / mo`}
            <ArrowUpRight size={16} />
          </button>
        ) : (
          <a className="text-link bright" href="/pricing">
            {PRODUCT_FACTS.trialDays}-day trial, then {PRODUCT_FACTS.priceLabel}{" "}
            / mo <ArrowUpRight size={16} />
          </a>
        )}
      </div>
      <MacDownloadEmailForm />
      {checkout.error ? (
        <p className="purchase-checkout-error" role="alert">
          {checkout.error}
        </p>
      ) : null}
      {subscribe ? (
        <p className="product-note">
          Apple silicon, macOS 14 or later. Checkout is powered by Stripe; tax
          is calculated at checkout and you can cancel anytime.
        </p>
      ) : null}
    </>
  );
}

export default function ProductPage({ path }: { path: string }) {
  const page = productPageFor(path);
  if (!page) throw new Error(`Unknown product page ${path}`);
  usePageMeta(productPageMeta(path));
  useEffect(() => {
    const hash = window.location.hash;
    if (hash) {
      const target = document.getElementById(hash.slice(1));
      if (target) {
        target.scrollIntoView({ block: "start" });
        return;
      }
    }
    window.scrollTo(0, 0);
  }, [path]);

  return (
    <div id="top" className="legal-page product-page">
      <a className="skip-link" href="#main">
        Skip to content
      </a>
      <SiteHeader current={page.path} />
      <main id="main" className="legal-main">
        <div className="legal-hero">
          <span className="eyebrow">
            <span className="eyebrow-dot" /> {page.eyebrow}
          </span>
          <h1>{page.h1}</h1>
          {page.lead.map(p => (
            <p key={p} className="legal-lead">
              <InlineText text={p} />
            </p>
          ))}
          <Actions page={page} />
          {page.kind === "download" ? <LatestRelease /> : null}
        </div>
        <article className="legal-body">
          {page.sections.map(section => (
            <section key={section.id} id={section.id} className="legal-section">
              <h2>{section.heading}</h2>
              {section.paragraphs?.map(p => (
                <p key={p}>
                  <InlineText text={p} />
                </p>
              ))}
              {section.steps ? (
                <ol>
                  {section.steps.map(step => (
                    <li key={step}>
                      <InlineText text={step} />
                    </li>
                  ))}
                </ol>
              ) : null}
              {section.code ? (
                <div
                  className="code-panel"
                  role="region"
                  aria-label={section.code.label}
                >
                  <div className="code-panel-bar">
                    <span>{section.code.label}</span>
                    <span>COPY &amp; PASTE</span>
                  </div>
                  <pre>
                    <code>{section.code.text}</code>
                  </pre>
                </div>
              ) : null}
              {section.bullets ? (
                <ul>
                  {section.bullets.map(item => (
                    <li key={item}>
                      <InlineText text={item} />
                    </li>
                  ))}
                </ul>
              ) : null}
              {section.table ? (
                <div className="mac-compare-wrap">
                  <table className="mac-compare">
                    <caption>{section.table.caption}</caption>
                    <thead>
                      <tr>
                        {section.table.columns.map((col, i) => (
                          <th key={`${col}-${i}`} scope="col">
                            {col || (
                              <span className="visually-hidden">Item</span>
                            )}
                          </th>
                        ))}
                      </tr>
                    </thead>
                    <tbody>
                      {section.table.rows.map(row => (
                        <tr key={row[0]}>
                          <th scope="row">
                            <InlineText text={row[0]} />
                          </th>
                          {row.slice(1).map((cell, i) => (
                            <td key={i}>
                              <InlineText text={cell} />
                            </td>
                          ))}
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              ) : null}
            </section>
          ))}
        </article>
      </main>
      <SiteFooter />
    </div>
  );
}
