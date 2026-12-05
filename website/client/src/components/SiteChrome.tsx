import { useState } from "react";
import { Link } from "wouter";
import { ArrowUpRight, Menu, X } from "lucide-react";
import { GITHUB_DOCS_URL, GITHUB_REPO_URL, X_URL } from "@shared/productFacts";
import {
  EARLY_ACCESS_FORM_ENABLED,
  EarlyAccessForm,
} from "@/components/EarlyAccessForm";

const logo = "/manus-storage/hollow-icon-128.webp";

/** Top-level pages, in nav order. */
export const SITE_NAV: readonly { href: string; label: string }[] = [
  { href: "/automation", label: "Automation" },
  { href: "/integrations", label: "Integrations" },
  { href: "/self-host", label: "Self-host" },
  { href: "/pricing", label: "Pricing" },
  { href: "/download", label: "Download" },
];

export function SiteHeader({ current }: { current?: string }) {
  const [open, setOpen] = useState(false);
  return (
    <header className="header">
      <div className="header-inner">
        <Link href="/" className="brand" aria-label="Hollow home">
          <img src={logo} alt="" width={34} height={34} />
          <span>
            hollow<span className="brand-dot">.</span>
          </span>
        </Link>
        <nav className="desktop-nav" aria-label="Main navigation">
          <Link href="/">Product</Link>
          {SITE_NAV.map(item => (
            <Link
              key={item.href}
              href={item.href}
              aria-current={current === item.href ? "page" : undefined}
            >
              {item.label}
            </Link>
          ))}
        </nav>
        <Link href="/download" className="header-cta">
          Get Hollow <ArrowUpRight size={15} />
        </Link>
        <button
          className="menu-toggle"
          onClick={() => setOpen(!open)}
          aria-expanded={open}
          aria-controls="site-mobile-nav"
          aria-label={open ? "Close navigation" : "Open navigation"}
        >
          {open ? <X size={22} /> : <Menu size={22} />}
        </button>
      </div>
      {open && (
        <nav
          id="site-mobile-nav"
          className="mobile-nav"
          aria-label="Mobile navigation"
          onClick={() => setOpen(false)}
        >
          <Link href="/">Product</Link>
          {SITE_NAV.map(item => (
            <Link key={item.href} href={item.href}>
              {item.label}
            </Link>
          ))}
          <Link href="/antidetect-browser-for-mac">Mac</Link>
        </nav>
      )}
    </header>
  );
}

/** Footer links shared by every page. */
export function SiteFooterLinks() {
  return (
    <>
      <Link href="/">Home</Link>
      {SITE_NAV.map(item => (
        <Link key={item.href} href={item.href}>
          {item.label}
        </Link>
      ))}
      <Link href="/antidetect-browser-for-mac">Mac</Link>
      <a href={GITHUB_DOCS_URL} rel="noopener noreferrer">
        Docs
      </a>
      <a href={GITHUB_REPO_URL} rel="noopener noreferrer">
        GitHub
      </a>
      <a href={X_URL} rel="noopener noreferrer">
        X @hollowbrowser
      </a>
      <Link href="/orders">Purchase history</Link>
      <Link href="/terms">Terms of Service</Link>
      <Link href="/privacy">Privacy Policy</Link>
    </>
  );
}

export function SiteFooter() {
  return (
    <footer className="footer">
      <div className="section-wrap">
        <div className="footer-top">
          <div>
            <Link href="/" className="brand">
              <img src={logo} alt="" width={34} height={34} />
              <span>
                hollow<span className="brand-dot">.</span>
              </span>
            </Link>
            <p>Separate browser profiles and AI tools, on your own machine.</p>
            {EARLY_ACCESS_FORM_ENABLED ? (
              <EarlyAccessForm source="footer" />
            ) : null}
          </div>
          <div className="footer-links">
            <SiteFooterLinks />
          </div>
        </div>
        <div className="footer-bottom">
          <span>© {new Date().getFullYear()} HOLLOW</span>
          <span>MACOS · WINDOWS PREVIEW · IOS COMPANION</span>
          <a href="#top">BACK TO TOP ↑</a>
        </div>
      </div>
    </footer>
  );
}
