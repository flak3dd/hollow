import { AlertCircle, Home } from "lucide-react";
import { NOT_FOUND_PAGE } from "@shared/seo";
import { usePageMeta } from "@/usePageMeta";

export default function NotFound() {
  usePageMeta(NOT_FOUND_PAGE);

  return (
    <div className="nf-page">
      <main className="nf-card">
        <span className="nf-glyph" aria-hidden="true">
          <AlertCircle size={30} strokeWidth={1.6} />
        </span>
        <span className="eyebrow">
          <span className="eyebrow-dot" /> ERROR 404
        </span>
        <h1>Page not found.</h1>
        <p>
          The page you are looking for doesn&apos;t exist.
          <br />
          It may have been moved or deleted.
        </p>
        <div id="not-found-button-group" className="nf-actions">
          <a href="/" className="button primary nf-button">
            <Home size={16} />
            Back to Hollow
          </a>
          <a className="nf-hint" href="/">
            hollow — separate browser profiles for macOS
          </a>
        </div>
      </main>
    </div>
  );
}
