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
import { MacDownloadEmailForm } from "@/components/EarlyAccessForm";
import { SiteFooterLinks } from "@/components/SiteChrome";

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
            Hollow is an anti-detect browser made for Macs with Apple silicon.
            You get unlimited separate profiles—each with its own device
            settings, proxy, and cookies—plus an optional Hollow Engine browser
            build, native Grok Build (<code>Grok 4.6 / 4.5</code> over ACP with
            a Seatbelt-isolated <code>grok_workspace</code> and{" "}
            <code>GROK.md</code> memory) inside a four-tier AI harness, and 76
            MCP tools. Start a 7-day trial with no card, then US$9.99 a month.
            If you need a free plan, cloud-synced team profiles, or a Windows or
            Linux app today, compare GoLogin, Octo Browser, Dolphin Anty, and
            Donut in the <a href="#comparison">table below</a>.
          </p>
          <p className="legal-lead">
            Hollow is the Mac app from <Link href="/">hollowbrowser.com</Link>.
            Other products share the name Hollow; this page only covers the
            macOS app you download here.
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
          <MacDownloadEmailForm />
        </div>

        <article className="legal-body">
          <section id="comparison" className="legal-section">
            <h2>Comparison</h2>
            <p>
              Details for Hollow come from this site and the current{" "}
              <code>Hollow-macOS.dmg</code> download (checked on 2 December
              2026). Competitor details were checked on each company&apos;s own
              website on the same date, with links listed below. Prices are
              starting monthly rates before tax unless noted, and can change—so
              always check each vendor&apos;s pricing page before buying.
            </p>
            <div className="mac-compare-wrap">
              <table className="mac-compare">
                <caption>
                  Starting prices and platform details for Hollow and four other
                  Mac anti-detect browsers, checked on 2 December 2026.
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
              Hollow details come from this site, and the macOS requirement,
              Apple silicon architecture, and Developer ID signature were
              checked on the public <code>Hollow-macOS.dmg</code> on 2 December
              2026. Competitor details came from these pages on the same date:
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
            <h2>A native Mac app, not a cloud dashboard</h2>
            <p>
              Hollow runs locally on your Mac. You download{" "}
              <code>Hollow.app</code> inside <code>Hollow-macOS.dmg</code>, keep
              every profile in its own folder on your Mac, and check its
              fingerprint, proxy, and cookies before you use it.
            </p>
            <p>
              The app is built for Apple silicon Macs (M1 and newer) running
              macOS 14.0 or later. Device presets include Mac M1–M4 Pro,
              Windows, Linux, and Android setups. Because the installer is Apple
              silicon only, it will not run on Intel Macs. A Windows client is
              in developer preview (built from source), and an iOS companion app
              is in preview; see <Link href="/download">all platforms</Link>.
            </p>
            <p>
              The current download is signed with an Apple Developer ID
              certificate but is not yet notarized, so macOS blocks the first
              open. To get started:
            </p>
            <ol>
              <li>
                Open <code>Hollow-macOS.dmg</code> and drag{" "}
                <code>Hollow.app</code> into Applications.
              </li>
              <li>
                Control-click <code>Hollow.app</code> and choose Open. If macOS
                still blocks it, go to System Settings → Privacy &amp; Security
                and click Open Anyway.
              </li>
              <li>
                Start the 7-day trial with no card, or sign in with your billing
                email and the Access Key you receive after Stripe Checkout.
              </li>
            </ol>
            <p>
              You can always grab the official download from{" "}
              <Link href="/">the Hollow homepage</Link>. We do not publish a
              separate file checksum on this site.
            </p>
            <figure>
              <img
                src="/manus-storage/screen-workspace-light.webp"
                alt="Hollow on macOS in light mode using sample data"
                width={2160}
                height={1350}
                loading="lazy"
                decoding="async"
              />
              <figcaption>
                Screenshots on this site are taken from the real Hollow Mac app
                using sample data.
              </figcaption>
            </figure>
          </section>
          <section id="profiles" className="legal-section">
            <h2>What each profile keeps separate</h2>
            <p>
              Regular Chrome or Safari profiles keep cookies and site storage
              apart, but they still share your Mac&apos;s hardware details and
              usually the same IP address. Hollow gives every profile its own
              browser folder, colour tag, folders, window size, device settings,
              and optional proxy and location.
            </p>
            <ul>
              <li>
                <strong>Cookies.</strong> Import or export cookies in Netscape
                or JSON format. While a profile is open, you can search, delete,
                clear, or export cookies. If you import cookies while a profile
                is closed, Hollow saves them encrypted on disk and loads them
                automatically the next time you start that profile.
              </li>
              <li>
                <strong>Proxies.</strong> Connect each profile over HTTP or
                SOCKS5 with encrypted saved passwords, automatic retries if a
                proxy briefly drops, and an exit IP check on launch. Turning on
                Require proxy stops the browser from opening over your direct
                connection by mistake, and non-proxied WebRTC UDP traffic is
                blocked automatically.
              </li>
              <li>
                <strong>Locations &amp; timezones.</strong> Save timezone,
                browser language, GPS coordinates, and operating system together
                as reusable locations—and optionally match timezone and language
                to your proxy&apos;s country automatically.
              </li>
              <li>
                <strong>Profile backups.</strong> Export any closed profile
                (settings, noise seed, location, imported cookies, and proxy
                lock) to a single file and preview what&apos;s inside before
                importing it on another Mac.
              </li>
              <li>
                <strong>Saved passwords &amp; cards.</strong> Store usernames,
                passwords, 2FA codes, tokens, and payment cards encrypted on
                your Mac. Hollow fills them directly on matching sites so AI
                models never see your real secrets.
              </li>
            </ul>
            <p>
              A 53-check coherence audit checks a running profile for mismatched
              settings; it does not certify stealth. Pre-launch health checks
              look across your proxy, browser headers, hardware settings, and
              cookies, warn if two profiles share the same IP, and let you clear
              old Cloudflare, DataDome, or Akamai challenge cookies without
              logging you out of your accounts.
            </p>
            <p>
              Changing browser settings does not guarantee anonymity or bypass
              of third-party detection. Always test your own setup before
              relying on it.
            </p>
          </section>

          <section id="fingerprint" className="legal-section">
            <h2>Device presets, Hollow Engine &amp; browser settings</h2>
            <p>
              Every profile has a clean settings panel with four tabs—Route,
              Device, Health, and Agent—that you can open with a click or by
              pressing <code>⌘K</code>. You can start from 48 Chrome 146 device
              presets (15 Mac M1–M4 Pro/Max, 15 Windows NVIDIA/AMD/Intel, 15
              Android phones, and 3 Linux setups) plus 30 common everyday
              configs.
            </p>
            <p>
              If you prefer to set values by hand, you can adjust CPU cores (
              <code>hardwareConcurrency</code>, 1–128), memory (
              <code>deviceMemory</code>), screen size (200–16384 px), WebGL
              graphics strings, font lists, keyboard layouts, user-agent, Client
              Hints, and Navigator fields. Each profile can use standard
              Chromium or switch on the Hollow Engine Chromium 146 build so
              those settings apply right when the browser starts. Hollow warns
              you if your user-agent disagrees with your chosen location, and
              optional 64-bit noise keeps Canvas, audio, layout, and media
              device readings steady per profile across tabs, iframes, and
              workers.
            </p>
            <p>
              We don&apos;t claim a Windows preset running on a Mac looks
              identical to a real Windows PC. If most of your work needs Windows
              profiles, running them on a Windows machine is the safer bet.
            </p>
          </section>

          <section id="agents" className="legal-section">
            <h2>
              Native Grok Build, four-tier AI harness &amp; 76 MCP tools, on the
              same profiles
            </h2>
            <p>
              What makes Hollow practical is simple: an AI task and your own
              manual browsing share the exact same profile folder, proxy lock,
              and browser settings on your Mac.
            </p>
            <p>
              The built-in agent carries out multi-step tasks inside a profile
              while streaming each step live. It tries a recorded playbook
              first, then native Tier 1 <strong>Grok Build</strong> (
              <code>grok agent stdio</code> with <code>Grok 4.6</code> and{" "}
              <code>Grok 4.5</code> via xAI OAuth sign-in or API key, confined
              by macOS Seatbelt to that profile&apos;s{" "}
              <code>grok_workspace/</code> with persistent <code>GROK.md</code>{" "}
              site notes, read-only <code>SKILL.md</code> playbooks, and a
              14-tool worker MCP fence), then Claude, Codex, or OpenCode over
              ACP, then a model you choose: Ollama, vLLM, LM Studio, OpenRouter,
              or OpenAI. You can review and edit Grok Build&apos;s proposed plan
              steps before execution, and if a reply does not match the expected
              result, Hollow asks once to repair it, then stops.
            </p>
            <p>
              Hollow also includes 76 MCP tools (<code>hollow-mcp</code>) for
              Claude Desktop, Cursor, Codex, or your own scripts, plus a local
              REST API at <code>127.0.0.1:8787</code> with per-profile{" "}
              <code>hlw_tok_</code> tokens and a localhost web panel. You can
              control tabs step by step (click, type, press keys, choose menus,
              scroll, upload files, handle pop-ups, and take screenshots),
              record steps to replay later, and split one job across profiles
              with a shard value, a completion webhook, and checksummed
              downloads.
            </p>
            <p>Here is the MCP config for Claude Desktop, Cursor, or Codex:</p>
            <div
              className="code-panel"
              role="region"
              aria-label="hollow-mcp stdio configuration"
            >
              <div className="code-panel-bar">
                <span>mcp_config.json</span>
                <span>STDIO · LOCAL ONLY</span>
              </div>
              <pre>
                <code>{MAC_MCP_SNIPPET}</code>
              </pre>
            </div>
            <p>
              All MCP and local API traffic stays on your Mac unless you choose
              to share it over a tunnel.
            </p>
          </section>

          <section id="pricing" className="legal-section">
            <h2>Pricing</h2>
            <p>
              Start with a 7-day trial, no card required. Then Hollow is US$9.99
              a month through Stripe Checkout (plus any local tax calculated at
              checkout), with unlimited profiles and no per-seat fees. There is
              no ongoing free plan. Right after payment, you get your Access Key
              on the confirmation page and by email—just open{" "}
              <code>Hollow.app</code> and sign in with your billing email and
              that key. You can view receipts or cancel anytime in the Stripe
              Billing Portal.
            </p>
            <p>
              The Windows client and iOS companion are previews and are not sold
              separately. See <Link href="/pricing">pricing</Link> for the full
              details.
            </p>
          </section>

          <section id="audience" className="legal-section">
            <h2>Who Hollow is for</h2>
            <ul>
              <li>
                People who want truly separate browser profiles on their own
                Mac, with separate cookies, proxies, and device settings for
                each account.
              </li>
              <li>
                People who want to see and control every browser setting—from
                encrypted cookie imports and proxy locks to WebGL and user-agent
                fields.
              </li>
              <li>
                People who want AI tools built into the same browser profiles:
                native Grok Build (<code>Grok 4.6 / 4.5</code>) in a
                Seatbelt-isolated workspace, a four-tier harness, 76 MCP tools
                for Claude, Cursor, or Codex, and a local API at{" "}
                <code>127.0.0.1:8787</code>.
              </li>
              <li>
                Solo users and small setups on Apple silicon Macs (macOS 14+)
                who prefer keeping data on their own disk for a flat US$9.99 a
                month with unlimited profiles.
              </li>
            </ul>
            <h2>Who Hollow is not for</h2>
            <ul>
              <li>
                Teams that need cloud-synced profiles, shared logins, and a web
                dashboard across lots of computers—GoLogin and Octo Browser are
                built for that.
              </li>
              <li>
                Anyone looking for a free plan—GoLogin and Dolphin Anty offer
                free 3-profile plans, and Donut is free for personal use.
              </li>
              <li>
                Intel Mac owners—the current app is Apple silicon only and will
                not open on Intel Macs.
              </li>
              <li>
                Anyone who needs a supported Windows or Linux app today—the
                Windows client is a developer preview built from source, with no
                release date set yet.
              </li>
              <li>
                Anyone looking for a guarantee that accounts can never be linked
                or that bot detection will always be bypassed. Hollow does not
                promise that, so please don&apos;t buy it expecting that.
              </li>
            </ul>
          </section>

          <section id="limits" className="legal-section">
            <h2>What Hollow does not promise</h2>
            <p>
              Hollow is built to keep profiles separate and make browser
              settings easy to inspect. It does not guarantee anonymity or
              bypass of third-party detection, and the 53-check audit spots
              mismatches—it does not certify stealth. Always test your own setup
              and proxy before relying on it.
            </p>
            <p>
              Screenshots on this site show the real Hollow Mac app using sample
              data.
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
              <a href={downloadHref}>Download for macOS</a>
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
          <Link href="/automation">Automation</Link>
          <Link href="/integrations">Integrations</Link>
          <Link href="/pricing">Pricing</Link>
          <Link href="/download">Download</Link>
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
          <Link href="/automation">Automation</Link>
          <Link href="/integrations">Integrations</Link>
          <Link href="/self-host">Self-host</Link>
          <Link href="/pricing">Pricing</Link>
          <Link href="/download">All platforms</Link>
          <a href={downloadHref}>Download for macOS</a>
        </nav>
      )}
    </header>
  );
}
