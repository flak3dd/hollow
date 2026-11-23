import { useState } from "react";
import {
  ArrowUpRight,
  Bot,
  Cable,
  CircleDot,
  Cookie,
  Cpu,
  Download,
  Fingerprint,
  Globe2,
  Layers3,
  Menu,
  ScanSearch,
  ShieldCheck,
  Sparkles,
  TerminalSquare,
  UserRound,
  Workflow,
  X,
} from "lucide-react";
import { Link } from "wouter";

const logo = "/manus-storage/hollow-icon-master_e4d60f04.png";
const hero = "/manus-storage/hollow-promo-hero.webp";
const emblemBg = "/manus-storage/hollow-emblem-bg.webp";
const midpageOrbit = "/hollow-midpage-orbit.jpg";

const DOWNLOADS = {
  macOS: {
    href: "/downloads/Hollow-macOS.zip",
    filename: "Hollow-macOS.zip",
    label: "Download for macOS",
    subtitle: "Browser profiles, identity signals and cookie tools in a native macOS workspace.",
    packageLabel: "Hollow.app (.zip)",
  },
  Windows: {
    href: "/downloads/Hollow-Windows-x64.zip",
    filename: "Hollow-Windows-x64.zip",
    label: "Download for Windows",
    subtitle: "Portable win-x64 desktop client with bundled .NET 10 runtime.",
    packageLabel: "win-x64-portable (.zip)",
  },
} as const;

const gallery = [
  {
    id: "workspace",
    number: "01",
    name: "Workspace",
    title: "A little more room to think.",
    description: "An overview of profiles, proxies and identity settings in one native workspace.",
    image: "/manus-storage/screen-workspace-light.webp",
    alt: "Hollow's macOS light-mode workspace overview, shown in an offline test state",
    label: "MACOS WORKSPACE · LIGHT MODE CAPTURE",
  },
  {
    id: "profile",
    number: "02",
    name: "Profiles",
    title: "Set the stage for each profile.",
    description: "Bring profile, network and identity settings together when creating a workspace.",
    image: "/manus-storage/screen-create-profile-light.webp",
    alt: "Hollow's macOS light-mode new profile form, shown in an offline test state",
    label: "MACOS PROFILE SETUP · LIGHT MODE CAPTURE",
  },
  {
    id: "identities",
    number: "03",
    name: "Identities",
    title: "Keep a sense of place.",
    description: "Create reusable geo identities for the profiles that need them.",
    image: "/manus-storage/screen-identities-light.webp",
    alt: "Hollow's macOS light-mode identity library, shown in an offline test state",
    label: "MACOS IDENTITY LIBRARY · LIGHT MODE CAPTURE",
  },
];

const profileSettingScreens = [
  {
    id: "browser",
    number: "01",
    name: "Hardware & WebGL",
    title: "Hardware & WebGL Footprint Studio.",
    description:
      "Apply one-click crowd-blending device blueprints or fine-tune CPU cores, RAM, logical screen resolution, WebGL vendor/renderer strings, User-Agent overrides, and a deterministic 64-bit entropy seed for Canvas, AudioContext, ClientRects, and MediaDevices.",
    image: "/manus-storage/screen-profile-browser.webp",
    alt: "Hollow macOS Browser tab showing Hardware and WebGL Footprint Studio, device blueprints, noise toggles, and 64-bit seed",
    label: "PROFILE → BROWSER TAB · OFFLINE PREVIEW CAPTURE",
    chips: ["1–128 cores & GB RAM", "WebGL Vendor / Renderer", "64-bit Noise Seed", "Sec-CH-UA Sync"],
  },
  {
    id: "overview",
    number: "02",
    name: "Overview, Proxy & Geo",
    title: "Network route lock & geo identity attachments.",
    description:
      "Review a profile's active footprint summary at a glance, attach HTTP CONNECT or SOCKS5h proxies with encrypted write-only credentials, enable Require proxy to block accidental direct launches, and sync language and timezone to your verified proxy egress country.",
    image: "/manus-storage/screen-profile-overview.webp",
    alt: "Hollow macOS Overview tab showing configured footprint summary, SOCKS5 proxy attachment, route lock, and Berlin geo identity",
    label: "PROFILE → OVERVIEW TAB · OFFLINE PREVIEW CAPTURE",
    chips: ["HTTP CONNECT / SOCKS5h", "Require Proxy Lock", "WebRTC & QUIC Guard", "Geo Identity Sync"],
  },
  {
    id: "fingerprint",
    number: "03",
    name: "Fingerprint Inspector",
    title: "27-check live CDP fingerprint inspector.",
    description:
      "Inspect a running profile's reported platform, Chrome build, CPU/RAM, WebGL GPU, display geometry, and Accept-Language headers against its configured settings. Results highlight cross-signal mismatches and are diagnostic—not a stealth certification.",
    image: "/manus-storage/screen-profile-fingerprint.webp",
    alt: "Hollow macOS Fingerprint Inspector showing live browser snapshot, zero inconsistencies reported, and 27-check catalog",
    label: "PROFILE → FINGERPRINT TAB · OFFLINE PREVIEW CAPTURE",
    chips: ["27 Local Checks", "Live Browser Snapshot", "Cross-Signal Diff", "Diagnostic Only"],
  },
];

