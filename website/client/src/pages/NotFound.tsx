import { Button } from "@/components/ui/button";
import { AlertCircle, Home } from "lucide-react";
import { useEffect } from "react";
import { useLocation } from "wouter";

// Hosting answers this path with HTTP 404 while still serving the app.
const NOT_FOUND_PATH = "/404";

// Render for unknown routes and for items the server confirmed missing (e.g. `/page/:id`).
// The redirect is irreversible: never render while loading, on other errors, or before auth resolves.
export default function NotFound() {
  const [, setLocation] = useLocation();

  useEffect(() => {
    const robots = document.createElement("meta");
    robots.name = "robots";
    robots.content = "noindex";
    document.head.appendChild(robots);

    // Full-page navigation: a client-side route change sends no request, so no 404 status.
    if (window.location.pathname.replace(/\/$/, "") !== NOT_FOUND_PATH) {
      window.location.replace(NOT_FOUND_PATH);
    }

    return () => robots.remove();
  }, []);

  const handleGoHome = () => {
    setLocation("/");
  };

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
          The page you are looking for doesn't exist.
          <br />
          It may have been moved or deleted.
        </p>
        <div id="not-found-button-group" className="nf-actions">
          <Button onClick={handleGoHome} className="button primary nf-button">
            <Home size={16} />
            Back to Hollow
          </Button>
          <a className="nf-hint" href="/">
            hollow — browser profile control for macOS
          </a>
        </div>
      </main>
    </div>
  );
}
