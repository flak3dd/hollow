import { Fragment, useEffect, useState, type ReactNode } from "react";
import { Link } from "wouter";
import { Download, Menu, X } from "lucide-react";
import { MAC_PAGE } from "@shared/seo";
import {
  MAC_COMPARE_COLUMNS,
  MAC_COMPARE_ROWS,
  MAC_FAQS,
  MAC_MCP_SNIPPET,
  MAC_SOURCE_GROUPS,
} from "@shared/macCopy";
import { usePageMeta } from "@/usePageMeta";

const logo = "/icon-192.png";
const downloadHref = "/downloads/Hollow-macOS.dmg";

/** Render draft copy that uses `code` backticks as <code>, matching the page body. */
function InlineText({ text }: { text: string }) {
  const parts: ReactNode[] = [];
  const re = /`([^`]+)`/g;
  let last = 0;
  let match: RegExpExecArray | null;
  let key = 0;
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

export default function Mac() {
  usePageMeta(MAC_PAGE);
  useEffect(() => {
    window.scrollTo(0, 0);
  }, []);

  return (
    <div id="top" className="legal-page">
      <a className="skip-link" href="#main">
        Skip to content
      </a>
      <MacHeader />
      <main id="main" className="legal-main">
        <div className="legal-hero">
          <span className="eyebrow">
            <span className="eyebrow-dot" /> HOLLOW FOR MACOS
          </span>
          <h1>Anti-detect browser for Mac</h1>
          <p className="legal-lead">
            Hollow is an anti-detect browser for Mac built as a local-first
            Apple silicon app: unlimited isolated profiles with fingerprint and
            proxy controls, an opt-in Hollow Engine fork, a built-in AI agent,
            and 70 MCP tools, for US$9.99 a month. If you need a free starter
            tier, cloud-synced team profiles, or a Windows or Linux install
            today, compare GoLogin, Octo Browser, Dolphin Anty and Donut in the{" "}
            <a href="#comparison">table below</a>.
          </p>
          <p className="legal-lead">
            Hollow is the desktop app at <Link href="/">hollowbrowser.com</Link>
            . Other products also use the name Hollow; this page is only about
            the macOS app you download from this site.
          </p>
          <div className="legal-actions">
            <a className="button primary" href={downloadHref}>
              <Download size={16} /> Download for macOS
            </a>
            <a className="button secondary" href="#download">
              How to open it
            </a>
            <a className="text-link bright" href="/#availability">
              Subscribe — US$9.99 / mo
            </a>
          </div>
        </div>

        <article className="legal-body">
          <section id="comparison" className="legal-section">
            <h2>Comparison</h2>
            <p>
              Figures for Hollow come from this site, plus a 2 December 2026
              inspection of the public macOS disk image (see the sources below).
              Rival figures were read from each vendor’s own pages on 2 December
              2026 and are listed, with URLs, in the sources below. Prices are
              the published starting rates before tax, at monthly billing unless
              noted. They change often — check the vendor’s pricing page before
              you buy.
            </p>
            <div className="mac-compare-wrap">
              <table className="mac-compare">
                <caption>
                  Starting prices and platform notes for Hollow and four Mac
                  anti-detect browsers, as published on 2 December 2026.
                </caption>
                <thead>
                  <tr>
                    <th scope="col">
                      <span className="visually-hidden">Feature</span>
                    </th>
                    {MAC_COMPARE_COLUMNS.map(name => (
                      <th key={name} scope="col">
                        {name}
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {MAC_COMPARE_ROWS.map(row => (
                    <tr key={row.feature}>
                      <th scope="row">{row.feature}</th>
                      {row.cells.map((cell, index) => (
                        <td key={MAC_COMPARE_COLUMNS[index]}>
                          <InlineText text={cell} />
                        </td>
                      ))}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
            <h3 className="mac-subhead">Sources</h3>
            <p>
              Hollow product facts are from this site. The minimum macOS
              version, architecture and Developer ID signature were read from
              the public <code>Hollow-macOS.dmg</code> on 2 December 2026. Rival
              figures were read from these pages on the same date:
            </p>
            <ul className="mac-sources">
              {MAC_SOURCE_GROUPS.map(group => (
                <li key={group.name}>
                  <a href={group.href} rel="noopener noreferrer">
                    {group.name}
                  </a>
                  {": "}
                  {group.links.map((link, index) => (
                    <Fragment key={link.href}>
                      {index > 0 ? ", " : null}
                      <a href={link.href} rel="noopener noreferrer">
                        {link.label}
                      </a>
                    </Fragment>
                  ))}
                  .
                </li>
              ))}
            </ul>
          </section>

          <section id="download" className="legal-section">
            <h2>A native Apple silicon app, not a cloud suite</h2>
            <p>
              Hollow is a local-first browser workspace for macOS. You download{" "}
              <code>Hollow.app</code> inside <code>Hollow-macOS.dmg</code>, keep
              each profile in its own data directory on your Mac, and inspect
              the fingerprint, proxy and cookie setup before you rely on it.
            </p>
            <p>
              The public download is an arm64-only Mac app for Apple silicon (M1
              and later) and requires macOS 14.0 or later. Hardware presets
              include macOS M1, M2, M3 and M4 Pro, along with Windows, Linux and
              Android presets you can apply to a profile. The disk image
              contains no Intel (x86_64) slice, so it will not run on Intel
              Macs. A Windows app download is not available yet.
            </p>
            <p>
              The current download is signed with an Apple Developer ID
              Application certificate. Open it like this:
            </p>
            <ol>
              <li>
                Open <code>Hollow-macOS.dmg</code> and drag{" "}
                <code>Hollow.app</code> to Applications.
              </li>
              <li>
                Open <code>Hollow.app</code>.
              </li>
              <li>
                Sign in inside the app with your billing email and the Access
                Key issued after Stripe Checkout.
              </li>
            </ol>
            <p>
              The official download is on{" "}
              <Link href="/">the Hollow homepage</Link>. This site does not
              publish a checksum.
            </p>
            <figure>
              <img
                src="/manus-storage/screen-workspace-light.webp"
                alt="Hollow's macOS Pearl Alabaster light-mode workspace overview, shown in an offline test state"
                width={2160}
                height={1350}
                loading="lazy"
                decoding="async"
              />
              <figcaption>
                Product images on this site are captures of the macOS Hollow
                interface rendered with an offline preview model.
              </figcaption>
            </figure>
          </section>
          <section id="profiles" className="legal-section">
            <h2>What each Mac profile isolates</h2>
            <p>
              Ordinary Chrome or Safari profiles separate cookies and site
              storage. They still share the machine fingerprint and usually the
              same IP. Hollow gives each profile its own settings, colour badge,
              window geometry, dedicated browser data directory, fingerprint
              controls, and an optional proxy and geo identity.
            </p>
            <ul>
              <li>
                <strong>Cookies.</strong> Cookie Studio imports and exports
                Netscape or JSON jars. In a running profile you can inspect,
                delete, clear or export cookies. Imports made while the profile
                is stopped are encrypted in offline staging and hydrated via CDP
                before the next launch.
              </li>
              <li>
                <strong>Proxies.</strong> Route locks use HTTP CONNECT or
                SOCKS5h, with XChaCha20-Poly1305 encrypted write-only
                credentials, automatic retry on transient upstream drops, a
                Require proxy lock, and the verified egress IP captured on
                launch. Require proxy blocks an accidental direct connection.
                Non-proxied WebRTC UDP and QUIC are suppressed automatically.
              </li>
              <li>
                <strong>Geo identities.</strong> These bundle timezone,
                Accept-Language, GPS coordinates and claimed OS, and can match
                language and timezone to the verified proxy egress country.
              </li>
              <li>
                <strong>Portable archives.</strong> Stopped profiles can be
                exported (settings, fingerprint seeds, geo identities, staged
                cookies and Require-proxy locks) and inspected before import.
              </li>
              <li>
                <strong>Secret Vault.</strong> The origin-pinned vault stores
                encrypted usernames, passwords, TOTP secrets and tokens,
                injected locally and not exposed to LLM prompts.
              </li>
            </ul>
            <p>
              The 27-check live Fingerprint Inspector checks a running profile
              for inconsistencies. It does not certify stealth. A 4-pillar,
              10-gate Coherence Audit scores IP &amp; Network, Transport Wire,
              Browser &amp; Hardware, and Storage Maturity, offline or live via
              CDP, and includes workspace IP-collision checks. Selective WAF
              purge can clear stale third-party clearance tokens (such as
              Cloudflare, DataDome or Akamai) while preserving site login
              cookies.
            </p>
            <p>
              Configuring browser signals does not guarantee anonymity or bypass
              of third-party detection. Verify each setup before you rely on it.
            </p>
          </section>

          <section id="fingerprint" className="legal-section">
            <h2>Hardware, Hollow Engine &amp; fingerprint controls</h2>
            <p>
              Each profile opens a slide-over settings drawer with four focused
              tabs—Route, Device, Health, and Agent—reachable by click or via
              the <code>⌘K</code> command palette. You can apply 48 curated
              Chrome 146 hardware blueprints (15 macOS Apple Silicon M1–M4
              Pro/Max, 15 Windows NVIDIA/AMD/Intel, 15 Android Pixel/Galaxy/
              OnePlus/Xiaomi, and 3 Linux Mesa) plus 30 crowd-blending presets
              (78 deduplicated presets total).
            </p>
            <p>
              Manual controls include CPU cores /{" "}
              <code>hardwareConcurrency</code> (1–128), RAM /{" "}
              <code>deviceMemory</code>, logical screen resolution (200–16384
              px), PCI-ID ANGLE WebGL strings, OS-aligned JS font allowlists,
              48-key keyboard layout maps, a user-agent string with Sec-CH-UA
              alignment, and Navigator properties. Each profile can run on
              Standard (Vendored) Chromium or opt in to the Hollow Engine
              Chromium 146 fork for native startup fingerprinting. Hollow warns
              if a user-agent conflicts with an attached Geo Identity. Optional
              64-bit noise covers Canvas 2D, AudioContext, DOM ClientRects and
              MediaDevices, applied across main documents, iframes and Web
              Workers, with WebGL canvas isolation.
            </p>
            <p>
              Hollow does not publish a test that a Windows preset on a Mac is
              as consistent as a macOS preset. If most of your work needs to
              claim Windows, a Windows machine is the stronger place to run
              those profiles — including once a Hollow Windows app is available.
            </p>
          </section>

          <section id="agents" className="legal-section">
            <h2>Built-in agents &amp; 70 MCP tools, on the same profiles</h2>
            <p>
              The difference this page is willing to stand on is not a stealth
              leaderboard Hollow has not published. It is that an agent task and
              a check you run by hand can share one data directory, one proxy
              lock and one fingerprint setup, on your Mac.
            </p>
            <p>
              The built-in Profile Agent runs multi-step browser tasks inside a
              profile, with live SSE step events. It decides from a text
              snapshot of the page; screenshots are recorded for you to review,
              but they are not sent to the model. It can use local Ollama, vLLM
              or LM Studio, or hosted OpenRouter or OpenAI. The homepage demo
              describes a run with a local Ollama model (
              <code>qwen2.5-vl:32b</code>).
            </p>
            <p>
              Hollow exposes 70 native stdio MCP tools (<code>hollow-mcp</code>)
              for Claude Desktop, Cursor, Codex or a custom agent. The loopback
              REST API is at <code>127.0.0.1:8787</code>, with revocable
              profile-scoped <code>hlw_tok_</code> bearer tokens and a built-in
              localhost web panel. Stateful sessions use 14 typed verbs (click,
              fill, press, select, toggle, hover, scroll, wait, tab management,
              file upload, dialogs and screenshots) and a filtered network tap.
              Hybrid Playbooks record steps and keep selector repairs
              quarantined until you promote or discard them. Fleet Batches run
              that work across more than one profile.
            </p>
            <p>A typical local MCP config looks like this:</p>
            <div
              className="code-panel"
              role="region"
              aria-label="hollow-mcp stdio configuration"
            >
              <div className="code-panel-bar">
                <span>mcp_config.json</span>
                <span>STDIO · LOOPBACK ONLY</span>
              </div>
              <pre>
                <code>{MAC_MCP_SNIPPET}</code>
              </pre>
            </div>
            <p>
              Local API and MCP traffic stays on your machine unless you
              explicitly expose it.
            </p>
          </section>

          <section id="pricing" className="legal-section">
            <h2>Pricing</h2>
            <p>
              Hollow is US$9.99 per month via Stripe Checkout (plus applicable
              tax calculated automatically at checkout), with unlimited profiles
              and no seat cap. There is no free tier or trial. You receive an
              Access Key on the confirmation page after payment, then sign in to
              Hollow.app with your billing email and that key. You can manage
              invoices or cancel at any time through the Stripe Billing Portal.
            </p>
            <p>A Windows app is planned and is not for sale today.</p>
          </section>

          <section id="audience" className="legal-section">
            <h2>Who it is for</h2>
            <ul>
              <li>
                People who want anonymity-oriented profile separation on a Mac
                they control, with fingerprints, proxies and cookies set per
                profile rather than shared across one browser.
              </li>
              <li>
                People who want full control of the browser configuration,
                including encrypted cookie import into a separate profile,
                per-profile proxy locks, and hardware or user-agent settings
                they can inspect.
              </li>
              <li>
                People who want AI integrations in the same workspace: a
                built-in Profile Agent, 70 MCP tools for Claude, Cursor or
                Codex, and a local REST API at <code>127.0.0.1:8787</code>.
              </li>
              <li>
                Solo operators and small setups on Apple silicon Macs running
                macOS 14 or later, who prefer local-first storage over
                cloud-synced team profiles, and who want a flat US$9.99 monthly
                price with unlimited profiles.
              </li>
            </ul>
            <h2>Who it is not for</h2>
            <ul>
              <li>
                Teams that need cloud-synced profiles, shared seats and a web
                dashboard across many machines. GoLogin and Octo Browser are
                built for that shape of work.
              </li>
              <li>
                Anyone who needs a free starter tier before paying. Hollow has
                no free plan or trial. GoLogin and Dolphin Anty publish
                3-profile free plans; Donut publishes unlimited local profiles
                on a free personal plan.
              </li>
              <li>
                Intel Mac users. The current download is arm64-only and will not
                run on Intel Macs.
              </li>
              <li>
                Anyone who needs a Windows or Linux install today. Windows is
                coming later; no date is published.
              </li>
              <li>
                Anyone who wants a product that guarantees accounts will not be
                linked or that third-party detection will be bypassed. Hollow
                does not make that promise, and you should not buy it for that
                promise.
              </li>
            </ul>
          </section>

          <section id="limits" className="legal-section">
            <h2>What Hollow does not promise</h2>
            <p>
              Hollow is designed for profile separation and configuration
              visibility. It does not guarantee anonymity or bypass of
              third-party detection. The 27-check inspector finds
              inconsistencies; it does not certify stealth. Always verify the
              behaviour of your own setup, including the proxy you attach.
            </p>
            <p>
              Product images on this site are captures of the macOS Hollow
              interface rendered with an offline preview model.
            </p>
          </section>

          <section id="questions" className="legal-section">
            <h2>FAQ</h2>
            <div className="mac-faq">
              {MAC_FAQS.map(({ q, a }) => (
                <details key={q}>
                  <summary>{q}</summary>
                  <p>
                    <InlineText text={a} />
                  </p>
                </details>
              ))}
            </div>
          </section>
        </article>
      </main>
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
              <p>
                Anti-detect browser profiles for Mac, with MCP tools for AI
                agents.
              </p>
            </div>
            <div className="footer-links">
              <Link href="/">Home</Link>
              <Link href="/antidetect-browser-for-mac">Mac</Link>
              <a href={downloadHref}>Download for macOS</a>
              <Link href="/terms">Terms of Service</Link>
              <Link href="/privacy">Privacy Policy</Link>
            </div>
          </div>
          <div className="footer-bottom">
            <span>© {new Date().getFullYear()} HOLLOW</span>
            <span>MACOS DOWNLOAD</span>
            <a href="#top">BACK TO TOP ↑</a>
          </div>
        </div>
      </footer>
    </div>
  );
}

function MacHeader() {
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
          <Link href="/">Home</Link>
          <Link href="/antidetect-browser-for-mac" aria-current="page">
            Mac
          </Link>
          <a href="#comparison">Compare</a>
          <a href="#fingerprint">Fingerprint</a>
          <a href="#agents">MCP</a>
          <a href="#questions">FAQ</a>
        </nav>
        <a href={downloadHref} className="header-cta">
          <Download size={15} /> Download for macOS
        </a>
        <button
          className="menu-toggle"
          onClick={() => setOpen(!open)}
          aria-expanded={open}
          aria-controls="mac-mobile-nav"
          aria-label={open ? "Close navigation" : "Open navigation"}
        >
          {open ? <X size={22} /> : <Menu size={22} />}
        </button>
      </div>
      {open && (
        <nav
          id="mac-mobile-nav"
          className="mobile-nav"
          aria-label="Mobile navigation"
          onClick={() => setOpen(false)}
        >
          <Link href="/">Home</Link>
          <a href="#comparison">Compare</a>
          <a href="#download">How to open</a>
          <a href="#fingerprint">Fingerprint</a>
          <a href="#agents">MCP</a>
          <a href="#questions">FAQ</a>
          <a href={downloadHref}>Download for macOS</a>
        </nav>
      )}
    </header>
  );
}
