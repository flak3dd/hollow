import { useEffect } from "react";
import { Link } from "wouter";
import { TERMS_PAGE } from "@shared/seo";
import { usePageMeta } from "@/usePageMeta";
import { ArrowLeft, FileText, Shield } from "lucide-react";

const LAST_UPDATED = "November 23, 2026";

const SECTIONS = [
  { id: "acceptance", label: "01 Acceptance" },
  { id: "service", label: "02 The Service" },
  { id: "access", label: "03 Accounts & Keys" },
  { id: "billing", label: "04 Pricing & Billing" },
  { id: "license", label: "05 License" },
  { id: "acceptable-use", label: "06 Acceptable Use" },
  { id: "third-party", label: "07 Third-Party Services" },
  { id: "local-security", label: "08 Local Data" },
  { id: "ip", label: "09 Intellectual Property" },
  { id: "disclaimers", label: "10 Disclaimers" },
  { id: "liability", label: "11 Liability" },
  { id: "termination", label: "12 Termination" },
  { id: "changes", label: "13 Changes & Contact" },
];

export default function Terms() {
  usePageMeta(TERMS_PAGE);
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
            <Link href="/terms" aria-current="page">
              Terms of Service
            </Link>
            <Link href="/privacy">Privacy Policy</Link>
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
            <span className="eyebrow-dot" /> LEGAL · TERMS OF SERVICE
          </span>
          <h1>
            Terms of Service<span className="brand-dot">.</span>
          </h1>
          <p className="legal-lead">
            These Terms of Service (&ldquo;Terms&rdquo;) govern your access to{" "}
            <a href="https://hollowbrowser.com">hollowbrowser.com</a>, software
            downloads, subscriptions, and the Hollow desktop application for
            macOS, with Windows coming later (collectively, the
            &ldquo;Service&rdquo;).
          </p>
          <div className="legal-meta">
            <span>
              <FileText size={13} /> EFFECTIVE: {LAST_UPDATED.toUpperCase()}
            </span>
            <span>DOMAIN: HOLLOWBROWSER.COM</span>
            <Link href="/privacy" className="legal-meta-link">
              <Shield size={13} /> READ PRIVACY POLICY →
            </Link>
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
          <section id="acceptance" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                01
              </span>{" "}
              Acceptance of Terms
            </h2>
            <p>
              By downloading, installing, accessing, or using Hollow or visiting{" "}
              <a href="https://hollowbrowser.com">hollowbrowser.com</a>, you
              agree to be bound by these Terms and our{" "}
              <Link href="/privacy">Privacy Policy</Link>. If you are using the
              Service on behalf of an organisation, you represent that you have
              authority to bind that organisation to these Terms. If you do not
              agree, do not download or use the Service.
            </p>
          </section>

          <section id="service" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                02
              </span>{" "}
              Description of the Service
            </h2>
            <p>
              Hollow is a local-first desktop browser-profile workspace for
              macOS (Windows is coming later). It enables users to create
              isolated browser profiles with configurable user-agent, hardware,
              WebGL, locale, geolocation, cookie, proxy routing, local API, MCP
              (Model Context Protocol), and AI automation settings. All browser
              profiles, session data, and encrypted proxy credentials are stored
              locally on your machine unless you explicitly export or connect
              them to a third-party service.
            </p>
          </section>

          <section id="access" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                03
              </span>{" "}
              Eligibility, Accounts &amp; Access Keys
            </h2>
            <p>
              You must be at least 16 years old (or the age of digital consent
              in your jurisdiction, if higher) and legally capable of entering
              into a binding agreement to use the Service.
            </p>
            <p>
              Where paid access requires an account or Access Key, you are
              responsible for keeping your Access Key and login credentials
              confidential and for all activity conducted under them. You may
              not share, resell, or publicly distribute a personal Access Key
              except where explicitly permitted by an enterprise or multi-seat
              license.
            </p>
          </section>

          <section id="billing" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                04
              </span>{" "}
              Subscriptions, Pricing &amp; Refunds
            </h2>
            <p>
              Certain releases or features of Hollow may be offered under a paid
              subscription plan (such as the planned US$9.99/month workspace
              plan) fulfilled via an Access Key. When paid checkout is active:
            </p>
            <ul>
              <li>
                <strong>Billing &amp; renewal:</strong> Subscriptions are billed
                in advance on a recurring monthly or annual cycle through our
                designated payment processor (such as Stripe) unless you cancel
                before the next renewal date.
              </li>
              <li>
                <strong>Cancellation:</strong> You may cancel your subscription
                at any time. Cancellation stops future renewals while preserving
                access through the end of your current paid billing period.
              </li>
              <li>
                <strong>Price changes:</strong> We will give reasonable advance
                notice before any subscription price increase takes effect on
                your next billing cycle.
              </li>
              <li>
                <strong>Refunds:</strong> Except where required by applicable
                consumer protection law (including statutory guarantees that
                cannot be excluded), subscription charges are non-refundable
                once an Access Key has been issued and activated. If you
                experience a technical failure or billing error, contact{" "}
                <a href="mailto:support@hollowbrowser.com">
                  support@hollowbrowser.com
                </a>{" "}
                within 14 days of purchase so we can review and resolve it.
              </li>
            </ul>
          </section>

          <section id="license" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                05
              </span>{" "}
              License Grant &amp; Restrictions
            </h2>
            <p>
              Subject to your compliance with these Terms and payment of any
              applicable fees, Hollow grants you a limited, non-exclusive,
              non-transferable, revocable license to download, install, and run
              the Hollow desktop software on devices you own or control for your
              lawful personal or internal business operations.
            </p>
            <p>
              Except as expressly permitted by applicable law, you agree not to:
            </p>
            <ul>
              <li>
                Copy, modify, distribute, sublicense, sell, rent, or lease the
                Hollow binaries or Access Keys to third parties;
              </li>
              <li>
                Circumvent, disable, or tamper with license verification,
                security controls, or access limits in the Service;
              </li>
              <li>
                Use Hollow trademarks, logos, or branding to imply endorsement
                or distribute unofficial builds.
              </li>
            </ul>
          </section>

          <section id="acceptable-use" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                06
              </span>{" "}
              Acceptable Use &amp; Lawful Conduct
            </h2>
            <div className="legal-callout">
              <strong>
                You are solely responsible for how you configure and use Hollow.
              </strong>{" "}
              Hollow is a general-purpose browser isolation, QA testing,
              privacy, and automation tool. You must comply with all applicable
              local, national, and international laws and regulations.
            </div>
            <p>You may not use the Service to:</p>
            <ul>
              <li>
                Engage in payment card fraud, identity theft, account takeover,
                credential stuffing, phishing, or unauthorised access to
                computer systems or accounts;
              </li>
              <li>
                Process, import, or traffic stolen credentials, compromised
                session cookies, or unlawfully obtained personal data;
              </li>
              <li>
                Launch denial-of-service attacks, distribute malware, spam, or
                interfere with the availability or integrity of third-party
                infrastructure;
              </li>
              <li>
                Violate applicable privacy, intellectual property,
                export-control, or sanctions laws.
              </li>
            </ul>
            <p>
              You are responsible for ensuring that your automated workflows,
              proxies, and browser sessions comply with the terms of any
              websites or services you choose to interact with.
            </p>
          </section>

          <section id="third-party" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                07
              </span>{" "}
              Third-Party Proxies, AI Providers &amp; Engines
            </h2>
            <p>
              Hollow allows you to connect your own HTTP/SOCKS5 proxies,
              Chromium browser engines, Chrome extensions, MCP clients, and
              local or cloud AI model providers (such as Ollama, LM Studio,
              OpenAI, OpenRouter, or Browser Use Cloud). Those third-party
              services are governed exclusively by their own terms and privacy
              policies. Hollow does not operate, resell, or warrant any
              third-party proxy network, AI provider, or target website, and is
              not responsible for fees, outages, rate limits, or data handling
              by third parties you configure.
            </p>
          </section>

          <section id="local-security" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                08
              </span>{" "}
              Local-First Storage &amp; Your Security
            </h2>
            <p>
              Because Hollow stores profiles, cookies, settings, and encrypted
              credentials locally on your device, you are responsible for
              maintaining backups of important data, securing your operating
              system user account and keychain, and handling exported profile
              archives safely. Portable profile archives are unsigned unless you
              encrypt or sign them yourself.
            </p>
          </section>

          <section id="ip" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                09
              </span>{" "}
              Intellectual Property
            </h2>
            <p>
              The Service, including its software code, visual design, Midnight
              Atlas interface, documentation, icons, and trademarks, is owned by
              Hollow and its licensors and is protected by copyright and
              intellectual property laws. Open-source components bundled with
              Hollow remain subject to their respective open-source licenses.
            </p>
          </section>

          <section id="disclaimers" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                10
              </span>{" "}
              Disclaimers
            </h2>
            <p>
              TO THE MAXIMUM EXTENT PERMITTED BY APPLICABLE LAW, THE SERVICE IS
              PROVIDED &ldquo;AS IS&rdquo; AND &ldquo;AS AVAILABLE&rdquo;
              WITHOUT WARRANTIES OF ANY KIND, WHETHER EXPRESS, IMPLIED, OR
              STATUTORY, INCLUDING IMPLIED WARRANTIES OF MERCHANTABILITY,
              FITNESS FOR A PARTICULAR PURPOSE, AND NON-INFRINGEMENT.
            </p>
            <p>
              Hollow provides profile configuration, isolation, and diagnostic
              tools, but makes no guarantee that any profile configuration,
              proxy, or automated workflow will remain undetected, avoid
              CAPTCHAs, or prevent restrictions or bans imposed by third-party
              websites or platforms.
            </p>
          </section>

          <section id="liability" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                11
              </span>{" "}
              Limitation of Liability
            </h2>
            <p>
              TO THE MAXIMUM EXTENT PERMITTED BY APPLICABLE LAW, IN NO EVENT
              WILL HOLLOW OR ITS CONTRIBUTORS BE LIABLE FOR ANY INDIRECT,
              INCIDENTAL, SPECIAL, CONSEQUENTIAL, OR PUNITIVE DAMAGES, OR FOR
              ANY LOSS OF PROFITS, REVENUE, DATA, ACCOUNTS, OR GOODWILL ARISING
              OUT OF OR RELATED TO YOUR USE OF THE SERVICE, EVEN IF ADVISED OF
              THE POSSIBILITY OF SUCH DAMAGES.
            </p>
            <p>
              OUR AGGREGATE LIABILITY FOR ANY CLAIM ARISING OUT OF OR RELATING
              TO THESE TERMS OR THE SERVICE WILL NOT EXCEED THE GREATER OF (A)
              THE TOTAL FEES YOU PAID TO HOLLOW IN THE TWELVE (12) MONTHS
              IMMEDIATELY PRECEDING THE EVENT GIVING RISE TO LIABILITY, OR (B)
              FIFTY U.S. DOLLARS (US$50). NOTHING IN THESE TERMS EXCLUDES
              LIABILITY THAT CANNOT BE EXCLUDED UNDER APPLICABLE LAW.
            </p>
          </section>

          <section id="termination" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                12
              </span>{" "}
              Suspension &amp; Termination
            </h2>
            <p>
              You may stop using Hollow and uninstall the software at any time.
              We may suspend or terminate your Access Key or access to
              web-hosted features immediately if you materially breach these
              Terms, fail to pay applicable fees, or if required by law.
              Sections relating to intellectual property, disclaimers,
              limitation of liability, and acceptable use survive termination.
            </p>
          </section>

          <section id="changes" className="legal-section">
            <h2>
              <span className="legal-num" aria-hidden="true">
                13
              </span>{" "}
              Changes to These Terms &amp; Contact
            </h2>
            <p>
              We may update these Terms from time to time to reflect changes in
              the Service, pricing, or legal requirements. The
              &ldquo;Effective&rdquo; date at the top of this page shows when
              these Terms were last revised. Continued use of the Service after
              an update takes effect constitutes acceptance of the revised
              Terms.
            </p>
            <p>
              Questions about these Terms can be sent to{" "}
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
                Browser profile control &amp; AI automation for macOS. Windows
                coming later.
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