const profileSettingSpecs = [
  {
    icon: Cpu,
    kicker: "DEVICE BLUEPRINTS",
    title: "Hardware, GPU & screen controls",
    text: "Pick crowd-blending presets (macOS Apple Silicon, Windows RTX 3060 / Intel UHD / Iris Xe, Linux Mesa, Android Pixel 9) or manually set hardwareConcurrency (1–128), deviceMemory (1–128 GB), WebGL UNMASKED vendor/renderer, and logical viewport dimensions.",
    tags: ["Randomize Blueprint", "Reset to Host", "200–16384 px"],
  },
  {
    icon: Fingerprint,
    kicker: "DETERMINISTIC ENTROPY",
    title: "64-bit noise seeds & native cloaking",
    text: "Each profile carries a repeatable 64-bit noiseSeed driving subtle Canvas 2D, AudioContext, DOM ClientRects, and MediaDevices perturbations—injected before page scripts across main documents, iframes, and Web Workers with native Function.prototype.toString cloaking.",
    tags: ["Canvas 2D", "AudioContext", "ClientRects", "Workers & Iframes"],
  },
  {
    icon: UserRound,
    kicker: "IDENTITY CONSISTENCY",
    title: "User-Agent & Client Hints alignment",
    text: "Use stable Chrome presets or supply a custom User-Agent string. Hollow aligns high-entropy Sec-CH-UA headers (brands, platform, platformVersion, architecture, model) and surfaces warnings if your User-Agent conflicts with an attached Geo Identity.",
    tags: ["Sec-CH-UA", "Custom UA", "OS Mismatch Alerts"],
  },
  {
    icon: ShieldCheck,
    kicker: "NETWORK ISOLATION",
    title: "Proxy route lock & leak suppression",
    text: "Route profiles through HTTP CONNECT or SOCKS5h (remote DNS) with XChaCha20-Poly1305 encrypted credentials. Enable Require proxy to block direct fallback (preserved on archive import), lock routes while running, and suppress non-proxied WebRTC UDP & QUIC.",
    tags: ["SOCKS5h", "XChaCha20-Poly1305", "No WebRTC UDP"],
  },
  {
    icon: Globe2,
    kicker: "LOCALE & GEOLOCATION",
    title: "Reusable Geo Identities & country sync",
    text: "Bundle IANA timezone, Accept-Language, GPS latitude/longitude/accuracy, and claimed OS into reusable Geo Identities. Toggle Match language & timezone to proxy country to keep locale signals aligned with verified egress IP checks.",
    tags: ["IANA Timezone", "GPS Coordinates", "Egress Verify"],
  },
  {
    icon: Cookie,
    kicker: "SESSION PERSISTENCE",
    title: "Encrypted Cookie Studio & offline staging",
    text: "Import or export Netscape cookies.txt and JSON cookie jars. Imports on stopped profiles are stored in crash-safe encrypted offline staging and hydrated via CDP before homepage navigation; running profiles support live search, delete, and clear.",
    tags: ["Netscape / JSON", "Offline Staging", "CDP Hydration"],
  },
];

