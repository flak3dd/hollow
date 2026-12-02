import { useRef, useState } from "react";
import { HOME_PAGE } from "@shared/seo";
import { usePageMeta } from "@/usePageMeta";
import {
  Activity,
  Archive,
  ArrowUpRight,
  Bot,
  Cable,
  ChevronLeft,
  ChevronRight,
  CircleDot,
  Cookie,
  Cpu,
  Download,
  Fingerprint,
  Globe2,
  KeyRound,
  Layers3,
  Menu,
  Radio,
  ScanSearch,
  ShieldCheck,
  Sparkles,
  TerminalSquare,
  UserRound,
  Workflow,
  X,
} from "lucide-react";
import { Link } from "wouter";
import {
  EARLY_ACCESS_FORM_ENABLED,
  EarlyAccessForm,
} from "@/components/EarlyAccessForm";

const logo = "/manus-storage/hollow-icon-128.webp";
const hero = "/manus-storage/hollow-promo-hero.webp";
const emblemBg = "/manus-storage/hollow-emblem-bg.webp";
const midpageOrbit = "/hollow-midpage-orbit.webp";

// Only builds that open on the stated platform are offered for download.
// macOS: ad-hoc signed Apple silicon build; requires email + Access Key sign-in after install.
// Windows: not available yet, so there is deliberately no download link.
const DOWNLOADS = {
  macOS: {
    href: "/downloads/Hollow-macOS.zip",
    filename: "Hollow-macOS.zip",
    label: "Download for macOS",
    subtitle:
      "For Macs with Apple silicon (M1 or later). Sign in with your billing email and the Access Key received after purchase.",
    packageLabel: "Hollow.app (.zip), Apple silicon",
  },
  Windows: {
    href: null,
    filename: null,
    label: "Windows: coming later",
    subtitle:
      "The Windows version isn’t ready yet. There’s nothing to download for Windows today.",
    packageLabel: "Not available yet",
  },
} as const;

const GATEKEEPER_STEPS = [
  "Unzip Hollow-macOS.zip and move Hollow.app to Applications.",
  "Control-click Hollow.app and choose Open.",
  "If macOS still blocks it, open System Settings → Privacy & Security and click Open Anyway.",
];

const gallery = [
  {
    id: "workspace",
    number: "01",
    name: "Workspace",
    title: "A little more room to think.",
    description:
      "An overview of profiles, proxies and identity settings in one native workspace.",
    image: "/manus-storage/screen-workspace-light.webp",
    alt: "Hollow's macOS light-mode workspace overview, shown in an offline test state",
    label: "MACOS WORKSPACE · LIGHT MODE CAPTURE",
  },
  {
    id: "profile",
    number: "02",
    name: "Profiles",
    title: "Set the stage for each profile.",
    description:
      "Bring profile, network and identity settings together when creating a workspace.",
    image: "/manus-storage/screen-create-profile-light.webp",
    alt: "Hollow's macOS light-mode new profile form, shown in an offline test state",
    label: "MACOS PROFILE SETUP · LIGHT MODE CAPTURE",
  },
  {
    id: "identities",
    number: "03",
    name: "Identities",
    title: "Keep a sense of place.",
    description:
      "Create reusable geo identities for the profiles that need them.",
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
      "Apply 16 one-click device blueprints and 30 crowd-blending Chrome 157/158 & Edge 157/158 presets, or fine-tune CPU cores, RAM, logical screen resolution, PCI-ID ANGLE WebGL strings, OS-aligned JS font allowlists, 48-key Keyboard layout maps, and deterministic 64-bit entropy seeds.",
    image: "/manus-storage/screen-profile-browser.webp",
    alt: "Hollow macOS Browser tab showing Hardware and WebGL Footprint Studio, device blueprints, noise toggles, and 64-bit seed",
    label: "PROFILE → BROWSER TAB · OFFLINE PREVIEW CAPTURE",
    chips: [
      "30 Crowd Presets",
      "PCI-ID ANGLE WebGL",
      "Font & Keyboard Alignment",
      "64-bit Noise Seed",
    ],
  },
  {
    id: "overview",
    number: "02",
    name: "Overview, Proxy & Geo",
    title: "Network route lock & geo identity attachments.",
    description:
      "Review a profile's active footprint summary and verified launch egress IP at a glance, attach HTTP CONNECT or SOCKS5h proxies with encrypted write-only credentials and transient upstream retry, enable Require proxy to block accidental direct launches, and sync language and timezone to your egress country.",
    image: "/manus-storage/screen-profile-overview.webp",
    alt: "Hollow macOS Overview tab showing configured footprint summary, SOCKS5 proxy attachment, route lock, and Berlin geo identity",
    label: "PROFILE → OVERVIEW TAB · OFFLINE PREVIEW CAPTURE",
    chips: [
      "HTTP CONNECT / SOCKS5h",
      "Verified Egress IP",
      "Require Proxy Lock",
      "Geo Identity Sync",
    ],
  },
  {
    id: "fingerprint",
    number: "03",
    name: "Coherence & Inspector",
    title: "4-Pillar Coherence Audit, WAF Purge & 27-Check Inspector.",
    description:
      "Run the 4-Pillar, 10-Gate Multiplicative Coherence & Hygiene Audit (offline or live via CDP) to score IP/Network, Transport Wire, Browser/Hardware, and Storage Maturity, catch cross-profile IP collisions, selectively purge stale WAF clearance tokens without losing login cookies, and inspect 27 live browser signals.",
    image: "/manus-storage/screen-profile-fingerprint.webp",
    alt: "Hollow macOS Fingerprint Inspector showing live browser snapshot, zero inconsistencies reported, and 27-check catalog",
    label: "PROFILE → FINGERPRINT TAB · OFFLINE PREVIEW CAPTURE",
    chips: [
      "4-Pillar · 10-Gate Audit",
      "Selective WAF Purge",
      "27 Live CDP Checks",
      "IP Collision Guard",
    ],
  },
];

