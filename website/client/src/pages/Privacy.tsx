import { useEffect } from "react";
import { Link } from "wouter";
import { PRIVACY_PAGE } from "@shared/seo";
import { usePageMeta } from "@/usePageMeta";
import { ArrowLeft, FileText, Lock, Shield } from "lucide-react";

const LAST_UPDATED = "November 25, 2026";

const SECTIONS = [
  { id: "scope", label: "01 Scope" },
  { id: "local-first", label: "02 What Stays Local" },
  { id: "website-data", label: "03 Website Data" },
  { id: "third-parties", label: "04 Third Parties" },
  { id: "how-we-use", label: "05 How We Use Data" },
  { id: "cookies", label: "06 Cookies" },
  { id: "meta-pixel", label: "07 Meta Pixel" },
  { id: "sharing", label: "08 Data Sharing" },
  { id: "retention", label: "09 Retention" },
  { id: "rights", label: "10 Your Rights" },
  { id: "security", label: "11 Security" },
  { id: "children", label: "12 Children" },
  { id: "contact", label: "13 Contact" },
];

export default function Privacy() {
  usePageMeta(PRIVACY_PAGE);
  useEffect(() => {
    window.scrollTo(0, 0);
  }, []);

  return (
    <div id="top" className="legal-page">
      <header className="header">
        <div className="header-inner">
          <Link href="/" className="brand">
            <img
              src="/manus-storage/hollow-icon-128.webp"
              alt=""
              width={34}
              height={34}
            />
            <span>
              hollow<span className="brand-dot">.</span>
            </span>
          </Link>
          <nav className="desktop-nav" aria-label="Legal navigation">
            <Link href="/terms">Terms of Service</Link>
            <Link href="/privacy" aria-current="page">
              Privacy Policy
            </Link>
            <Link href="/orders">Purchase history</Link>
          </nav>
          <Link href="/" className="header-cta">
            <ArrowLeft size={15} /> Back to Hollow
          </Link>
        </div>
      </header>

      <main id="main" className="legal-main">
        <div className="legal-hero">
          <span className="eyebrow">
            <span className="eyebrow-dot" /> LEGAL · PRIVACY POLICY
          </span>
          <h1>
            Privacy Policy<span className="brand-dot">.</span>
          </h1>
          <p className="legal-lead">
            Hollow keeps your browser profiles on your own Mac. This Privacy
            Policy explains what stays on your computer, what limited details we
            handle when you visit{" "}
            <a href="https://hollowbrowser.com">hollowbrowser.com</a> or buy a
            subscription, and what choices you have over your data.
          </p>
          <div className="legal-meta">
            <span>
              <Shield size={13} /> EFFECTIVE: {LAST_UPDATED.toUpperCase()}
            </span>
            <span>DOMAIN: HOLLOWBROWSER.COM</span>
            <Link href="/terms" className="legal-meta-link">
              <FileText size={13} /> READ TERMS OF SERVICE →
            </Link>
          </div>
        </div>

        <div className="legal-summary">
          <div className="legal-summary-item">
            <Lock size={16} />
            <div>
              <strong>Zero cloud profile harvesting</strong>
              <p>
                Your browser profiles, history, cookies, device settings, and
                proxy passwords stay on your Mac—never uploaded to our servers.
              </p>
            </div>
          </div>
          <div className="legal-summary-item">
            <Shield size={16} />
            <div>
              <strong>Encrypted saved secrets</strong>
              <p>
                Proxy passwords, saved logins, cards, and closed-profile cookies
                are encrypted on disk with XChaCha20-Poly1305 and your Mac
                Keychain.
              </p>
            </div>
          </div>
          <div className="legal-summary-item">
            <FileText size={16} />
            <div>
              <strong>Local Mac app, standard website</strong>
              <p>
                Browser profiles stay on your computer. This website uses
                Cloudflare for hosting and the Meta Pixel to measure ads, as
                explained below.
              </p>
            </div>
          </div>
        </div>

        <nav className="legal-toc" aria-label="Sections">
          {SECTIONS.map(s => (
            <a key={s.id} href={`#${s.id}`} className="legal-toc-chip">
              <span aria-hidden="true">{s.label.slice(0, 2)}</span>{" "}
              {s.label.slice(3)}
            </a>
          ))}
        </nav>

        <article className="legal-body">
          <section id="scope" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                01
              </span>{" "}
              Scope of This Policy
            </h2>
            <p>
              This Privacy Policy applies to{" "}
              <a href="https://hollowbrowser.com">hollowbrowser.com</a>, our
              software distribution endpoints, customer support communications,
              and the Hollow desktop application for macOS, with Windows coming
              later (collectively, the &ldquo;Service&rdquo;).
            </p>
          </section>

          <section id="local-first" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                02
              </span>{" "}
              Data That Stays Strictly Local on Your Device
            </h2>
            <p>
              Hollow does <strong>not</strong> upload, sync, or harvest your
              browser workspace to Hollow servers. The following data remains
              exclusively under your control on your local machine:
            </p>
            <ul>
              <li>
                <strong>Browser profiles &amp; browsing activity:</strong>{" "}
                Profile metadata, Chromium user-data directories, browsing
                history, bookmarks, downloads, cached files, and
                localStorage/IndexedDB state;
              </li>
              <li>
                <strong>Cookies &amp; sessions:</strong> Live browser cookies
                and offline-staged cookie imports;
              </li>
              <li>
                <strong>Proxy credentials &amp; network routes:</strong> Proxy
                hosts, ports, usernames, and passwords (encrypted locally using
                XChaCha20-Poly1305 with your operating system keychain or local
                key file);
              </li>
              <li>
                <strong>
                  Fingerprint, Geo Identity &amp; agent configurations:
                </strong>{" "}
                Custom User-Agent strings, hardware/WebGL settings, 64-bit noise
                seeds, Geo Identities, AI provider API keys, and local agent
                task history;
              </li>
              <li>
                <strong>Local API &amp; MCP traffic:</strong> Communication
                between HollowApp, the loopback REST API (<code>127.0.0.1</code>
                ), and stdio MCP clients (<code>hollow-mcp</code>) never leaves
                your machine unless you explicitly expose it. A cloud model only
                receives the prompt and page text when you configure one.
              </li>
            </ul>
          </section>

          <section id="website-data" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                03
              </span>{" "}
              Information We Collect on hollowbrowser.com
            </h2>
            <p>
              When you visit{" "}
              <a href="https://hollowbrowser.com">hollowbrowser.com</a>,
              download Hollow packages, contact support, or complete a paid
              checkout (when enabled), we may process limited information:
            </p>
            <ul>
              <li>
                <strong>Edge delivery &amp; security telemetry:</strong>{" "}
                Standard HTTP request metadata processed by our infrastructure
                provider (Cloudflare), such as IP address, user-agent, requested
                path, timestamp, and security/DDoS signals, as well as
                aggregate, privacy-preserving page performance metrics;
              </li>
              <li>
                <strong>
                  Purchase &amp; licensing details (when paid billing is
                  active):
                </strong>{" "}
                Your email address, order identifier, subscription status,
                billing country, and transaction metadata required to deliver
                your Access Key and display purchase history. Payment card
                numbers are collected directly by our payment processor (such as
                Stripe) and are never stored on Hollow servers;
              </li>
              <li>
                <strong>Support correspondence:</strong> Information you
                voluntarily include when you email{" "}
                <a href="mailto:support@hollowbrowser.com">
                  support@hollowbrowser.com
                </a>{" "}
                or{" "}
                <a href="mailto:privacy@hollowbrowser.com">
                  privacy@hollowbrowser.com
                </a>
                .
              </li>
              <li>
                <strong>Advertising measurement:</strong> When you visit this
                website, the Meta Pixel (described in the Meta Pixel section)
                may send page-visit information to Meta, as set out below.
              </li>
            </ul>
          </section>

          <section id="third-parties" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                04
              </span>{" "}
              Third-Party Services You Connect Inside Hollow
            </h2>
            <p>
              Inside the desktop application, Hollow only makes outbound network
              requests that you initiate or configure:
            </p>
            <ul>
              <li>
                <strong>Websites &amp; proxies:</strong> Traffic from launched
                browser windows travels directly (or through the HTTP/SOCKS5
                proxy you attach) to the websites you visit;
              </li>
              <li>
                <strong>AI model providers (optional):</strong> If you run Grok
                Build or another agent with a cloud provider (such as xAI,
                OpenRouter, or OpenAI) using your sign-in or your own API key,
                the task prompt and a text snapshot of the page are sent
                directly from your Mac to that provider under its privacy
                policy. Screenshots stay on your Mac. Agent notes for a profile
                stay in that profile’s folder on your Mac. If you use a local
                model (such as Ollama or LM Studio), the model call stays on
                your computer;
              </li>
              <li>
                <strong>Browser engine downloads:</strong> Downloading a pinned
                Chrome for Testing build fetches binaries directly from
                Google&apos;s distribution endpoints.
              </li>
            </ul>
          </section>

          <section id="how-we-use" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                05
              </span>{" "}
              How We Use Information
            </h2>
            <p>
              We use the limited website and billing information we process only
              to:
            </p>
            <ul>
              <li>
                Serve the Hollow website and deliver macOS software downloads
                (Windows is coming later);
              </li>
              <li>
                Process subscriptions, issue Access Keys, and provide purchase
                receipts;
              </li>
              <li>
                Protect our website and download endpoints against abuse,
                scraping, and DDoS;
              </li>
              <li>
                Respond to support requests, bug reports, and legal obligations.
              </li>
            </ul>
            <p>
              We do <strong>not</strong> sell your personal information. We use
              the Meta Pixel so that advertising on Meta properties can be
              measured, which means page-visit information is sent to Meta as
              described in the Meta Pixel section below.
            </p>
          </section>

          <section id="cookies" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                06
              </span>{" "}
              Cookies on hollowbrowser.com
            </h2>
            <p>
              When account sign-in or checkout is enabled, strictly necessary
              HttpOnly session cookies may be set to authenticate your session
              and display your purchase history on <code>/orders</code>. The
              Meta Pixel, described in the next section, may also store or read
              identifiers such as <code>_fbp</code> in your browser so Meta can
              measure advertising.
            </p>
          </section>

          <section id="meta-pixel" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                07
              </span>{" "}
              Meta Pixel
            </h2>
            <p>
              <a href="https://hollowbrowser.com">hollowbrowser.com</a> uses the
              Meta Pixel (a tag from Meta Platforms, Inc.) on every page,
              including this policy, the Terms of Service, the Mac landing page,
              and the not-found page. We use it to measure whether advertising
              on Meta properties (such as Facebook or Instagram) brought people
              to this website, and which pages were viewed.
            </p>
            <p>
              When the pixel runs, Meta may receive your IP address, browser and
              device information, the page address, and a pixel or cookie
              identifier. Meta processes that information under its own privacy
              policy. We do not use the pixel to collect payment card details or
              account passwords, and it is not loaded inside the Hollow desktop
              application.
            </p>
            <p>
              You can block or delete advertising cookies in your browser
              settings, and, where Meta provides them, through Meta&apos;s ad
              preferences or a browser&apos;s tracking-prevention controls.
            </p>
          </section>

          <section id="sharing" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                08
              </span>{" "}
              Data Sharing &amp; Service Providers
            </h2>
            <p>
              We share information only in the following narrow circumstances:
            </p>
            <ul>
              <li>
                <strong>Infrastructure &amp; hosting:</strong> Cloudflare
                (Workers, R2 object storage, DNS, and edge security) to host the
                website and deliver software packages;
              </li>
              <li>
                <strong>Advertising measurement:</strong> Meta Platforms, Inc.,
                which receives the page-visit information described in the Meta
                Pixel section so that ads on Meta properties can be measured;
              </li>
              <li>
                <strong>Payment processing (when active):</strong> Stripe or our
                designated payment processor to process subscription payments
                and prevent payment fraud;
              </li>
              <li>
                <strong>Legal requirements:</strong> When required to comply
                with a valid legal obligation, court order, or lawful government
                request, or to protect the rights and safety of Hollow and its
                users.
              </li>
            </ul>
          </section>

          <section id="retention" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                09
              </span>{" "}
              Data Retention &amp; Deletion
            </h2>
            <p>
              <strong>Local workspace data:</strong> Retained solely on your
              device until you delete a profile, clear data, or remove the
              Hollow application support directory.
            </p>
            <p>
              <strong>Website &amp; billing records:</strong> Operational edge
              logs are retained for short security windows by our hosting
              provider. Transaction and invoicing records are retained for as
              long as needed to maintain your subscription and satisfy tax,
              accounting, and legal record-keeping obligations. Support emails
              are deleted upon request once no longer required to resolve your
              inquiry.
            </p>
          </section>

          <section id="rights" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                10
              </span>{" "}
              Your Privacy Rights
            </h2>
            <p>
              Depending on where you live (including the EEA, UK, California, or
              Australia), you may have the right to request access to,
              correction of, export of, or deletion of personal information we
              hold about you, or to object to or restrict certain processing.
            </p>
            <p>
              Because Hollow does not store your desktop profiles on our
              servers, you can inspect, export, or permanently delete all local
              workspace data directly on your own machine at any time. For
              website, billing, or support data requests, email{" "}
              <a href="mailto:privacy@hollowbrowser.com">
                privacy@hollowbrowser.com
              </a>{" "}
              and we will respond within 30 days.
            </p>
          </section>

          <section id="security" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                11
              </span>{" "}
              Security
            </h2>
            <p>
              We apply modern transport and application security controls across{" "}
              <a href="https://hollowbrowser.com">hollowbrowser.com</a> (strict
              HTTPS/HSTS, Content Security Policy, authenticated loopback tokens
              in the desktop app, and authenticated AEAD encryption for locally
              stored proxy secrets). No method of electronic transmission or
              storage is 100% infallible, so please also keep your operating
              system and Access Keys secure.
            </p>
          </section>

          <section id="children" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                12
              </span>{" "}
              Children&apos;s Privacy
            </h2>
            <p>
              The Service is not directed to children under 16 years of age, and
              we do not knowingly collect personal information from children
              under 16. If you believe a child has provided personal data to us,
              please contact{" "}
              <a href="mailto:privacy@hollowbrowser.com">
                privacy@hollowbrowser.com
              </a>{" "}
              so we can delete it.
            </p>
          </section>

          <section id="contact" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                13
              </span>{" "}
              Updates &amp; Contact
            </h2>
            <p>
              We may update this Privacy Policy periodically as the Service
              evolves. We will update the &ldquo;Effective&rdquo; date at the
              top of this page whenever material changes are made.
            </p>
            <p>
              For privacy inquiries or data rights requests, contact{" "}
              <a href="mailto:privacy@hollowbrowser.com">
                privacy@hollowbrowser.com
              </a>
              . For general product or billing questions, contact{" "}
              <a href="mailto:support@hollowbrowser.com">
                support@hollowbrowser.com
              </a>
              .
            </p>
          </section>
        </article>
      </main>

      <footer className="footer">
        <div className="section-wrap">
          <div className="footer-top">
            <div>
              <Link href="/" className="brand">
                <img
                  src="/manus-storage/hollow-icon-128.webp"
                  alt=""
                  width={34}
                  height={34}
                />
                <span>
                  hollow<span className="brand-dot">.</span>
                </span>
              </Link>
              <p>
                Separate browser profiles and AI tools for macOS. Windows coming
                later.
              </p>
            </div>
            <div className="footer-links">
              <Link href="/">Home</Link>
              <Link href="/antidetect-browser-for-mac">Mac</Link>
              <Link href="/orders">Purchase history</Link>
              <Link href="/terms">Terms of Service</Link>
              <Link href="/privacy">Privacy Policy</Link>
            </div>
          </div>
          <div className="footer-bottom">
            <span>© {new Date().getFullYear()} HOLLOW</span>
            <span>HOLLOWBROWSER.COM</span>
            <a href="#top">BACK TO TOP ↑</a>
          </div>
        </div>
      </footer>
    </div>
  );
}