const automationScreens = [
  {
    id: "agent-walkthrough",
    number: "01",
    name: "Egress & Signal Audit",
    title: "Watch the Profile Agent verify a live route.",
    description:
      "See a complete multi-step run inside Berlin Research · Win11: entering a plain-English task with Local Ollama Vision (qwen2.5-vl:32b), dispatching through hollow-api, navigating to ipinfo.io/json over Berlin Residential SOCKS5h, extracting egress metadata, and verifying WebGL signals with 0 discrepancies.",
    video: "/manus-storage/hollow-agent-demo.mp4",
    poster: "/manus-storage/hollow-agent-demo-poster.webp",
    image: "/manus-storage/hollow-agent-demo-poster.webp",
    alt: "Split-screen walkthrough of Hollow's built-in Profile Agent driving an isolated Chromium session to verify Berlin SOCKS5h egress IP and WebGL signals",
    label: "PROFILE → AGENT · 18S SPLIT-SCREEN WALKTHROUGH",
    chips: ["18s Split-Screen Demo", "Live Vision Extraction", "4-Step Execution", "Completion Proof"],
  },
  {
    id: "login-automation",
    number: "02",
    name: "Website Login & 2FA",
    title: "Vault-backed website login with human 2FA handoff.",
    description:
      "Watch Tokyo Storefront · macOS sign into a portal using origin-pinned Vault placeholders ({{secret:portal_email}}, {{secret:portal_pass}}) injected locally by hollow-api so the vision model never sees plaintext passwords—then pause cleanly in awaiting_human for a 6-digit 2FA code before resuming and saving 14 isolated session cookies.",
    video: "/manus-storage/hollow-login-demo.mp4",
    poster: "/manus-storage/hollow-login-demo-poster.webp",
    image: "/manus-storage/hollow-login-demo-poster.webp",
    alt: "Split-screen walkthrough of Hollow automating a website login with origin-pinned Vault secrets, pausing for 2FA human handoff, and verifying the authenticated dashboard",
    label: "VAULT LOGIN & 2FA · 20S SPLIT-SCREEN WALKTHROUGH",
    chips: ["20s Login Demo", "Origin-Pinned Vault", "Human 2FA Resume", "Isolated Cookie Jar"],
  },
  {
    id: "profile-agent",
    number: "03",
    name: "Profile Agent",
    title: "Run multi-step AI tasks inside any profile.",
    description:
      "Describe a goal in plain English or start from built-in recipes (Audit fingerprint, Verify egress IP, Summarize page, Extract links). Tasks are managed by hollow-api so they survive tab switches, stream every navigate/extract/done step, redact site credentials from model prompts, and save prompt history for 1-click reuse.",
    video: "/manus-storage/hollow-profile-agent-demo.mp4",
    poster: "/manus-storage/hollow-profile-agent-demo-poster.webp",
    image: "/manus-storage/hollow-profile-agent-demo-poster.webp",
    alt: "Video walkthrough of Hollow's Profile Agent running an Extract links recipe, surviving a tab switch, and outputting structured JSON",
    label: "PROFILE → AGENT · 14S WORKFLOW WALKTHROUGH",
    chips: ["Starter Recipes", "Live Step Feed", "Survives Tab Switch", "Prompt History"],
  },
  {
    id: "agents-hub",
    number: "04",
    name: "Model & Provider Hub",
    title: "Bring your own local or hosted vision models.",
    description:
      "Configure any OpenAI-compatible endpoint—local Ollama, LM Studio, or vLLM alongside hosted OpenRouter or OpenAI—with write-only stored API keys. Test and save new endpoints, switch active models in one click, or dispatch tasks through optional Browser Use Cloud V4 with Keychain-backed credentials.",
    video: "/manus-storage/hollow-model-hub-demo.mp4",
    poster: "/manus-storage/hollow-model-hub-demo-poster.webp",
    image: "/manus-storage/hollow-model-hub-demo-poster.webp",
    alt: "Video walkthrough of Hollow's Model and Provider Hub adding an LM Studio local vision endpoint, switching to OpenRouter Sonnet, and showing Browser Use Cloud V4",
    label: "AGENTS HUB · 14S PROVIDER WALKTHROUGH",
    chips: ["Ollama / vLLM / LM Studio", "OpenRouter / OpenAI", "Write-Only Keys", "Browser Use Cloud"],
  },
];

const automationLayers = [
  {
    n: "01",
    icon: Bot,
    title: "Built-In Local Profile Agent",
    text: "Run vision-guided browser tasks directly from Profile → Agent. hollow-api owns task execution so runs survive UI navigation, record external completion proofs, redact credentials from LLM prompts, and enter awaiting_human whenever a site requires manual intervention.",
    meta: "RECIPES · STEP FEED · RESUME",
  },
  {
    n: "02",
    icon: Cpu,
    title: "Multi-Provider Model Hub",
    text: "Connect local Ollama, LM Studio, or vLLM servers over loopback—or hosted OpenAI and OpenRouter endpoints—without locking into a single vendor. API keys are stored write-only and never echoed back to the UI.",
    meta: "OPENAI-COMPATIBLE · BROWSER USE V4",
  },
  {
    n: "03",
    icon: Workflow,
    title: "65 Native MCP Tools (hollow-mcp)",
    text: "Expose Hollow over stdio MCP to Claude Desktop, Cursor, Codex, or custom AI agents. Create and launch profiles, configure proxies and geo identities, stage cookies, inspect fingerprints, fill vault secrets, and drive browser tabs natively.",
    meta: "STDIO MCP · CLAUDE / CURSOR / CODEX",
  },
  {
    n: "04",
    icon: TerminalSquare,
    title: "Loopback REST API, Playbooks & Fleets",
    text: "Automate Chromium via 127.0.0.1:8787 using revocable profile-scoped hlw_tok_ bearer tokens, 14 typed browser verbs, origin-pinned Vault secrets ({{secret:...}}) with cross-origin taint locks, record-and-replay Hybrid Playbooks, and multi-profile Fleet Batches.",
    meta: "127.0.0.1:8787 · 14 VERBS · VAULT TAINT LOCK",
  },
];

const mcpSnippet = `{
  "mcpServers": {
    "hollow": {
      "command": "/Applications/Hollow.app/Contents/MacOS/hollow-mcp",
      "env": { "HOLLOW_API_URL": "http://127.0.0.1:8787" }
    }
  }
}`;