const profileSettingSpecs = [
  {
    id: "device-blueprints",
    number: "01",
    shortName: "Device blueprints",
    relatedControlIndex: 1,
    icon: Cpu,
    kicker: "DEVICE BLUEPRINTS",
    title: "16 blueprints & 30 crowd-blending presets",
    text: "Pick across 16 curated blueprints and 30 Chrome 157/158 & Edge 157/158 presets (macOS M1–M4 Pro, Windows RTX 3060/4060/4070 / RX 7600 / Intel UHD / Iris Xe, Linux Mesa, Android Pixel 9 & Galaxy S25) or set hardwareConcurrency (1–128), deviceMemory, PCI-ID WebGL strings, and viewport dimensions manually.",
    tags: [
      "16 Blueprints",
      "30 Crowd Presets",
      "Chrome 157/158 & Edge",
      "200–16384 px",
    ],
  },
  {
    id: "deterministic-entropy",
    number: "02",
    shortName: "Deterministic entropy",
    relatedControlIndex: 1,
    icon: Fingerprint,
    kicker: "DETERMINISTIC ENTROPY",
    title: "64-bit noise seeds, WebGL isolation & native cloaking",
    text: "Each profile carries a repeatable 64-bit noiseSeed driving optional Canvas 2D, AudioContext, DOM ClientRects, and MediaDevices controls—injected across main documents, iframes, and Web Workers with WebGL canvas isolation so 2D perturbations never corrupt WebGL outputs.",
    tags: [
      "Canvas 2D Isolation",
      "AudioContext",
      "ClientRects",
      "Workers & Iframes",
    ],
  },
  {
    id: "identity-consistency",
    number: "03",
    shortName: "Identity consistency",
    relatedControlIndex: 1,
    icon: UserRound,
    kicker: "IDENTITY CONSISTENCY",
    title: "Navigator, JS font, keyboard & Client Hints alignment",
    text: "Align high-entropy Sec-CH-UA headers, Navigator properties, OS-matched JS font probe allowlists, and a 48-key Keyboard.getLayoutMap surface alongside stable Chrome 157/158 & Edge 157/158 presets, with automatic warnings if your User-Agent conflicts with an attached Geo Identity.",
    tags: [
      "Sec-CH-UA",
      "JS Font Allowlist",
      "Keyboard Layout Map",
      "OS Mismatch Alerts",
    ],
  },
  {
    id: "network-isolation",
    number: "04",
    shortName: "Network isolation",
    relatedControlIndex: 2,
    icon: ShieldCheck,
    kicker: "NETWORK ISOLATION",
    title: "Proxy route lock, verified egress IP & leak suppression",
    text: "Route profiles through HTTP CONNECT or SOCKS5h (remote DNS) with XChaCha20-Poly1305 encrypted credentials and fast retry on transient rotating-proxy drops. Launch persists the verified egress IP onto the profile, enforces Require proxy locks, and suppresses non-proxied WebRTC UDP & QUIC.",
    tags: [
      "Verified Egress IP",
      "SOCKS5h",
      "XChaCha20-Poly1305",
      "No WebRTC UDP",
    ],
  },
  {
    id: "locale-geolocation",
    number: "05",
    shortName: "Locale & geolocation",
    relatedControlIndex: 2,
    icon: Globe2,
    kicker: "LOCALE & GEOLOCATION",
    title: "Reusable Geo Identities & country sync",
    text: "Bundle IANA timezone, Accept-Language, GPS latitude/longitude/accuracy, and claimed OS into reusable Geo Identities. Toggle Match language & timezone to proxy country to keep locale signals aligned with verified egress IP checks.",
    tags: ["IANA Timezone", "GPS Coordinates", "Egress Verify"],
  },
  {
    id: "session-persistence",
    number: "06",
    shortName: "Session persistence",
    relatedControlIndex: 3,
    icon: Cookie,
    kicker: "SESSION PERSISTENCE",
    title: "Encrypted Cookie Studio & offline staging",
    text: "Import or export Netscape cookies.txt and JSON cookie jars. Imports on stopped profiles are stored in crash-safe encrypted offline staging and hydrated via CDP before homepage navigation; running profiles support live search, delete, and clear.",
    tags: ["Netscape / JSON", "Offline Staging", "CDP Hydration"],
  },
  {
    id: "coherence-hygiene",
    number: "07",
    shortName: "Coherence & hygiene",
    relatedControlIndex: 3,
    icon: ScanSearch,
    kicker: "COHERENCE & HYGIENE",
    title: "4-Pillar, 10-Gate Coherence Audit & WAF purge",
    text: "Score every profile across IP/Network, Transport Wire, Browser/Hardware, and Storage Maturity—offline or live via CDP. Detect cross-profile IP collisions, audit cookie-jar age and maturity, and selectively purge stale Cloudflare/DataDome/Akamai WAF clearance tokens while keeping real login cookies intact.",
    tags: ["4-Pillar · 10-Gate", "Storage Forensics", "Selective WAF Purge"],
  },
  {
    id: "portable-archives",
    number: "08",
    shortName: "Portable archives",
    relatedControlIndex: 0,
    icon: Archive,
    kicker: "PORTABLE ARCHIVES",
    title: "Encrypted profile export, inspect & import",
    text: "Package any stopped profile—including browser settings, 64-bit entropy seed, geo identity, staged cookies, and Require proxy route locks—into a portable archive. Inspect its manifest before importing cleanly as a new profile on another workstation.",
    tags: ["Export Archive", "Manifest Inspect", "Preserves Route Lock"],
  },
  {
    id: "secret-vault-network-tap",
    number: "09",
    shortName: "Vault & Network Tap",
    relatedControlIndex: 4,
    icon: KeyRound,
    kicker: "SECRET VAULT & NETWORK TAP",
    title: "Origin-pinned Vault, TOTP & filtered Network Tap",
    text: "Store encrypted usernames, passwords, TOTP secrets, and bearer tokens bound to allowed origins ({{secret:alias}}) with cross-origin taint locks so models never see plaintext secrets. Attach filtered JSON/HTTP Network Taps with automatic header redaction during live sessions.",
    tags: ["Origin-Pinned Vault", "TOTP & Tokens", "Filtered Network Tap"],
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
    captions: "/captions/hollow-agent-demo.en.vtt",
    poster: "/manus-storage/hollow-agent-demo-poster.webp",
    image: "/manus-storage/hollow-agent-demo-poster.webp",
    alt: "Split-screen walkthrough of Hollow's built-in Profile Agent driving an isolated Chromium session to verify Berlin SOCKS5h egress IP and WebGL signals",
    label: "PROFILE → AGENT · 18S SPLIT-SCREEN WALKTHROUGH",
    chips: [
      "18s Split-Screen Demo",
      "Live Vision Extraction",
      "4-Step Execution",
      "Completion Proof",
    ],
  },
  {
    id: "login-automation",
    number: "02",
    name: "Website Login & 2FA",
    title: "Vault-backed website login with human 2FA handoff.",
    description:
      "Watch Tokyo Storefront · macOS sign into a portal using origin-pinned Vault placeholders ({{secret:portal_email}}, {{secret:portal_pass}}) injected locally by hollow-api so the vision model never sees plaintext passwords—then pause cleanly in awaiting_human for a 6-digit 2FA code before resuming and saving 14 isolated session cookies.",
    video: "/manus-storage/hollow-login-demo.mp4",
    captions: "/captions/hollow-login-demo.en.vtt",
    poster: "/manus-storage/hollow-login-demo-poster.webp",
    image: "/manus-storage/hollow-login-demo-poster.webp",
    alt: "Split-screen walkthrough of Hollow automating a website login with origin-pinned Vault secrets, pausing for 2FA human handoff, and verifying the authenticated dashboard",
    label: "VAULT LOGIN & 2FA · 20S SPLIT-SCREEN WALKTHROUGH",
    chips: [
      "20s Login Demo",
      "Origin-Pinned Vault",
      "Human 2FA Resume",
      "Isolated Cookie Jar",
    ],
  },
  {
    id: "profile-agent",
    number: "03",
    name: "Profile Agent",
    title: "Run multi-step AI tasks inside any profile.",
    description:
      "Describe a goal in plain English (⌘↩ to run) or launch from icon-equipped starter recipes (Audit fingerprint, Verify egress IP, Summarize page, Extract links). hollow-api streams live step_started, step_recorded, and terminal task_finished SSE events, surfaces full HTTP status and body previews if an upstream model returns non-JSON, redacts credentials, and saves prompt history.",
    video: "/manus-storage/hollow-profile-agent-demo.mp4",
    captions: "/captions/hollow-profile-agent-demo.en.vtt",
    poster: "/manus-storage/hollow-profile-agent-demo-poster.webp",
    image: "/manus-storage/hollow-profile-agent-demo-poster.webp",
    alt: "Video walkthrough of Hollow's Profile Agent running an Extract links recipe, surviving a tab switch, and outputting structured JSON",
    label: "PROFILE → AGENT · 14S WORKFLOW WALKTHROUGH",
    chips: [
      "Live SSE step_started",
      "Starter Recipes",
      "Non-JSON Diagnostics",
      "Prompt History",
    ],
  },
  {
    id: "agents-hub",
    number: "04",
    name: "Model & Provider Hub",
    title: "Bring your own local or hosted vision models.",
    description:
      "Configure any OpenAI-compatible endpoint—local Ollama, LM Studio, or vLLM alongside hosted OpenRouter or OpenAI—with write-only stored API keys. Run a one-click Endpoint Health Probe (/agent/config/health) to verify reachability, latency, and JSON compliance before starting tasks, switch active endpoints in one click, or dispatch hosted tasks via Browser Use Cloud V4.",
    video: "/manus-storage/hollow-model-hub-demo.mp4",
    captions: "/captions/hollow-model-hub-demo.en.vtt",
    poster: "/manus-storage/hollow-model-hub-demo-poster.webp",
    image: "/manus-storage/hollow-model-hub-demo-poster.webp",
    alt: "Video walkthrough of Hollow's Model and Provider Hub adding an LM Studio local vision endpoint, switching to OpenRouter Sonnet, and showing Browser Use Cloud V4",
    label: "AGENTS HUB · 14S PROVIDER WALKTHROUGH",
    chips: [
      "Endpoint Health Probe",
      "Ollama / vLLM / LM Studio",
      "Write-Only Keys",
      "Browser Use Cloud",
    ],
  },
];

