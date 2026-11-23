import { Button } from "@/components/ui/button";
import { AlertCircle, Home } from "lucide-react";
import { useEffect } from "react";
import { useLocation } from "wouter";

export default function NotFound() {
  const [, setLocation] = useLocation();

  useEffect(() => {
    const robots = document.createElement("meta");
    robots.name = "robots";
    robots.content = "noindex";
    document.head.appendChild(robots);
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
            hollow — browser profile control for macOS &amp; Windows
          </a>
        </div>
      </main>
    </div>
  );
}