const capabilities = [
  { n: "01", icon: Layers3, title: "Separate profiles.", text: "Give each browser profile its own settings and dedicated browser data directory." },
  { n: "02", icon: UserRound, title: "Custom user agents.", text: "Choose a preset or set a custom user-agent string for a profile." },
  { n: "03", icon: Fingerprint, title: "Fingerprint controls.", text: "Adjust hardware and WebGL settings, with optional canvas, audio and ClientRects noise controls." },
  { n: "04", icon: Cookie, title: "Cookie management.", text: "Import and export Netscape or JSON cookies; inspect, delete or clear cookies in a running profile." },
  { n: "05", icon: Globe2, title: "Geo identities.", text: "Keep timezone, language and location settings together in reusable identities you can attach to profiles." },
  { n: "06", icon: Cable, title: "Proxy configuration.", text: "Configure a proxy for a profile and review its setup. Verify the active route before relying on it." },
  { n: "07", icon: ScanSearch, title: "Fingerprint inspector.", text: "Probe a running profile for inconsistencies between its reported signals. Results are diagnostic, not a stealth certification." },
  { n: "08", icon: TerminalSquare, title: "Automation tools.", text: "Work with the built-in Profile Agent, 65 MCP tools, Hybrid Playbooks and the local loopback API." },
];

const faqs = [
  { q: "What is Hollow?", a: "Hollow is a browser workspace with anti-detect-oriented profile controls, user-agent and fingerprint settings, cookie management, proxies and AI/MCP automation tools for macOS and Windows." },
  { q: "Can I customise user agents and fingerprint signals?", a: "Profiles support one-click device blueprints, custom user-agent strings with Sec-CH-UA alignment, CPU/RAM/WebGL/screen settings, and deterministic 64-bit canvas, audio, ClientRects and MediaDevices noise. The 27-check fingerprint inspector checks a running profile for inconsistencies; it does not certify stealth." },
  { q: "How do proxies, route locks and geo identities work?", a: "Each profile supports HTTP CONNECT and SOCKS5h proxies with encrypted write-only credentials. Enabling Require proxy prevents accidental direct launches, non-proxied WebRTC UDP and QUIC are suppressed automatically, and Geo Identities bundle timezone, language and GPS coordinates with optional auto-sync to your proxy's country." },
  { q: "How does cookie management work?", a: "You can import Netscape or JSON cookie files. In a running profile, you can inspect, delete, clear or export cookies. Imports made while the profile is stopped are encrypted in offline staging and hydrated via CDP before the next launch." },
  { q: "What automation tools are included?", a: "Hollow ships with a built-in Profile Agent (supporting Ollama, vLLM, LM Studio, OpenRouter, OpenAI and optional Browser Use Cloud), a 65-tool stdio MCP server (hollow-mcp) for Claude Desktop, Cursor and Codex, plus a loopback REST API (127.0.0.1:8787) with scoped tokens, origin-pinned Vault secrets, Hybrid Playbooks and Fleet Batches." },
  { q: "Where can I download Hollow for macOS and Windows?", a: "Both builds are available directly from this page: Download for macOS (.zip) and Download for Windows (portable win-x64 .zip)." },
  { q: "When can I purchase a subscription?", a: "Paid checkout is not active yet. The planned subscription is US$9.99 per month, with an access key intended after purchase." },
  { q: "Does Hollow guarantee anonymity or bypass detection?", a: "No. Hollow is designed for profile separation and configuration visibility; it does not guarantee anonymity or bypass of third-party detection. Always verify the behavior of your own setup." },
  { q: "What do the product images show?", a: "These are captures of the macOS Hollow interface rendered with an offline preview model." },
];

function Brand() {
  return (
    <a className="brand" href="#top" aria-label="Hollow home">
      <img src={logo} alt="" />
      <span>
        hollow<span className="brand-dot">.</span>
      </span>
    </a>
  );
}

function Header() {
  const [open, setOpen] = useState(false);
  return (
    <header className="header">
      <div className="header-inner">
        <Brand />
        <nav className="desktop-nav" aria-label="Main navigation">
          <a href="#inside">Inside Hollow</a>
          <a href="#profile-settings">Profile settings</a>
          <a href="#automation">Automation</a>
          <a href="#questions">Questions</a>
        </nav>
        <a href="#availability" className="header-cta">
          Download Hollow <ArrowUpRight size={15} />
        </a>
        <button
          className="menu-toggle"
          onClick={() => setOpen(!open)}
          aria-expanded={open}
          aria-controls="mobile-nav"
          aria-label={open ? "Close navigation" : "Open navigation"}
        >
          {open ? <X size={22} /> : <Menu size={22} />}
        </button>
      </div>
      {open && (
        <nav id="mobile-nav" className="mobile-nav" aria-label="Mobile navigation" onClick={() => setOpen(false)}>
          <a href="#inside">Inside Hollow</a>
          <a href="#profile-settings">Profile settings</a>
          <a href="#automation">Automation</a>
          <a href="#questions">Questions</a>
          <a href="#availability">
            Downloads <ArrowUpRight size={16} />
          </a>
        </nav>
      )}
    </header>
  );
}