const automationLayers = [
  {
    n: "01",
    icon: Bot,
    title: "Built-In Local Profile Agent & Live SSE",
    text: "Run vision-guided browser tasks directly from Profile → Agent or the local web panel. hollow-api streams live step_started, step_recorded, gate_requested, and task_finished SSE events (GET /tasks/{id}/events), captures HTTP status and body previews on non-JSON model replies, redacts credentials, and pauses cleanly in awaiting_human when operator review is needed.",
    meta: "LIVE SSE · DIAGNOSTIC CAPTURE · RESUME",
  },
  {
    n: "02",
    icon: Activity,
    title: "Multi-Provider Model Hub & Health Probe",
    text: "Connect local Ollama, LM Studio, or vLLM servers over loopback—or hosted OpenAI and OpenRouter endpoints—with write-only keys. Probe any active endpoint on demand via GET /agent/config/health to verify reachability, latency, and JSON compliance before dispatching a task.",
    meta: "HEALTH PROBE · OPENAI-COMPATIBLE · BROWSER USE V4",
  },
  {
    n: "03",
    icon: Workflow,
    title: "68 Native MCP Tools (hollow-mcp)",
    text: "Expose Hollow over stdio MCP to Claude Desktop, Cursor, Codex, or custom AI agents. Create and launch profiles, configure proxies and geo identities, stage cookies, inspect fingerprints, fill vault secrets, and drive browser tabs natively.",
    meta: "STDIO MCP · CLAUDE / CURSOR / CODEX",
  },
  {
    n: "04",
    icon: Radio,
    title: "Stateful CDP Sessions & Filtered Network Tap",
    text: "Open imperative browser sessions with DOM snapshot refs and 14 typed verbs (click, fill, press, select, toggle, hover, scroll, wait, tab management, file upload, dialogs, screenshots), plus filtered JSON/HTTP response capture with header redaction.",
    meta: "14 TYPED VERBS · DOM REFS · NETWORK TAP",
  },
  {
    n: "05",
    icon: Layers3,
    title: "Self-Healing Hybrid Playbooks & Fleet Batches",
    text: "Record live session steps into secret-scrubbed Hybrid Playbooks with quarantined selector self-healing (explicitly promote or discard healed locators), and fan out workloads across multiple profiles with Fleet Batches and live partition SSE events.",
    meta: "HYBRID PLAYBOOKS · QUARANTINED HEALS · FLEET BATCHES",
  },
  {
    n: "06",
    icon: TerminalSquare,
    title: "Scoped API Tokens, Vault & Localhost Web Panel",
    text: "Control Hollow via 127.0.0.1:8787 using revocable profile-scoped hlw_tok_ bearer tokens with per-profile ACLs and rate limits, origin-pinned Vault secrets ({{secret:...}}), and the built-in localhost control panel with single-use bootstrap nonce exchange.",
    meta: "127.0.0.1:8787 · SCOPED TOKENS · WEB PANEL",
  },
];

const mcpSnippet = `{
  "mcpServers": {
    "hollow": {
      "command": "/Applications/Hollow.app/Contents/Resources/hollow-mcp",
      "env": { "HOLLOW_API_URL": "http://127.0.0.1:8787" }
    }
  }
}`;

