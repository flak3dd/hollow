import { AlertTriangle, RotateCcw } from "lucide-react";
import { Component, ReactNode } from "react";

interface Props {
  children: ReactNode;
}

interface State {
  hasError: boolean;
}

class ErrorBoundary extends Component<Props, State> {
  constructor(props: Props) {
    super(props);
    this.state = { hasError: false };
  }

  static getDerivedStateFromError(): State {
    return { hasError: true };
  }

  componentDidCatch(error: Error) {
    console.error("Unhandled UI error:", error.message);
  }

  render() {
    if (this.state.hasError) {
      return (
        <div className="nf-page">
          <main className="nf-card">
            <span className="nf-glyph" aria-hidden="true">
              <AlertTriangle size={28} strokeWidth={1.6} />
            </span>
            <span className="eyebrow">
              <span className="eyebrow-dot" /> APPLICATION ERROR
            </span>
            <h1>Something went wrong.</h1>
            <p>
              An unexpected display error occurred. Reload the page to continue.
            </p>
            <div className="nf-actions">
              <button
                type="button"
                onClick={() => window.location.reload()}
                className="button primary nf-button"
              >
                <RotateCcw size={16} />
                Reload page
              </button>
              <a className="nf-hint" href="/">
                hollow — browser profile control for macOS (Windows preview)
              </a>
            </div>
          </main>
        </div>
      );
    }

    return this.props.children;
  }
}

export default ErrorBoundary;