function ProductGallery() {
  const [active, setActive] = useState(0);
  const item = gallery[active];
  return (
    <section className="gallery-section section-wrap" id="inside">
      <div className="section-heading">
        <div>
          <span className="eyebrow">
            <span className="eyebrow-dot" /> THE WORKSPACE
          </span>
          <h2>
            Meet your
            <br />
            <span>new perspective.</span>
          </h2>
        </div>
        <p>Thoughtful tools, less noise. Explore the desktop interface that brings your browser profiles together.</p>
      </div>
      <div className="gallery-layout">
        <div className="gallery-copy">
          <div className="gallery-tabs" role="group" aria-label="Choose an app screenshot">
            {gallery.map((g, i) => (
              <button
                key={g.id}
                type="button"
                className={i === active ? "gallery-tab active" : "gallery-tab"}
                onClick={() => setActive(i)}
                aria-pressed={i === active}
              >
                <span className="tab-number">{g.number}</span>
                <span>{g.name}</span>
                <ArrowUpRight size={16} />
              </button>
            ))}
          </div>
          <div className="gallery-detail">
            <span className="tiny-label">A CLOSER LOOK / {item.number}</span>
            <h3>{item.title}</h3>
            <p>{item.description}</p>
            <span className="gallery-disclaimer">macOS light mode · captured offline</span>
          </div>
        </div>
        <div className="gallery-frame">
          <div className="frame-top">
            <span className="frame-dots">
              <i />
              <i />
              <i />
            </span>
            <span>HOLLOW / {item.name.toUpperCase()}</span>
            <span>MACOS LIGHT</span>
          </div>
          <div className={active === 0 ? "gallery-image wide light-surface" : "gallery-image contained light-surface"}>
            <img src={item.image} alt={item.alt} />
          </div>
          <div className="frame-bottom">
            <span>{item.label}</span>
            <span>0{active + 1} / 03</span>
          </div>
        </div>
      </div>
    </section>
  );
}

function ProfileSettingsShowcase() {
  const [active, setActive] = useState(0);
  const item = profileSettingScreens[active];

  return (
    <section className="deep-section section-wrap" id="profile-settings">
      <div className="section-heading">
        <div>
          <span className="eyebrow">
            <span className="eyebrow-dot" /> BROWSER-PROFILE SETTINGS
          </span>
          <h2>
            Every signal,
            <br />
            <span>configured in one place.</span>
          </h2>
        </div>
        <p>
          Each profile gets five dedicated tabs—Overview, Agent, Browser, Cookies, and Fingerprint—so hardware footprints,
          proxy route locks, geo identities, and diagnostics stay transparent and repeatable.
        </p>
      </div>

      <div className="gallery-layout">
        <div className="gallery-copy">
          <div className="gallery-tabs" role="group" aria-label="Choose a browser-profile settings view">
            {profileSettingScreens.map((screen, i) => (
              <button
                key={screen.id}
                type="button"
                className={i === active ? "gallery-tab active" : "gallery-tab"}
                onClick={() => setActive(i)}
                aria-pressed={i === active}
              >
                <span className="tab-number">{screen.number}</span>
                <span>{screen.name}</span>
                <ArrowUpRight size={16} />
              </button>
            ))}
          </div>
          <div className="gallery-detail">
            <span className="tiny-label">PROFILE SETTINGS / {item.number}</span>
            <h3>{item.title}</h3>
            <p>{item.description}</p>
            <div className="chip-row">
              {item.chips.map((chip) => (
                <span className="spec-chip" key={chip}>
                  {chip}
                </span>
              ))}
            </div>
            <span className="gallery-disclaimer">macOS HollowApp · real UI rendered with offline preview data</span>
          </div>
        </div>

        <div className="gallery-frame showcase-frame">
          <div className="frame-top">
            <span className="frame-dots">
              <i />
              <i />
              <i />
            </span>
            <span>PROFILE / {item.name.toUpperCase()}</span>
            <span>RETINA 2X</span>
          </div>
          <div className="gallery-image showcase-image">
            <img src={item.image} alt={item.alt} loading="lazy" decoding="async" />
          </div>
          <div className="frame-bottom">
            <span>{item.label}</span>
            <span>
              0{active + 1} / 0{profileSettingScreens.length}
            </span>
          </div>
        </div>
      </div>
    </section>
  );
}