const capabilityGroups = [
  {
    n: "01",
    icon: Layers3,
    title: "Profiles",
    summary: "Keep every identity in its own space, and take it with you.",
    relatedSpecIndices: [7],
    items: [
      {
        icon: Layers3,
        title: "Separate profiles.",
        text: "Give each browser profile its own settings, color badge, window geometry, and dedicated browser data directory.",
      },
      {
        icon: Archive,
        title: "Portable archives.",
        text: "Export stopped profiles (with settings, staged cookies, and route locks) to archives, inspect manifests, and import cleanly.",
      },
    ],
  },
  {
    n: "02",
    icon: Cpu,
    title: "Browser signals",
    summary:
      "Pick a realistic starting point, then keep every signal consistent.",
    relatedSpecIndices: [0, 1, 2],
    items: [
      {
        icon: Cpu,
        title: "30 crowd presets.",
        text: "Apply 16 hardware blueprints and 30 Chrome 157/158 & Edge 157/158 presets across macOS, Windows, Linux, and Android.",
      },
      {
        icon: Fingerprint,
        title: "Signal alignment.",
        text: "Align Navigator properties, PCI-ID WebGL renderers, OS JS font allowlists, 48-key keyboard layout, and 64-bit noise seeds.",
      },
    ],
  },
  {
    n: "03",
    icon: Cable,
    title: "Network & location",
    summary:
      "Route each profile through its own proxy and match where it claims to be.",
    relatedSpecIndices: [3, 4],
    items: [
      {
        icon: Cable,
        title: "Proxy route locks.",
        text: "Attach HTTP CONNECT or SOCKS5h proxies with encrypted write-only credentials, Require proxy locks, and verified egress IP capture.",
      },
      {
        icon: Globe2,
        title: "Geo identities.",
        text: "Bundle timezone, Accept-Language, GPS coordinates, and claimed OS—with optional sync to verified proxy egress country.",
      },
    ],
  },
  {
    n: "04",
    icon: Cookie,
    title: "Cookies & checks",
    summary: "Manage what a profile remembers and check it before it goes out.",
    relatedSpecIndices: [5, 6],
    items: [
      {
        icon: Cookie,
        title: "Cookie Studio.",
        text: "Import and export Netscape or JSON jars, stage encrypted cookies offline, and search, delete, or clear cookies live.",
      },
      {
        icon: ScanSearch,
        title: "Coherence & WAF purge.",
        text: "Run the 4-Pillar, 10-Gate Coherence Audit with 1-click Quick Fix, detect IP collisions, and purge stale WAF clearance tokens while keeping logins.",
      },
    ],
  },
  {
    n: "05",
    icon: Activity,
    title: "Agents & secrets",
    summary:
      "Let local agents work in a profile without handing them your passwords.",
    relatedSpecIndices: [8],
    items: [
      {
        icon: Activity,
        title: "Agent & health probe.",
        text: "Run local Profile Agents with live SSE step_started/task_finished streams, non-JSON diagnostics, and /agent/config/health checks.",
      },
      {
        icon: KeyRound,
        title: "Origin-pinned Vault.",
        text: "Store encrypted credentials and TOTP secrets injected locally only on matching origins—never exposed to LLM prompts.",
      },
    ],
  },
  {
    n: "06",
    icon: Radio,
    title: "Automation",
    summary:
      "Script, record and scale browser work from the tools you already use.",
    relatedSpecIndices: [8],
    items: [
      {
        icon: Radio,
        title: "Sessions & Playbooks.",
        text: "Use 14 typed CDP verbs, filtered JSON/HTTP Network Taps, and record-and-replay Hybrid Playbooks with quarantined selector heals.",
      },
      {
        icon: TerminalSquare,
        title: "68 MCP tools & Fleets.",
        text: "Connect Claude Desktop, Cursor, or Codex over stdio MCP, orchestrate Fleet Batches, and mint profile-scoped hlw_tok_ API tokens.",
      },
    ],
  },
];

const faqs = [
  {
    q: "What is Hollow?",
    a: "Hollow is a local-first isolated browser workspace with per-profile user-agent and fingerprint controls, 4-Pillar, 10-Gate Coherence Audits with 1-click Quick Fix, selective WAF token purging, encrypted cookies, portable archives, proxies, an origin-pinned Secret Vault, and AI/MCP automation tools for macOS and Windows.",
  },
  {
    q: "Can I customise user agents and fingerprint signals?",
    a: "Profiles support 16 curated hardware blueprints and 30 crowd-blending Chrome 157/158 & Edge 157/158 presets, custom user-agent strings with Sec-CH-UA alignment, Navigator, JS font allowlist, and 48-key keyboard layout alignment, CPU/RAM/PCI-ID WebGL/screen settings, and deterministic 64-bit noise controls. The 27-check fingerprint inspector checks a running profile for inconsistencies; it does not certify stealth.",
  },
  {
    q: "What is the 4-Pillar Coherence Audit and selective WAF token purge?",
    a: "Hollow evaluates each profile offline or live via CDP across four pillars—IP & Network, Transport Wire, Browser & Hardware, and Storage Maturity—using 10 multiplicative gates plus workspace IP-collision checks, a Short Audit Report, and one-click Quick Fix Config. Selective WAF purge clears stale third-party clearance tokens (such as Cloudflare, DataDome, or Akamai) while preserving your site login cookies.",
  },
  {
    q: "How do proxies, route locks and geo identities work?",
    a: "Each profile supports HTTP CONNECT and SOCKS5h proxies with encrypted write-only credentials and automatic retry on transient upstream drops. Launch persists the verified egress IP onto the profile, Require proxy prevents accidental direct launches, non-proxied WebRTC UDP and QUIC are suppressed automatically, and Geo Identities bundle timezone, language and GPS coordinates.",
  },
  {
    q: "How do Portable Profile Archives and the Origin-Pinned Secret Vault work?",
    a: "Stopped profiles can be exported to portable archives (preserving settings, fingerprint seeds, geo identities, staged cookies, and Require proxy locks) and inspected before import. The Secret Vault encrypts usernames, passwords, TOTP secrets, and tokens pinned to allowed origins so automation injects them locally without exposing plaintext to vision models.",
  },
  {
    q: "How does cookie management work?",
    a: "You can import Netscape or JSON cookie files. In a running profile, you can inspect, delete, clear or export cookies. Imports made while the profile is stopped are encrypted in offline staging and hydrated via CDP before the next launch.",
  },
  {
    q: "What automation tools are included?",
    a: "Hollow ships with a built-in Profile Agent (with live step_started/task_finished SSE streaming, non-JSON HTTP diagnostic capture, and one-click /agent/config/health endpoint probes for Ollama, vLLM, LM Studio, OpenRouter, OpenAI and Browser Use Cloud), stateful CDP sessions with 14 typed verbs and filtered Network Taps, record-and-replay Hybrid Playbooks with quarantined selector heals, Fleet Batches, a 68-tool stdio MCP server (hollow-mcp), a built-in localhost web panel, and a loopback REST API (127.0.0.1:8787) with scoped hlw_tok_ tokens.",
  },
  {
    q: "Can I download Hollow today?",
    a: "Yes. Download Hollow.app for Macs with Apple silicon (M1 or later). Because it isn’t notarised by Apple yet, macOS warns you the first time you open it: Control-click Hollow.app and choose Open. After install, sign in inside the app with your billing email and the Access Key you receive after purchase. A Windows version is coming later.",
  },
  {
    q: "When can I purchase a subscription?",
    a: "Hollow is available now at US$9.99 per month (plus applicable tax calculated automatically at Stripe Checkout). You receive your Hollow Access Key immediately on your confirmation page after purchase—enter your billing email and Access Key when opening Hollow to activate the app, and manage invoices or cancel anytime through the Stripe Billing Portal.",
  },
  {
    q: "Does Hollow guarantee anonymity or bypass detection?",
    a: "No. Hollow is designed for profile separation and configuration visibility; it does not guarantee anonymity or bypass of third-party detection. Always verify the behavior of your own setup.",
  },
  {
    q: "What do the product images show?",
    a: "These are captures of the macOS Hollow interface rendered with an offline preview model.",
  },
];

