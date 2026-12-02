import { useEffect, useState } from "react";
import { Link } from "wouter";
import { Download, Menu, X } from "lucide-react";
import { MAC_PAGE } from "@shared/seo";
import { MAC_FAQS, MAC_MCP_SNIPPET } from "@shared/macCopy";
import { usePageMeta } from "@/usePageMeta";

const logo = "/icon-192.png";
const downloadHref = "/downloads/Hollow-macOS.dmg";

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
            <Link href="/">Hollow Browser</Link> is a local-first anti-detect
            browser for Mac: a native workspace with isolated profiles, 48
            Chrome 146 hardware blueprints, an opt-in Hollow Engine native
            Chromium fork, and 70 native MCP tools for AI agents. The macOS
            download is <code>Hollow.app</code> inside{" "}
            <code>Hollow-macOS.dmg</code>. Hardware presets include macOS M1,
            M2, M3 and M4 Pro/Max, along with Windows, Android and Linux
            presets. A Windows app download is not available yet. Subscriptions
            are US$9.99 per month via Stripe Checkout (plus applicable tax
            calculated at checkout), with an access key issued after payment
            confirmation.
          </p>
          <div className="legal-actions">
            <a className="button primary" href={downloadHref}>
              <Download size={16} /> Download for macOS
            </a>
            <a className="button secondary" href="#open">
              How to open it
            </a>
            <a className="text-link bright" href="/#availability">
              Subscribe — US$9.99 / mo
            </a>
          </div>
        </div>

        <article className="legal-body">
          <section id="download" className="legal-section">
            <h2>What you can download today</h2>
            <p>
              The macOS package is <code>Hollow.app</code> (.dmg).{" "}
              <a href={downloadHref}>Download for macOS</a>. The homepage
              describes it as a native macOS workspace for browser profiles,
              identity signals and cookie tools. Hollow does not publish a
              minimum macOS version, a RAM figure, or a separate Intel
              installer.
            </p>
            <p>
              A Windows app download is not available yet. This page stays on
              the Mac app. Monthly subscriptions are handled through Stripe
              Checkout from the{" "}
              <a href="/#availability">homepage availability section</a>.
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
                These are captures of the macOS Hollow interface rendered with
                an offline preview model.
              </figcaption>
            </figure>
          </section>

          <section id="open" className="legal-section">
            <h2>How to open Hollow on macOS</h2>
            <p>
              The download is <code>Hollow.app</code> inside{" "}
              <code>Hollow-macOS.dmg</code>. The site does not publish a
              checksum. Open the app with these steps:
            </p>
            <ol>
              <li>
                Open <code>Hollow-macOS.dmg</code> and drag{" "}
                <code>Hollow.app</code> to Applications.
              </li>
              <li>
                Control-click <code>Hollow.app</code> and choose Open.
              </li>
              <li>
                If macOS still blocks it, open System Settings → Privacy &amp;
                Security and click Open Anyway.
              </li>
            </ol>
          </section>

          <section id="profiles" className="legal-section">
            <h2>What each Mac profile isolates</h2>
            <p>
              Each profile can have its own settings, color badge, window
              geometry and a dedicated browser data directory. Ordinary Chrome
              or Safari profiles separate cookies and site storage. They still
              share the machine fingerprint and usually the same IP. Hollow adds
              fingerprint controls and an optional proxy and geo identity on top
              of that separation.
            </p>
            <p>
              Cookie Studio imports and exports Netscape or JSON jars. In a
              running profile you can inspect, delete, clear or export cookies.
              Imports made while the profile is stopped are encrypted in offline
              staging and hydrated via CDP before the next launch.
            </p>
            <p>
              Proxy route locks use HTTP CONNECT or SOCKS5h, with
              XChaCha20-Poly1305 encrypted write-only credentials, automatic
              retry on transient upstream drops, a Require proxy lock, and the
              verified egress IP captured on launch. Require proxy blocks an
              accidental direct connection. Non-proxied WebRTC UDP and QUIC are
              suppressed automatically. Geo Identities bundle timezone,
              Accept-Language, GPS coordinates and claimed OS, and can match
              language and timezone to the verified proxy egress country.
            </p>
            <p>
              Stopped profiles can be exported as portable archives (settings,
              fingerprint seeds, geo identities, staged cookies and
              Require-proxy locks) and inspected before import. The
              origin-pinned Secret Vault stores encrypted usernames, passwords,
              TOTP secrets and tokens, injected locally and not exposed to LLM
              prompts.
            </p>
          </section>

          <section id="fingerprint" className="legal-section">
            <h2>Hardware, Hollow Engine &amp; fingerprint controls on a Mac</h2>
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
              Manual controls editable directly in Hollow.app and the localhost
              web panel include CPU cores / <code>hardwareConcurrency</code>{" "}
              (1–128), RAM / <code>deviceMemory</code>, logical screen
              resolution (200–16384 px), PCI-ID ANGLE WebGL vendor and renderer
              strings, OS-aligned JS font allowlists, 48-key keyboard layout
              maps, a user-agent string with Sec-CH-UA alignment, and Navigator
              properties. Each profile can run on Standard (Vendored) Chromium
              or opt in to the Hollow Engine Chromium 146 fork, which reads a{" "}
              <code>0600</code> atomic <code>fingerprint.json</code> contract
              via <code>--hollow-fingerprint=&lt;path&gt;</code> to apply UA,
              Client Hints, navigator hardware, timezone/locale, WebGL GPUInfo,
              and seeded noise PRNG natively at startup before any page script
              runs. Hollow warns if a user-agent conflicts with an attached Geo
              Identity. Optional 64-bit noise covers Canvas 2D, AudioContext,
              DOM ClientRects and MediaDevices, applied across main documents,
              iframes and Web Workers, with WebGL canvas isolation. Hollow does
              not publish a test that a Windows preset on a Mac is as consistent
              as a macOS preset.
            </p>
            <p>
              More of the same controls are on the{" "}
              <a href="/#profile-settings">profile settings</a> section of the
              homepage.
            </p>
          </section>

          <section id="inspector" className="legal-section">
            <h2>Inspect the profile before you rely on it</h2>
            <p>
              The 27-check live Fingerprint Inspector checks a running profile
              for inconsistencies. It does not certify stealth. The 4-pillar,
              10-gate Coherence Audit scores IP &amp; Network, Transport Wire,
              Browser &amp; Hardware, and Storage Maturity with one-click
              Auto-fix Issues. It can run offline or live via CDP, and it
              includes workspace IP-collision checks.
            </p>
            <p>
              Selective WAF purge clears stale third-party clearance tokens
              (such as Cloudflare, DataDome or Akamai) while preserving site
              login cookies. Configuring browser signals does not guarantee
              anonymity or bypass of third-party detection; verify each setup
              before relying on it.
            </p>
          </section>

          <section id="agents" className="legal-section">
            <h2>Built-in agents &amp; 70 MCP tools, on the same profiles</h2>
            <p>
              The adaptive Profile Agent runs multi-step browser tasks inside a
              profile with inline model switching, three-state autonomy
              (Hands-free / Quick skim / Ask first), direct file staging into{" "}
              <code>task-uploads/</code>, and a Live Steer bar streaming SSE
              events. Runtime guardrails include Stall &amp; 2-step cycle
              auto-recovery, origin-cached SQLite memory recall, per-endpoint
              JSON/vision capability memoization, upfront{" "}
              <code>result_json</code> completion proofs, and per-task token/USD
              budget circuit breakers. It can use local Ollama, vLLM or LM
              Studio, or hosted OpenRouter or OpenAI. The homepage demo
              describes a run with Local Ollama Vision (
              <code>qwen2.5-vl:32b</code>). See the{" "}
              <a href="/#automation">automation section</a> on the homepage for
              walkthroughs.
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
              that work across more than one profile. The homepage snippet is:
            </p>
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
          </section>

          <section id="pricing" className="legal-section">
            <h2>Subscription pricing</h2>
            <p>
              Hollow is US$9.99 per month via Stripe Checkout (plus applicable
              tax calculated automatically at checkout), with an access key
              issued immediately after payment confirmation. Subscribe from the{" "}
              <a href="/#availability">homepage download section</a>. This site
              does not publish a price comparison with other browsers.
            </p>
          </section>

          <section id="comparison" className="legal-section">
            <h2>Hollow and other Mac anti-detect browsers</h2>
            <p>
              Hollow is a local-first Mac workspace: profiles you can inspect,
              fingerprint controls you can read, and native MCP tools plus a
              built-in Profile Agent on those same profiles. An agent task and a
              check you run by hand can share one data directory, one proxy lock
              and one fingerprint setup. It is not a cloud suite, and it does
              not claim to be the best anti-detect browser for Mac.
            </p>
            <p>
              This site does not publish a comparison with Multilogin, GoLogin
              or AdsPower, and it does not publish benchmark scores. Read the{" "}
              <Link href="/">Hollow homepage</Link> for the product as it is
              described today, and use the inspector on your own profile before
              you rely on a setup.
            </p>
          </section>

          <section id="limits" className="legal-section">
            <h2>What Hollow does not promise</h2>
            <p>
              Hollow is designed for profile separation and configuration
              visibility; it does not guarantee anonymity or bypass of
              third-party detection. Always verify the behavior of your own
              setup. The 27-check inspector checks inconsistencies; it does not
              certify stealth.
            </p>
            <p>
              Product images are captures of the macOS Hollow interface rendered
              with an offline preview model. The site does not list a separate
              Intel Mac build. A Windows app download is not available yet.
            </p>
          </section>

          <section id="questions" className="legal-section">
            <h2>Questions</h2>
            <div className="mac-faq">
              {MAC_FAQS.map(({ q, a }) => (
                <details key={q}>
                  <summary>{q}</summary>
                  <p>{a}</p>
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
          <a href="#fingerprint">Fingerprint</a>
          <a href="#agents">MCP</a>
          <a href="#questions">Questions</a>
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
          <a href="#open">How to open</a>
          <a href="#fingerprint">Fingerprint</a>
          <a href="#agents">MCP</a>
          <a href="#questions">Questions</a>
          <a href={downloadHref}>Download for macOS</a>
        </nav>
      )}
    </header>
  );
}