function ProfileSettingsSpecsSection() {
  return (
    <section className="deep-section specs-bottom-section section-wrap" id="profile-specs">
      <div className="section-heading">
        <div>
          <span className="eyebrow">
            <span className="eyebrow-dot" /> TECHNICAL DETAILS
          </span>
          <h2>
            Under the hood of
            <br />
            <span>every browser profile.</span>
          </h2>
        </div>
        <p>
          Hardware blueprints, deterministic 64-bit noise seeds, Sec-CH-UA alignment, proxy leak locks, geo identities,
          and encrypted offline cookie staging—documented clearly.
        </p>
      </div>
      <div className="spec-grid">
        {profileSettingSpecs.map(({ icon: Icon, kicker, title, text, tags }) => (
          <article className="spec-card" key={kicker}>
            <div className="spec-card-top">
              <span className="cap-icon">
                <Icon size={19} strokeWidth={1.5} />
              </span>
              <span className="tiny-label">{kicker}</span>
            </div>
            <h3>{title}</h3>
            <p>{text}</p>
            <div className="chip-row">
              {tags.map((tag) => (
                <span className="spec-chip subtle" key={tag}>
                  {tag}
                </span>
              ))}
            </div>
          </article>
        ))}
      </div>
    </section>
  );
}

function AutomationShowcase() {
  const [active, setActive] = useState(0);
  const item = automationScreens[active];

  return (
    <section
      className="deep-section automation-section"
      id="automation"
      style={{
        backgroundImage: `linear-gradient(180deg, #0b0e19 0%, rgba(11,14,25,.66) 14%, rgba(11,14,25,.48) 50%, rgba(11,14,25,.70) 86%, #0b0e19 100%), radial-gradient(circle at 26% 42%, rgba(11,14,25,.18) 0%, rgba(11,14,25,.78) 68%), url(${emblemBg})`,
      }}
    >
      <div className="section-wrap">
        <div className="section-heading">
          <div>
            <span className="eyebrow">
              <span className="eyebrow-dot" /> AUTOMATION TOOLS
            </span>
            <h2>
              Built-in AI agents,
              <br />
              <span>MCP &amp; local API.</span>
            </h2>
          </div>
          <p>
            Automate inside the same isolated browser profiles you inspect by hand—from plain-English vision agents and
            65 native MCP tools to Hybrid Playbooks and Fleet Batches.
          </p>
        </div>

        <div className="gallery-layout">
          <div className="gallery-copy">
            <div className="gallery-tabs" role="group" aria-label="Choose an automation view">
              {automationScreens.map((screen, i) => (
                <button
                  key={screen.id}
                  type="button"
                  className={i === active ? "gallery-tab active" : "gallery-tab"}
                  onClick={() => setActive(i)}
                  aria-pressed={i === active}
                >
                  <span className="tab-number">{screen.number}</span>
                  <span>{screen.name}</span>
                  <ArrowUpRight size={16} />
                </button>
              ))}
            </div>
            <div className="gallery-detail">
              <span className="tiny-label">AUTOMATION / {item.number}</span>
              <h3>{item.title}</h3>
              <p>{item.description}</p>
              <div className="chip-row">
                {item.chips.map((chip) => (
                  <span className="spec-chip" key={chip}>
                    {chip}
                  </span>
                ))}
              </div>
              <span className="gallery-disclaimer">macOS HollowApp · real UI rendered with offline preview data</span>
            </div>
          </div>

          <div className="gallery-frame showcase-frame">
            <div className="frame-top">
              <span className="frame-dots">
                <i />
                <i />
                <i />
              </span>
              <span>AUTOMATION / {item.name.toUpperCase()}</span>
              <span>{"video" in item && item.video ? "HD VIDEO" : "RETINA 2X"}</span>
            </div>
            <div className="gallery-image showcase-image">
              {"video" in item && item.video ? (
                <video
                  key={item.video}
                  className="showcase-video"
                  src={item.video}
                  poster={item.poster}
                  autoPlay
                  muted
                  loop
                  playsInline
                  controls
                  aria-label={item.alt}
                />
              ) : (
                <img src={item.image} alt={item.alt} loading="lazy" decoding="async" />
              )}
            </div>
            <div className="frame-bottom">
              <span>{item.label}</span>
              <span>
                0{active + 1} / 0{automationScreens.length}
              </span>
            </div>
          </div>
        </div>

        <div className="auto-grid">
          {automationLayers.map(({ n, icon: Icon, title, text, meta }) => (
            <article className="auto-card" key={n}>
              <div className="auto-card-top">
                <span className="cap-icon">
                  <Icon size={19} strokeWidth={1.5} />
                </span>
                <span className="number-mark">{n} / 04</span>
              </div>
              <h3>{title}</h3>
              <p>{text}</p>
              <span className="auto-meta">{meta}</span>
            </article>
          ))}
        </div>

        <div className="code-strip">
          <div className="code-strip-copy">
            <span className="eyebrow">
              <span className="eyebrow-dot" /> MCP &amp; LOOPBACK QUICKSTART
            </span>
            <h3>Connect Claude Desktop, Cursor, or Codex in seconds.</h3>
            <p>
              Point any MCP client at <code>hollow-mcp</code> to unlock 65 native tools over stdio, or call{" "}
              <code>http://127.0.0.1:8787</code> directly with revocable profile-scoped bearer tokens (
              <code>hlw_tok_…</code>) and origin-pinned Vault secrets.
            </p>
            <div className="chip-row">
              <span className="spec-chip">65 MCP Tools</span>
              <span className="spec-chip">14 Typed Browser Verbs</span>
              <span className="spec-chip">Hybrid Playbooks</span>
              <span className="spec-chip">Fleet Batches</span>
            </div>
          </div>
          <div className="code-panel" role="region" aria-label="hollow-mcp stdio configuration">
            <div className="code-panel-bar">
              <span>mcp_config.json</span>
              <span>STDIO · LOOPBACK ONLY</span>
            </div>
            <pre>
              <code>{mcpSnippet}</code>
            </pre>
          </div>
        </div>
      </div>
    </section>
  );
}