function Brand() {
  return (
    <a className="brand" href="#top" aria-label="Hollow home">
      <img src={logo} alt="" width={34} height={34} />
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
          <Link href="/antidetect-browser-for-mac">Mac</Link>
          <a href="#questions">Questions</a>
        </nav>
        <a href="#availability" className="header-cta">
          Get Hollow <ArrowUpRight size={15} />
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
        <nav
          id="mobile-nav"
          className="mobile-nav"
          aria-label="Mobile navigation"
          onClick={() => setOpen(false)}
        >
          <a href="#inside">Inside Hollow</a>
          <a href="#profile-settings">Profile settings</a>
          <a href="#automation">Automation</a>
          <Link href="/antidetect-browser-for-mac">Mac</Link>
          <a href="#questions">Questions</a>
          <a href="#availability">
            Availability <ArrowUpRight size={16} />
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
        <p>
          Thoughtful tools, less noise. Explore the desktop interface that
          brings your browser profiles together.
        </p>
      </div>
      <div className="gallery-layout">
        <div className="gallery-copy">
          <div
            className="gallery-tabs"
            role="group"
            aria-label="Choose an app screenshot"
          >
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
            <span className="gallery-disclaimer">
              macOS light mode · captured offline
            </span>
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
          <div
            className={
              active === 0
                ? "gallery-image wide light-surface"
                : "gallery-image contained light-surface"
            }
          >
            <img
              src={item.image}
              alt={item.alt}
              width={item.image.includes("create-profile") ? 1240 : 2160}
              height={item.image.includes("create-profile") ? 1360 : 1480}
              loading="lazy"
              decoding="async"
            />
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
          Each profile gets five dedicated tabs—Overview, Agent, Browser,
          Cookies, and Checks—so hardware footprints, proxy route locks, geo
          identities, and diagnostics stay transparent and repeatable.
        </p>
      </div>

      <div className="gallery-layout">
        <div className="gallery-copy">
          <div
            className="gallery-tabs"
            role="group"
            aria-label="Choose a browser-profile settings view"
          >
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
              {item.chips.map(chip => (
                <span className="spec-chip" key={chip}>
                  {chip}
                </span>
              ))}
            </div>
            <span className="gallery-disclaimer">
              macOS HollowApp · real UI rendered with offline preview data
            </span>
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
            <img
              src={item.image}
              alt={item.alt}
              width={2160}
              height={1520}
              loading="lazy"
              decoding="async"
            />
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

function ProfileInfoContainer() {
  const [mode, setMode] = useState<"controls" | "specs">("controls");
  const [controlIdx, setControlIdx] = useState(0);
  const [specIdx, setSpecIdx] = useState(0);

  const isControls = mode === "controls";
  const activeIdx = isControls ? controlIdx : specIdx;
  const totalInMode = isControls
    ? capabilityGroups.length
    : profileSettingSpecs.length;
  const counterLabel = `${String(activeIdx + 1).padStart(2, "0")} / ${String(
    totalInMode
  ).padStart(2, "0")}`;

  const stepPrev = () => {
    if (isControls) {
      if (controlIdx > 0) {
        setControlIdx(controlIdx - 1);
      } else {
        setMode("specs");
        setSpecIdx(profileSettingSpecs.length - 1);
      }
    } else if (specIdx > 0) {
      setSpecIdx(specIdx - 1);
    } else {
      setMode("controls");
      setControlIdx(capabilityGroups.length - 1);
    }
  };

  const stepNext = () => {
    if (isControls) {
      if (controlIdx < capabilityGroups.length - 1) {
        setControlIdx(controlIdx + 1);
      } else {
        setMode("specs");
        setSpecIdx(0);
      }
    } else if (specIdx < profileSettingSpecs.length - 1) {
      setSpecIdx(specIdx + 1);
    } else {
      setMode("controls");
      setControlIdx(0);
    }
  };

  const handleRailKeyDown = (
    e: React.KeyboardEvent<HTMLButtonElement>,
    index: number,
    count: number,
    select: (next: number) => void
  ) => {
    if (e.key === "ArrowDown" || e.key === "ArrowRight") {
      e.preventDefault();
      select((index + 1) % count);
    } else if (e.key === "ArrowUp" || e.key === "ArrowLeft") {
      e.preventDefault();
      select((index - 1 + count) % count);
    } else if (e.key === "Home") {
      e.preventDefault();
      select(0);
    } else if (e.key === "End") {
      e.preventDefault();
      select(count - 1);
    }
  };

  const jumpToSpec = (idx: number) => {
    setMode("specs");
    setSpecIdx(idx);
  };

  const jumpToControl = (idx: number) => {
    setMode("controls");
    setControlIdx(idx);
  };

  return (
    <section
      id="capabilities"
      className={isControls ? "capabilities" : "capabilities capabilities-light"}
      data-theme={isControls ? "dark" : "light"}
    >
      <span id="profile-specs" className="sr-only" aria-hidden="true" />
      <div className="section-wrap">
        <div className="cap-heading">
          <div>
            <span className="eyebrow">
              <span className="eyebrow-dot" />{" "}
              {isControls ? "COHERENCE, MADE VISIBLE" : "TECHNICAL DETAILS"}
            </span>
            <h2>
              {isControls ? (
                <>
                  Your profile.
                  <br />
                  <span>Your controls.</span>
                </>
              ) : (
                <>
                  Under the hood of
                  <br />
                  <span>every browser profile.</span>
                </>
              )}
            </h2>
          </div>
          <p>
            {isControls
              ? "Explore Hollow’s browser-profile controls and deep technical specs in one place—switch views or step through each layer below."
              : "Hardware blueprints, deterministic 64-bit noise seeds, Sec-CH-UA & JS font alignment, proxy leak locks, 4-Pillar Coherence Audits with selective WAF purge, portable encrypted archives, and origin-pinned Vault secrets—documented clearly."}
          </p>
        </div>

        <div
          className="info-hub"
          role="region"
          aria-label="Profile controls and under-the-hood technical specifications"
        >
          <div className="info-hub-topbar">
            <div className="info-hub-brand">
              <span className="frame-dots" aria-hidden="true">
                <i />
                <i />
                <i />
              </span>
              <span className="info-hub-crumb">
                HOLLOW / {isControls ? "YOUR CONTROLS" : "UNDER THE HOOD"}
              </span>
            </div>

            <div
              className="info-hub-modes"
              role="tablist"
              aria-label="Choose profile information view"
            >
              <button
                type="button"
                role="tab"
                id="info-mode-controls"
                aria-selected={isControls}
                aria-controls="info-panel-controls"
                className={
                  isControls ? "info-mode-btn active" : "info-mode-btn"
                }
                onClick={() => setMode("controls")}
              >
                <span>Your controls</span>
                <span className="info-mode-count">06</span>
              </button>
              <button
                type="button"
                role="tab"
                id="info-mode-specs"
                aria-selected={!isControls}
                aria-controls="info-panel-specs"
                className={
                  !isControls ? "info-mode-btn active" : "info-mode-btn"
                }
                onClick={() => setMode("specs")}
              >
                <span>Under the hood</span>
                <span className="info-mode-count">09</span>
              </button>
            </div>

            <div className="info-hub-stepper">
              <button
                type="button"
                className="info-step-btn"
                onClick={stepPrev}
                aria-label="Previous item"
              >
                <ChevronLeft size={15} />
              </button>
              <span className="info-step-counter" aria-live="polite">
                {counterLabel}
              </span>
              <button
                type="button"
                className="info-step-btn"
                onClick={stepNext}
                aria-label="Next item"
              >
                <ChevronRight size={15} />
              </button>
            </div>
          </div>

          <div className="info-hub-body">
            <div
              className="info-hub-rail"
              role="tablist"
              aria-orientation="vertical"
              aria-label={
                isControls
                  ? "Navigate profile controls"
                  : "Navigate under-the-hood technical specifications"
              }
            >
              {isControls
                ? capabilityGroups.map(({ n, icon: GroupIcon, title }, idx) => {
                    const active = idx === controlIdx;
                    return (
                      <button
                        key={n}
                        type="button"
                        role="tab"
                        id={`info-tab-control-${n}`}
                        aria-selected={active}
                        aria-controls={`info-item-control-${n}`}
                        className={
                          active ? "info-rail-item active" : "info-rail-item"
                        }
                        onClick={() => setControlIdx(idx)}
                        onKeyDown={e =>
                          handleRailKeyDown(
                            e,
                            idx,
                            capabilityGroups.length,
                            setControlIdx
                          )
                        }
                      >
                        <span className="info-rail-num">{n}</span>
                        <GroupIcon
                          size={15}
                          strokeWidth={1.6}
                          className="info-rail-icon"
                          aria-hidden="true"
                        />
                        <span className="info-rail-label">{title}</span>
                      </button>
                    );
                  })
                : profileSettingSpecs.map(
                    ({ id, number, shortName, icon: SpecIcon }, idx) => {
                      const active = idx === specIdx;
                      return (
                        <button
                          key={id}
                          type="button"
                          role="tab"
                          id={`info-tab-spec-${id}`}
                          aria-selected={active}
                          aria-controls={`info-item-spec-${id}`}
                          className={
                            active ? "info-rail-item active" : "info-rail-item"
                          }
                          onClick={() => setSpecIdx(idx)}
                          onKeyDown={e =>
                            handleRailKeyDown(
                              e,
                              idx,
                              profileSettingSpecs.length,
                              setSpecIdx
                            )
                          }
                        >
                          <span className="info-rail-num">{number}</span>
                          <SpecIcon
                            size={15}
                            strokeWidth={1.6}
                            className="info-rail-icon"
                            aria-hidden="true"
                          />
                          <span className="info-rail-label">{shortName}</span>
                        </button>
                      );
                    }
                  )}
            </div>

            <div className="info-hub-stage">
              <div
                id="info-panel-controls"
                role="tabpanel"
                aria-labelledby="info-mode-controls"
                hidden={!isControls}
                className="info-hub-panel"
              >
                <div className="info-stage-kicker">
                  <span>YOUR PROFILE · YOUR CONTROLS</span>
                  <span>
                    {String(controlIdx + 1).padStart(2, "0")} / 06
                  </span>
                </div>
                {capabilityGroups.map(
                  (
                    {
                      n,
                      icon: GroupIcon,
                      title,
                      summary,
                      items,
                      relatedSpecIndices,
                    },
                    idx
                  ) => (
                    <article
                      className="cap-card info-hub-cap-card"
                      key={n}
                      id={`info-item-control-${n}`}
                      aria-labelledby={`cap-group-${n}`}
                      hidden={idx !== controlIdx}
                    >
                      <div className="info-card-head">
                        <div className="info-card-title-row">
                          <span className="cap-icon" aria-hidden="true">
                            <GroupIcon size={21} strokeWidth={1.5} />
                          </span>
                          <div>
                            <h3 id={`cap-group-${n}`}>{title}</h3>
                            <p className="cap-summary">{summary}</p>
                          </div>
                        </div>
                        <span className="number-mark" aria-hidden="true">
                          {n} / 06
                        </span>
                      </div>

                      <ul className="cap-items info-hub-cap-items">
                        {items.map(({ icon: Icon, title: itemTitle, text }) => (
                          <li key={itemTitle}>
                            <h4>
                              <Icon
                                size={15}
                                strokeWidth={1.6}
                                aria-hidden="true"
                              />
                              {itemTitle}
                            </h4>
                            <p>{text}</p>
                          </li>
                        ))}
                      </ul>

                      <div className="info-crosslinks">
                        <span className="tiny-label">UNDER THE HOOD</span>
                        <div className="info-crosslink-chips">
                          {relatedSpecIndices.map(specIndex => {
                            const spec = profileSettingSpecs[specIndex];
                            return (
                              <button
                                key={spec.id}
                                type="button"
                                className="info-jump-chip"
                                onClick={() => jumpToSpec(specIndex)}
                              >
                                <span>{spec.number}</span>
                                <span>{spec.shortName}</span>
                                <ChevronRight size={13} aria-hidden="true" />
                              </button>
                            );
                          })}
                        </div>
                      </div>
                    </article>
                  )
                )}
              </div>

              <div
                id="info-panel-specs"
                role="tabpanel"
                aria-labelledby="info-mode-specs"
                hidden={isControls}
                className="info-hub-panel"
              >
                <div className="info-stage-kicker">
                  <span>UNDER THE HOOD OF EVERY BROWSER PROFILE</span>
                  <span>
                    {String(specIdx + 1).padStart(2, "0")} / 09
                  </span>
                </div>
                {profileSettingSpecs.map(
                  (
                    {
                      id,
                      number,
                      icon: Icon,
                      kicker,
                      title,
                      text,
                      tags,
                      relatedControlIndex,
                    },
                    idx
                  ) => {
                    const parentControl =
                      capabilityGroups[relatedControlIndex];
                    return (
                      <article
                        className="spec-card info-hub-spec-card"
                        key={id}
                        id={`info-item-spec-${id}`}
                        hidden={idx !== specIdx}
                      >
                        <div className="spec-card-top">
                          <div className="info-spec-head-left">
                            <span className="cap-icon" aria-hidden="true">
                              <Icon size={20} strokeWidth={1.5} />
                            </span>
                            <span className="tiny-label">{kicker}</span>
                          </div>
                          <span className="number-mark" aria-hidden="true">
                            {number} / 09
                          </span>
                        </div>
                        <h3>{title}</h3>
                        <p>{text}</p>
                        <div className="chip-row">
                          {tags.map(tag => (
                            <span className="spec-chip" key={tag}>
                              {tag}
                            </span>
                          ))}
                        </div>
                        <div className="info-crosslinks">
                          <span className="tiny-label">PROFILE CONTROL</span>
                          <div className="info-crosslink-chips">
                            <button
                              type="button"
                              className="info-jump-chip"
                              onClick={() =>
                                jumpToControl(relatedControlIndex)
                              }
                            >
                              <span>{parentControl.n}</span>
                              <span>{parentControl.title}</span>
                              <ChevronRight size={13} aria-hidden="true" />
                            </button>
                          </div>
                        </div>
                      </article>
                    );
                  }
                )}
              </div>
            </div>
          </div>

          <div className="info-hub-bottombar">
            <div className="info-hub-progress-wrap">
              <div className="info-hub-progress-track" aria-hidden="true">
                <div
                  className="info-hub-progress-fill"
                  style={{
                    width: `${((activeIdx + 1) / totalInMode) * 100}%`,
                  }}
                />
              </div>
              <span className="info-hub-progress-label">
                {isControls
                  ? `Controls · ${capabilityGroups[controlIdx].title}`
                  : `Specs · ${profileSettingSpecs[specIdx].shortName}`}
              </span>
            </div>
            <div className="info-hub-bottom-actions">
              <button
                type="button"
                className="info-switch-link"
                onClick={() => {
                  if (isControls) {
                    setMode("specs");
                  } else {
                    setMode("controls");
                  }
                }}
              >
                {isControls
                  ? "Inspect under the hood (09)"
                  : "View your controls (06)"}
                <ChevronRight size={14} aria-hidden="true" />
              </button>
            </div>
          </div>
        </div>

        <div className="cap-foot">
          <span>
            <Sparkles size={16} /> Diagnostic tools, not a guarantee of evasion or
            anonymity.
          </span>
          <span>MADE FOR THE WAY YOU WORK</span>
        </div>
      </div>
    </section>
  );
}

function ShowcaseVideo({ item }: { item: (typeof automationScreens)[number] }) {
  const ref = useRef<HTMLVideoElement>(null);
  const [started, setStarted] = useState(false);

  const playDemo = () => {
    const el = ref.current;
    if (!el) return;
    void el.play();
    setStarted(true);
  };

  return (
    <div className="showcase-video-wrap">
      <video
        ref={ref}
        key={item.video}
        className="showcase-video"
        src={item.video}
        poster={item.poster}
        preload="none"
        muted
        loop
        playsInline
        controls={started}
        width={1600}
        height={900}
        aria-label={item.alt}
        aria-describedby={`${item.id}-walkthrough`}
        onPlay={() => setStarted(true)}
      >
        {"captions" in item && item.captions ? (
          <track
            kind="captions"
            srcLang="en"
            label="English"
            src={item.captions}
          />
        ) : null}
      </video>
      {started ? null : (
        <button type="button" className="showcase-play" onClick={playDemo}>
          Play demo
        </button>
      )}
    </div>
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
        backgroundImage: `linear-gradient(180deg, var(--night) 0%, color-mix(in srgb, var(--night) 66%, transparent) 14%, color-mix(in srgb, var(--night) 48%, transparent) 50%, color-mix(in srgb, var(--night) 70%, transparent) 86%, var(--night) 100%), radial-gradient(circle at 26% 42%, color-mix(in srgb, var(--night) 18%, transparent) 0%, color-mix(in srgb, var(--night) 78%, transparent) 68%), url(${emblemBg})`,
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
            Automate inside the same isolated browser profiles you inspect by
            hand—from plain-English vision agents and 68 native MCP tools to
            Hybrid Playbooks and Fleet Batches.
          </p>
        </div>

        <div className="gallery-layout">
          <div className="gallery-copy">
            <div
              className="gallery-tabs"
              role="group"
              aria-label="Choose an automation view"
            >
              {automationScreens.map((screen, i) => (
                <button
                  key={screen.id}
                  type="button"
                  className={
                    i === active ? "gallery-tab active" : "gallery-tab"
                  }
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
              <p id={`${item.id}-walkthrough`}>{item.description}</p>
              <div className="chip-row">
                {item.chips.map(chip => (
                  <span className="spec-chip" key={chip}>
                    {chip}
                  </span>
                ))}
              </div>
              <span className="gallery-disclaimer">
                macOS HollowApp · real UI rendered with offline preview data
              </span>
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
              <span>
                {"video" in item && item.video ? "HD VIDEO" : "RETINA 2X"}
              </span>
            </div>
            <div className="gallery-image showcase-image">
              {"video" in item && item.video ? (
                <ShowcaseVideo item={item} />
              ) : (
                <img
                  src={item.image}
                  alt={item.alt}
                  width={1600}
                  height={900}
                  loading="lazy"
                  decoding="async"
                />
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
                <span className="number-mark">{n} / 06</span>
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
              Point any MCP client at <code>hollow-mcp</code> to unlock 68
              native tools over stdio, or call{" "}
              <code>http://127.0.0.1:8787</code> directly with revocable
              profile-scoped bearer tokens (<code>hlw_tok_…</code>) and
              origin-pinned Vault secrets.
            </p>
            <div className="chip-row">
              <span className="spec-chip">68 MCP Tools</span>
              <span className="spec-chip">14 Typed Browser Verbs</span>
              <span className="spec-chip">Hybrid Playbooks</span>
              <span className="spec-chip">Fleet Batches</span>
            </div>
          </div>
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
              <code>{mcpSnippet}</code>
            </pre>
          </div>
        </div>
      </div>
    </section>
  );
}

function Availability() {
  // Only macOS has a build, so the card shows macOS and notes Windows rather
  // than offering a toggle for a platform with nothing to download.
  const selected = DOWNLOADS.macOS;
  const [checkoutBusy, setCheckoutBusy] = useState(false);
  const [checkoutError, setCheckoutError] = useState<string | null>(null);

  async function startCheckout() {
    if (checkoutBusy) return;
    setCheckoutBusy(true);
    setCheckoutError(null);
    try {
      const win = window as unknown as {
        dataLayer?: Array<Record<string, unknown>>;
        fbq?: (...args: unknown[]) => void;
      };
      win.dataLayer?.push({
        event: "hollow_begin_checkout",
        currency: "USD",
        value: 9.99,
      });
      win.fbq?.("track", "InitiateCheckout", {
        currency: "USD",
        value: 9.99,
      });

      const response = await fetch("/api/billing/checkout", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({}),
      });
      const payload = (await response.json().catch(() => ({}))) as {
        url?: string;
        error?: string;
      };
      if (!response.ok || !payload.url) {
        setCheckoutError(
          payload.error ||
            "Checkout is temporarily unavailable. Please try again shortly."
        );
        return;
      }
      window.location.assign(payload.url);
    } catch {
      setCheckoutError(
        "Could not reach checkout right now. Check your connection and try again."
      );
    } finally {
      setCheckoutBusy(false);
    }
  }

  return (
    <section id="availability" className="availability">
      <div className="section-wrap availability-inner">
        <div className="availability-copy">
          <span className="eyebrow">
            <span className="eyebrow-dot" /> AVAILABILITY
          </span>
          <h2>
            Ready for your
            <br />
            <span>workspace.</span>
          </h2>
          <p>
            Hollow is available now for Macs with Apple silicon at US$9.99 per
            month via Stripe Checkout. Receive your Access Key immediately after
            purchase and sign in with your email and key when you open the app.
            Windows is coming later.
          </p>
          <a className="text-link bright" href="#questions">
            Read the details <ArrowUpRight size={16} />
          </a>
          <Link className="text-link bright" href="/antidetect-browser-for-mac">
            Anti-detect browser for Mac <ArrowUpRight size={16} />
          </Link>
        </div>
        <div className="purchase-card">
          <div className="purchase-top">
            <div className="purchase-icon">
              <img src={logo} alt="" width={34} height={34} />
            </div>
            <span className="purchase-status">
              <span className="status-dot" /> MACOS · APPLE SILICON
            </span>
          </div>
          <p className="purchase-kicker">THE HOLLOW WORKSPACE</p>
          <h3>Hollow for macOS</h3>
          <p className="purchase-sub">{selected.subtitle}</p>
          <div className="purchase-divider" />
          <div className="purchase-line">
            <span>Package</span>
            <strong>{selected.packageLabel}</strong>
          </div>
          <div className="purchase-line">
            <span>Subscription</span>
            <strong>US$9.99 / month</strong>
          </div>
          <div className="purchase-line">
            <span>App sign-in</span>
            <strong>Email + Access key</strong>
          </div>
          <button
            type="button"
            className="button primary purchase-download"
            onClick={startCheckout}
            disabled={checkoutBusy}
          >
            <span>
              {checkoutBusy
                ? "Opening Stripe Checkout…"
                : "Subscribe — US$9.99 / mo"}
            </span>
            <ArrowUpRight size={17} />
          </button>
          <a
            className="button secondary purchase-download purchase-download-secondary"
            href={DOWNLOADS.macOS.href}
            download={DOWNLOADS.macOS.filename}
          >
            <span>{DOWNLOADS.macOS.label}</span>
            <Download size={17} />
          </a>
          {checkoutError ? (
            <p className="purchase-checkout-error" role="alert">
              {checkoutError}
            </p>
          ) : null}
          <p className="purchase-note">
            Checkout powered by Stripe. Applicable tax (including GST) is
            calculated automatically at checkout; cancel anytime.
          </p>
          <details className="gatekeeper-steps" id="open-unsigned">
            <summary>How to open an unsigned app on macOS</summary>
            <ol>
              {GATEKEEPER_STEPS.map(step => (
                <li key={step}>{step}</li>
              ))}
            </ol>
          </details>
          <p className="purchase-unavailable" role="note">
            Windows coming later. {DOWNLOADS.Windows.subtitle}
          </p>
          {EARLY_ACCESS_FORM_ENABLED ? (
            <EarlyAccessForm
              onSubmit={async () => {
                // TODO(early-access backend): send the sign-up to the chosen backend.
                throw new Error(
                  "Early-access sign-up is not wired to a backend yet"
                );
              }}
            />
          ) : null}
        </div>
      </div>
    </section>
  );
}

function Home() {
  usePageMeta(HOME_PAGE);
  return (
    <div id="top" className="site">
      <a className="skip-link" href="#main">
        Skip to content
      </a>
      <Header />
      <main id="main">
        <section
          className="hero"
          style={{
            backgroundImage: `linear-gradient(90deg, color-mix(in srgb, var(--night) 34%, transparent), color-mix(in srgb, var(--night) 6%, transparent)), url(${hero})`,
          }}
        >
          <div className="hero-inner section-wrap">
            <div className="hero-copy">
              <span className="eyebrow">
                <span className="eyebrow-dot" /> ISOLATED BROWSER PROFILES FOR
                MAC
              </span>
              <h1>
                Your browser.
                <br />
                <span>Your identity.</span>
              </h1>
              <p>
                Keep separate browser profiles, each with its own fingerprint
                settings, proxy and cookies, check them before you launch, and
                let AI agents use them, all in one local-first workspace on your
                Mac.
              </p>
              <div className="hero-actions">
                <a
                  href={DOWNLOADS.macOS.href}
                  download={DOWNLOADS.macOS.filename}
                  className="button primary"
                >
                  <Download size={16} /> {DOWNLOADS.macOS.label}
                </a>
                <a href="#inside" className="button secondary">
                  See how it works
                </a>
              </div>
              <div className="hero-note">
                <span className="status-dot" /> Apple silicon (M1+) · Access key
                required after install <span className="note-separator" />{" "}
                <a
                  href="#open-unsigned"
                  onClick={() => {
                    // Jumping to a closed <details> would hide the steps.
                    const steps = document.getElementById("open-unsigned");
                    if (steps instanceof HTMLDetailsElement) steps.open = true;
                  }}
                >
                  How to open it
                </a>{" "}
                <span className="note-separator" /> Windows coming later
              </div>
            </div>
          </div>
        </section>
        <div className="signal-strip">
          <div className="section-wrap signal-inner">
            <span>
              <CircleDot size={15} /> PROFILE ISOLATION, SIGNAL ALIGNMENT &amp;
              AI AUTOMATION
            </span>
            <span className="signal-right">
              FINGERPRINTS <i /> PROXIES <i /> PROFILE AGENTS <i /> 68 MCP TOOLS
            </span>
          </div>
        </div>
        <ProductGallery />
        <ProfileSettingsShowcase />
        <AutomationShowcase />
        <div
          className="midpage-stage"
          style={{
            backgroundImage: `linear-gradient(180deg, var(--night) 0%, color-mix(in srgb, var(--night) 56%, transparent) 15%, color-mix(in srgb, var(--night) 28%, transparent) 54%, color-mix(in srgb, var(--night) 58%, transparent) 84%, var(--night) 100%), radial-gradient(circle at 72% 62%, color-mix(in srgb, var(--night) 76%, transparent) 0%, color-mix(in srgb, var(--night) 22%, transparent) 62%), url(${midpageOrbit})`,
          }}
        >
          <ProfileInfoContainer />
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
                  Hollow puts granular profile-isolation controls and diagnostic
                  coherence checks in your hands. Configuring browser signals
                  does not guarantee anonymity or bypass of third-party
                  detection; verify each setup before relying on it.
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
                  <span className="faq-number">
                    {String(i + 1).padStart(2, "0")}
                  </span>
                  <span>{q}</span>
                  <span className="faq-plus" aria-hidden="true" />
                </summary>
                <p>{a}</p>
              </details>
            ))}
          </div>
        </section>
      </main>
      <footer className="footer">
        <div className="section-wrap">
          <div className="footer-top">
            <div>
              <Brand />
              <p>
                Browser profile control &amp; AI automation for macOS. Windows
                coming later.
              </p>
            </div>
            <div className="footer-links">
              <a href="#inside">Inside Hollow</a>
              <a href="#profile-settings">Profile settings</a>
              <a href="#automation">Automation</a>
              <Link href="/antidetect-browser-for-mac">Mac</Link>
              <a href="#availability">Availability</a>
              <Link href="/orders">Purchase history</Link>
              <Link href="/terms">Terms of Service</Link>
              <Link href="/privacy">Privacy Policy</Link>
            </div>
          </div>
          <div className="footer-bottom">
            <span>© {new Date().getFullYear()} HOLLOW</span>
            <span>MACOS · WINDOWS COMING LATER</span>
            <a href="#top">BACK TO TOP ↑</a>
          </div>
        </div>
      </footer>
    </div>
  );
}

export default Home;