function Availability() {
  const [platform, setPlatform] = useState<"macOS" | "Windows">("macOS");
  const selected = DOWNLOADS[platform];
  const otherPlatform = platform === "macOS" ? "Windows" : "macOS";
  const alternate = DOWNLOADS[otherPlatform];

  return (
    <section id="availability" className="availability">
      <div className="section-wrap availability-inner">
        <div className="availability-copy">
          <span className="eyebrow">
            <span className="eyebrow-dot" /> DOWNLOADS
          </span>
          <h2>
            Ready for your
            <br />
            <span>workspace.</span>
          </h2>
          <p>Download Hollow directly for macOS or Windows. Choose your platform to get the latest package.</p>
          <a className="text-link bright" href="#questions">
            Read the details <ArrowUpRight size={16} />
          </a>
        </div>
        <div className="purchase-card">
          <div className="purchase-top">
            <div className="purchase-icon">
              <img src={logo} alt="" />
            </div>
            <span className="purchase-status">
              <span className="status-dot" /> DIRECT DOWNLOAD
            </span>
          </div>
          <p className="purchase-kicker">THE HOLLOW WORKSPACE</p>
          <div className="platform-selector" role="group" aria-label="Choose a platform">
            {(["macOS", "Windows"] as const).map((option) => (
              <button
                key={option}
                type="button"
                className={platform === option ? "platform-option active" : "platform-option"}
                aria-pressed={platform === option}
                onClick={() => setPlatform(option)}
              >
                {option}
              </button>
            ))}
          </div>
          <h3>Hollow for {platform}</h3>
          <p className="purchase-sub" aria-live="polite">
            {selected.subtitle}
          </p>
          <div className="purchase-divider" />
          <div className="purchase-line">
            <span>Package</span>
            <strong>{selected.packageLabel}</strong>
          </div>
          <div className="purchase-line">
            <span>Planned subscription</span>
            <strong>US$9.99 / month</strong>
          </div>
          <div className="purchase-line">
            <span>Planned access</span>
            <strong>Access key</strong>
          </div>
          <a className="button primary purchase-download" href={selected.href} download={selected.filename}>
            <span>{selected.label}</span>
            <Download size={17} />
          </a>
          <a className="purchase-alt-link" href={alternate.href} download={alternate.filename}>
            <span>{alternate.label}</span>
            <Download size={14} />
          </a>
        </div>
      </div>
    </section>
  );
}

function Home() {
  return (
    <div id="top" className="site">
      <a className="skip-link" href="#main">
        Skip to content
      </a>
      <Header />
      <main id="main">
        <section
          className="hero"
          style={{ backgroundImage: `linear-gradient(90deg, rgba(8,11,23,.34), rgba(8,11,23,.06)), url(${hero})` }}
        >
          <div className="hero-inner section-wrap">
            <div className="hero-copy">
              <span className="eyebrow">
                <span className="eyebrow-dot" /> COMPLETE ANTI-DETECT BROWSER WITH AI INTEGRATION FOR AUTOMATION
              </span>
              <h1>
                Your browser.
                <br />
                <span>Your identity.</span>
              </h1>
              <p>
                Shape your browser profiles with custom user agents, hardware &amp; WebGL footprints, encrypted cookies,
                built-in AI agents and 65 MCP tools—all in one native workspace.
              </p>
              <div className="hero-actions">
                <a href={DOWNLOADS.macOS.href} download={DOWNLOADS.macOS.filename} className="button primary">
                  <Download size={16} /> {DOWNLOADS.macOS.label}
                </a>
                <a href={DOWNLOADS.Windows.href} download={DOWNLOADS.Windows.filename} className="button secondary">
                  <Download size={16} /> {DOWNLOADS.Windows.label}
                </a>
                <a href="#profile-settings" className="text-link">
                  Explore profile settings <ArrowUpRight size={16} />
                </a>
              </div>
              <div className="hero-note">
                <span className="status-dot" /> Direct download <span className="note-separator" /> macOS{" "}
                <span className="note-separator" /> Windows
              </div>
            </div>
            <div className="hero-index" aria-hidden="true">
              <span>HOLLOW / 001</span>
              <span>MAKE ROOM FOR MORE</span>
            </div>
          </div>
        </section>
        <div className="signal-strip">
          <div className="section-wrap signal-inner">
            <span>
              <CircleDot size={15} /> ANTI-DETECT PROFILE CONTROLS &amp; AI AUTOMATION
            </span>
            <span className="signal-right">
              FINGERPRINTS <i /> PROXIES <i /> PROFILE AGENTS <i /> 65 MCP TOOLS
            </span>
          </div>
        </div>
        <ProductGallery />
        <ProfileSettingsShowcase />
        <AutomationShowcase />
        <div
          className="midpage-stage"
          style={{
            backgroundImage: `linear-gradient(180deg, #0b0e19 0%, rgba(11,14,25,.56) 15%, rgba(11,14,25,.28) 54%, rgba(11,14,25,.58) 84%, #0b0e19 100%), radial-gradient(circle at 72% 62%, rgba(11,14,25,.76) 0%, rgba(11,14,25,.22) 62%), url(${midpageOrbit})`,
          }}
        >
          <section id="capabilities" className="capabilities">
            <div className="section-wrap">
              <div className="cap-heading">
                <div>
                  <span className="eyebrow">
                    <span className="eyebrow-dot" /> ANTI-DETECT, MADE VISIBLE
                  </span>
                  <h2>
                    Your profile.
                    <br />
                    <span>Your controls.</span>
                  </h2>
                </div>
                <p>
                  Explore Hollow’s browser-profile settings, from user agents and fingerprint signals to cookies,
                  proxies and automation.
                </p>
              </div>
              <div className="cap-grid">
                {capabilities.map(({ n, icon: Icon, title, text }) => (
                  <article className="cap-card" key={n}>
                    <div className="cap-top">
                      <span className="cap-icon">
                        <Icon size={21} strokeWidth={1.5} />
                      </span>
                      <span>{n} / 08</span>
                    </div>
                    <h3>{title}</h3>
                    <p>{text}</p>
                    <span className="cap-arrow">
                      <ArrowUpRight size={17} />
                    </span>
                  </article>
                ))}
              </div>
              <div className="cap-foot">
                <span>
                  <Sparkles size={16} /> Diagnostic tools, not a guarantee of evasion or anonymity.
                </span>
                <span>MADE FOR THE WAY YOU WORK</span>
              </div>
            </div>
          </section>
          <section className="statement section-wrap">
            <span className="eyebrow">
              <span className="eyebrow-dot" /> OUR POINT OF VIEW
            </span>
            <div className="statement-layout">
              <div className="statement-symbol" aria-hidden="true">
                <span />
                <span />
                <span />
              </div>
              <div>
                <h2>
                  Control the signals.
                  <br />
                  <span>Understand the limits.</span>
                </h2>
                <p>
                  Hollow puts anti-detect-oriented profile controls and diagnostic checks in your hands. Configuring
                  browser signals does not guarantee anonymity or bypass of third-party detection; verify each setup
                  before relying on it.
                </p>
                <a href="#questions" className="text-link bright">
                  A little more about Hollow <ArrowUpRight size={16} />
                </a>
              </div>
            </div>
          </section>
        </div>
        <Availability />
        <section className="faq section-wrap" id="questions">
          <div>
            <span className="eyebrow">
              <span className="eyebrow-dot" /> GOOD TO KNOW
            </span>
            <h2>
              A few things,
              <br />
              <span>clearly.</span>
            </h2>
          </div>
          <div className="faq-list">
            {faqs.map(({ q, a }, i) => (
              <details key={q}>
                <summary>
                  <span className="faq-number">0{i + 1}</span>
                  <span>{q}</span>
                  <span className="faq-plus" aria-hidden="true" />
                </summary>
                <p>{a}</p>
              </details>
            ))}
          </div>
        </section>
        <ProfileSettingsSpecsSection />
      </main>
      <footer className="footer">
        <div className="section-wrap">
          <div className="footer-top">
            <div>
              <Brand />
              <p>Browser profile control &amp; AI automation for macOS and Windows.</p>
            </div>
            <div className="footer-links">
              <a href="#inside">Inside Hollow</a>
              <a href="#profile-settings">Profile settings</a>
              <a href="#automation">Automation</a>
              <a href="#availability">Downloads</a>
              <Link href="/orders">Purchase history</Link>
              <Link href="/terms">Terms of Service</Link>
              <Link href="/privacy">Privacy Policy</Link>
            </div>
          </div>
          <div className="footer-bottom">
            <span>© {new Date().getFullYear()} HOLLOW</span>
            <span>MACOS · WINDOWS · DIRECT DOWNLOAD</span>
            <a href="#top">BACK TO TOP ↑</a>
          </div>
        </div>
      </footer>
    </div>
  );
}

export default Home;
