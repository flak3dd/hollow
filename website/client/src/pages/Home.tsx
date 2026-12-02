import { useEffect, useRef, useState } from "react";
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
  CreditCard,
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
    href: "/downloads/Hollow-macOS.dmg",
    filename: "Hollow-macOS.dmg",
    label: "Download for macOS",
    subtitle:
      "For Macs with Apple silicon (M1 or later). Sign in with your billing email and the Access Key received after purchase.",
    packageLabel: "Hollow.app (.dmg), Apple silicon",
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
  "Open Hollow-macOS.dmg and drag Hollow.app to Applications.",
  "Control-click Hollow.app and choose Open.",
  "If macOS still blocks it, open System Settings → Privacy & Security and click Open Anyway.",
];

const gallery = [
  {
    id: "workspace",
    number: "01",
    name: "Workspace",
    title: "Calm, spacious, and live.",
    description:
      "A two-region macOS workspace with a quiet profile rail, unobstructed browser canvas, and inline adaptive agent composer—available in Midnight Atlas Dark and Pearl Alabaster Light.",
    image: "/manus-storage/screen-workspace-light.webp",
    alt: "Hollow's macOS Pearl Alabaster light-mode workspace showing a live Berlin Research session with Chrome 146 fingerprint parity",
    label: "MACOS WORKSPACE · PEARL ALABASTER LIGHT",
    badge: "MACOS LIGHT",
    disclaimer: "macOS Hollow Calm light mode · offline preview capture",
    isLight: true,
  },
  {
    id: "fleet",
    number: "02",
    name: "Fleet Overview",
    title: "Every profile, its route, and its health at a glance.",
    description:
      "Scan running profiles, filter by OS or health status, trigger one-click Auto-fix on drifted profiles, and launch or stop sessions without leaving the fleet canvas.",
    image: "/manus-storage/screen-fleet-dark.webp",
    alt: "Hollow's macOS dark-mode fleet overview showing four isolated profiles with live status dots and one-click Auto-fix",
    label: "ALL PROFILES FLEET · MIDNIGHT ATLAS DARK",
    badge: "MACOS DARK",
    disclaimer: "macOS Hollow Calm dark mode · offline preview capture",
    isLight: false,
  },
  {
    id: "profile",
    number: "03",
    name: "New Profile",
    title: "Set the stage in three steps.",
    description:
      "Press ⌘N to pair an OS hardware blueprint, proxy and geo route, and agent presence mode (Whisper, Co-Pilot, or Cockpit) in one guided composer.",
    image: "/manus-storage/screen-create-profile-calm.webp",
    alt: "Hollow's macOS guided New Browser Profile composer with OS blueprint picker, proxy route, and agent presence controls",
    label: "GUIDED PROFILE COMPOSER · ⌘N",
    badge: "⌘N COMPOSER",
    disclaimer: "macOS Hollow Calm dark mode · offline preview capture",
    isLight: false,
  },
  {
    id: "command-palette",
    number: "04",
    name: "Quick Jump (⌘K)",
    title: "Keyboard-first profile control.",
    description:
      "Summon the universal ⌘K command palette from anywhere to jump between profiles, open Route, Device, Health, or Agent settings, or launch and stop sessions instantly.",
    image: "/manus-storage/screen-command-palette.webp",
    alt: "Hollow's macOS universal Command-K quick jump palette over an active browser session",
    label: "UNIVERSAL QUICK JUMP · ⌘K",
    badge: "⌘K PALETTE",
    disclaimer: "macOS Hollow Calm dark mode · offline preview capture",
    isLight: false,
  },
];

const profileSettingScreens = [
  {
    id: "browser",
    number: "01",
    name: "Device & Engine",
    title: "Hardware & WebGL Footprint Studio + Hollow Engine.",
    description:
      "Pick a real-device footprint, edit WebGL and hardware fields directly, or switch per profile between Standard Chromium and the opt-in Hollow Engine fork.",
    image: "/manus-storage/screen-profile-browser.webp",
    alt: "Hollow macOS Profile Settings Device tab showing 48 Chrome 146 blueprints, Browser engine selector, and editable Advanced hardware and WebGL controls",
    label: "PROFILE SETTINGS → DEVICE · OFFLINE PREVIEW CAPTURE",
    chips: [
      "48 Chrome 146 Blueprints",
      "Hollow Fork (Native)",
      "Editable WebGL & Hardware",
      "64-bit Noise Seed",
    ],
  },
  {
    id: "overview",
    number: "02",
    name: "Route & Proxy",
    title: "Network route lock & geo identity attachments.",
    description:
      "Bind a dedicated proxy with Require proxy fail-closed protection, auto-purge stale WAF cookies on IP rotation, and sync locale to your exit country.",
    image: "/manus-storage/screen-profile-overview.webp",
    alt: "Hollow macOS Profile Settings Route tab showing Berlin Residential proxy lock, Require proxy toggle, WAF purge on IP change, and Europe/Berlin geo identity",
    label: "PROFILE SETTINGS → ROUTE · OFFLINE PREVIEW CAPTURE",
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
    name: "Health & Auto-fix",
    title: "4-Pillar, 10-Gate Coherence Audit, Auto-fix & 27-Check Inspector.",
    description:
      "Spot configuration drift before launch, resolve mismatches with one-click Auto-fix, clear stale WAF tokens without losing logins, and inspect live signals.",
    image: "/manus-storage/screen-profile-fingerprint.webp",
    alt: "Hollow macOS Profile Settings Health tab catching three mismatches at 14/100 with one-click Auto-fix Issues and selective WAF cookie purge",
    label: "PROFILE SETTINGS → HEALTH · OFFLINE PREVIEW CAPTURE",
    chips: [
      "4-Pillar · 10-Gate Audit",
      "1-Click Auto-fix",
      "Selective WAF Purge",
      "27 Live CDP Checks",
    ],
  },
  {
    id: "agent-drawer",
    number: "04",
    name: "Agent & Memory",
    title: "Per-profile autonomy, overlay presence & Memory Cloud.",
    description:
      "Set autonomy level, browser overlay mode, active model endpoint, typing realism, Saved Playbooks, and origin-scoped memory without leaving the canvas.",
    image: "/manus-storage/screen-profile-agent-drawer.webp",
    alt: "Hollow macOS Profile Settings Agent tab showing three-state autonomy, browser overlay selector, model endpoint picker, and Memory Cloud disclosure",
    label: "PROFILE SETTINGS → AGENT · OFFLINE PREVIEW CAPTURE",
    chips: [
      "3-State Autonomy",
      "Whisper / Co-Pilot / Cockpit",
      "Origin Memory Recall",
      "Saved Playbooks",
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
    title: "48 Chrome 146 blueprints & 30 crowd-blending presets",
    text: "Pick across 48 curated Chrome 146 blueprints (15 macOS M1–M4 Pro/Max, 15 Windows RTX/RX/Intel, 15 Android Pixel/Galaxy/OnePlus/Xiaomi, 3 Linux Mesa) plus 30 crowd-blending presets (78 total), or edit hardwareConcurrency (1–128), deviceMemory, PCI-ID WebGL vendor/renderer, and viewport dimensions directly in Hollow.app or the localhost panel.",
    tags: [
      "48 Chrome 146 Blueprints",
      "30 Crowd Presets",
      "Editable WebGL & Hardware",
      "200–16384 px",
    ],
  },
  {
    id: "hollow-engine-fork",
    number: "02",
    shortName: "Hollow Engine fork",
    relatedControlIndex: 1,
    icon: Layers3,
    kicker: "HOLLOW ENGINE FORK",
    title: "Opt-in Native Chromium 146 startup fingerprinting",
    text: "Choose Standard (Vendored) Chromium or opt in per profile to the Hollow Engine Chromium 146 fork. Hollow writes a versioned fingerprint.json contract (0600 atomic write) passed via --hollow-fingerprint=<path> so User-Agent + Client Hints, navigator hardware, timezone/locale, WebGL GPUInfo, and seeded noise PRNG apply natively before any page script executes—backed by a golden-vector parity suite.",
    tags: [
      "Chromium 146 Fork",
      "--hollow-fingerprint",
      "Native Startup Overrides",
      "Parity Verified",
    ],
  },
  {
    id: "deterministic-entropy",
    number: "03",
    shortName: "Deterministic entropy",
    relatedControlIndex: 1,
    icon: Fingerprint,
    kicker: "DETERMINISTIC ENTROPY",
    title: "64-bit noise seeds, WebGL isolation & native cloaking",
    text: "Each profile carries a repeatable 64-bit noiseSeed driving optional Canvas 2D, AudioContext, DOM ClientRects, and MediaDevices controls—applied consistently across main documents, iframes, and Web Workers with WebGL canvas isolation so 2D perturbations never corrupt WebGL outputs.",
    tags: [
      "Canvas 2D Isolation",
      "AudioContext",
      "ClientRects",
      "Workers & Iframes",
    ],
  },
  {
    id: "identity-consistency",
    number: "04",
    shortName: "Identity consistency",
    relatedControlIndex: 1,
    icon: UserRound,
    kicker: "IDENTITY CONSISTENCY",
    title: "Navigator, JS font, keyboard & Client Hints alignment",
    text: "Align high-entropy Sec-CH-UA headers, Navigator properties, OS-matched JS font probe allowlists, and a 48-key Keyboard.getLayoutMap surface alongside Chrome 146 blueprints, with automatic warnings if your User-Agent conflicts with an attached Geo Identity.",
    tags: [
      "Sec-CH-UA",
      "JS Font Allowlist",
      "Keyboard Layout Map",
      "OS Mismatch Alerts",
    ],
  },
  {
    id: "network-isolation",
    number: "05",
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
    number: "06",
    shortName: "Locale & geolocation",
    relatedControlIndex: 2,
    icon: Globe2,
    kicker: "LOCALE & GEOLOCATION",
    title: "Reusable Geo Identities & country sync",
    text: "Bundle IANA timezone, Accept-Language, GPS latitude/longitude/accuracy, and claimed OS into reusable Geo Identities. Toggle Sync timezone & language to proxy to keep locale signals aligned with verified egress IP checks.",
    tags: ["IANA Timezone", "GPS Coordinates", "Egress Verify"],
  },
  {
    id: "session-persistence",
    number: "07",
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
    number: "08",
    shortName: "Coherence & hygiene",
    relatedControlIndex: 3,
    icon: ScanSearch,
    kicker: "COHERENCE & HYGIENE",
    title: "4-Pillar, 10-Gate Coherence Audit, Auto-fix & WAF purge",
    text: "Score every profile across IP/Network, Transport Wire, Browser/Hardware, and Storage Maturity—offline or live via CDP—with one-click Auto-fix Issues. Detect cross-profile IP collisions, audit cookie-jar age and maturity, and selectively purge stale Cloudflare/DataDome/Akamai WAF clearance tokens while keeping real login cookies intact.",
    tags: ["4-Pillar · 10-Gate", "1-Click Auto-fix", "Selective WAF Purge"],
  },
  {
    id: "portable-archives",
    number: "09",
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
    number: "10",
    shortName: "Vault & Guardrails",
    relatedControlIndex: 4,
    icon: KeyRound,
    kicker: "SECRET VAULT, MEMORY & GUARDRAILS",
    title: "Origin-pinned Vault, TOTP, Stall Recovery & Budget Guards",
    text: "Store encrypted usernames, passwords, TOTP secrets, and bearer tokens bound to allowed origins ({{secret:alias}}) with cross-origin taint locks so models never see plaintext secrets. Pair Filtered Network Taps with Stall & 2-step cycle detection, origin-cached SQLite memory recall, endpoint capability memoization, and per-task token/USD budget circuit breakers.",
    tags: [
      "Origin-Pinned Vault",
      "Stall & Cycle Recovery",
      "Token & USD Budgets",
      "Filtered Network Tap",
    ],
  },
];

const automationScreens = [
  {
    id: "agent-walkthrough",
    number: "01",
    name: "E-Commerce Checkout Guard",
    title: "Fill saved presets & cards with approval — never auto-submit.",
    description:
      "Berlin Buyer · Win11 (DE Residential · RTX 3060) applies promo SPRING15 (-€32.85), fills shipping from Personal Details preset {{preset:berlin_home}} and payment from Saved Card {{card:visa_4821}} (model sees only label + last 4) after per-fill approval on Mac or iPhone Face ID, then locks in Post-Card Freeze so you submit Pay €186.15 manually.",
    video: "/manus-storage/hollow-agent-demo.mp4",
    captions: "/captions/hollow-agent-demo.en.vtt",
    poster: "/manus-storage/hollow-agent-demo-poster.webp",
    image: "/manus-storage/hollow-agent-demo-poster.webp",
    alt: "Split-screen walkthrough of Hollow automating an EU e-commerce checkout with Personal Details presets, Saved Card per-fill approval, and Post-Card Freeze before manual payment",
    label: "E-COMMERCE CHECKOUT · 16S SPLIT-SCREEN WALKTHROUGH",
    chips: [
      "Saved Cards & Presets",
      "Per-Fill Approval",
      "Post-Card Freeze",
      "iPhone Face ID",
    ],
  },
  {
    id: "login-automation",
    number: "02",
    name: "Client Portal Login & 2FA",
    title: "Vault-backed seller console sign-in with human 2FA handoff.",
    description:
      "Tokyo Storefront · macOS (JP Fiber · Apple M3 · Hollow Engine) signs into an APAC seller console using origin-pinned @vault:kanto_ops credentials injected locally by hollow-api, pauses cleanly in awaiting_human for a 6-digit authenticator code, then resumes to verify live payouts and seal 18 isolated session cookies.",
    video: "/manus-storage/hollow-login-demo.mp4",
    captions: "/captions/hollow-login-demo.en.vtt",
    poster: "/manus-storage/hollow-login-demo-poster.webp",
    image: "/manus-storage/hollow-login-demo-poster.webp",
    alt: "Split-screen walkthrough of Hollow signing into an APAC seller console with origin-pinned Vault secrets, pausing for 6-digit 2FA handoff, and persisting 18 isolated cookies",
    label: "PORTAL LOGIN & 2FA · 16S SPLIT-SCREEN WALKTHROUGH",
    chips: [
      "Origin-Pinned Vault",
      "Human 2FA Resume",
      "Hollow Engine",
      "18 Isolated Cookies",
    ],
  },
  {
    id: "profile-agent",
    number: "03",
    name: "Monthly Invoice Collection",
    title: "Download billing PDFs, steer mid-run, and export a JSON ledger.",
    description:
      "Finance Ops · macOS (Apple M4 Pro) opens CloudStack Billing, filters Q4 2026 statements, downloads all 4 monthly PDF invoices sequentially, takes a mid-run Live Steer note to include the corporate tax ID without restarting, and passes the upfront result_json proof ($4,820.00) with one-click Copy, Edit, and Re-run.",
    video: "/manus-storage/hollow-profile-agent-demo.mp4",
    captions: "/captions/hollow-profile-agent-demo.en.vtt",
    poster: "/manus-storage/hollow-profile-agent-demo-poster.webp",
    image: "/manus-storage/hollow-profile-agent-demo-poster.webp",
    alt: "Split-screen walkthrough of Hollow collecting four monthly PDF invoices from a SaaS billing portal, applying a Live Steer instruction, and outputting a verified JSON ledger",
    label: "FINANCE OPS · 16S SPLIT-SCREEN WALKTHROUGH",
    chips: [
      "4 PDF Invoices",
      "Mid-Run Live Steer",
      "result_json Proof",
      "Copy / Edit / Re-run",
    ],
  },
  {
    id: "agents-hub",
    number: "04",
    name: "Multi-Region Storefront QA",
    title: "Probe model health and verify GBP, EUR & JPY checkouts at once.",
    description:
      "Agents Studio probes a local Ollama model (GET /agent/config/health -> OK · 42 ms, $0.25 cap, 70 MCP tools) and dispatches London Mobile (Pixel 9 · £149), Berlin Research (Win11 RTX 3060 · €169), and Tokyo Storefront (macOS M3 · ¥26,800) concurrently to verify currencies, VAT/tax notices, and locales in 11.4 seconds with zero regressions.",
    video: "/manus-storage/hollow-model-hub-demo.mp4",
    captions: "/captions/hollow-model-hub-demo.en.vtt",
    poster: "/manus-storage/hollow-model-hub-demo-poster.webp",
    image: "/manus-storage/hollow-model-hub-demo-poster.webp",
    alt: "Split-screen walkthrough of Agents Studio probing local Ollama health (OK 42 ms) and running a 3-profile Fleet Batch verifying GBP, EUR, and JPY checkout pages simultaneously",
    label: "FLEET BATCH QA · 16S SPLIT-SCREEN WALKTHROUGH",
    chips: [
      "Health Probe · 42 ms",
      "3-Profile Fleet Batch",
      "GB · DE · JP Parity",
      "Local Ollama ($0.00)",
    ],
  },
];

const automationSpotlights = [
  {
    id: "profile-agent-sse",
    n: "01",
    icon: Bot,
    eyebrow: "01 · LIVE PROFILE AGENT",
    title: "Built-In Local Profile Agent & Live SSE",
    text: "Run multi-step browser tasks from a text snapshot of the page inside any isolated profile while watching live step_started and task_finished SSE events stream in real time. Steer the next action mid-flight, pause or take over manually, and copy, edit, or re-run finished steps with automatic stall and cycle recovery.",
    chips: [
      "Live Steer",
      "SSE Stream",
      "Stall & Cycle Recovery",
      "Copy · Edit · Re-run",
    ],
    chromeLabel: "HOLLOW · BERLIN RESEARCH · LIVE AGENT",
    image: "/manus-storage/screen-profile-agent.webp",
    width: 2160,
    height: 1350,
    alt: "HollowApp macOS example showing the Built-In Local Profile Agent running inside the Berlin Research profile with a live verification reticle, Steer next step input, Pause and Stop controls, and Step 2 SSE trace",
    caption:
      "Berlin Research · Windows 11 · RTX 3060 — live SSE trace, verification reticle, and mid-run Steer controls.",
    reversed: false,
  },
  {
    id: "model-hub-health",
    n: "02",
    icon: Activity,
    eyebrow: "02 · MODEL HUB & PROBE",
    title: "Multi-Provider Model Hub & Health Probe",
    text: "Wire local Ollama, LM Studio, or vLLM endpoints alongside OpenRouter and OpenAI in one workspace. Switch active models inline, verify reachability and latency in one click via GET /agent/config/health, and enforce per-task token and USD budget caps before a run starts.",
    chips: [
      "Ollama · LM Studio · vLLM",
      "OpenRouter · OpenAI",
      "GET /agent/config/health",
      "Per-Task USD Caps",
    ],
    chromeLabel: "HOLLOW · AGENTS STUDIO · PROVIDERS & HEALTH",
    image: "/manus-storage/screen-model-hub.webp",
    width: 2360,
    height: 1656,
    alt: "HollowApp macOS example showing the Multi-Provider Model Hub with Local Ollama active, OpenRouter Sonnet and OpenAI GPT-4.1 saved endpoints, token and USD budget settings, and a green OK 42 ms Test active health probe result",
    caption:
      "Agents Studio — active local model, saved cloud fallbacks, context/cost controls, and a live OK · 42 ms health probe.",
    reversed: true,
  },
  {
    id: "autofill-vault-wallet",
    n: "03",
    icon: CreditCard,
    eyebrow: "03 · ENCRYPTED WALLET & PRESETS",
    title: "Saved Cards, Personal Details & Per-Fill Approval",
    text: "Store payment cards ({{card:…}}) alongside reusable personal detail presets ({{preset:…}} — name, email, phone, and shipping or billing addresses) in one XChaCha20-Poly1305 encrypted local wallet. Agents only ever see a card’s label and last four digits; every form or checkout fill requires your explicit per-fill approval with spend caps and field checkboxes, and Post-Card Freeze guarantees the agent never submits an order on its own.",
    chips: [
      "Saved Cards (Last 4 Only)",
      "Personal Detail Presets",
      "Per-Fill Approval",
      "Post-Card Freeze",
    ],
    chromeLabel: "HOLLOW · SETTINGS · AUTOFILL VAULT & WALLET",
    image: "/manus-storage/screen-autofill-vault.webp",
    width: 2280,
    height: 1760,
    alt: "HollowApp macOS example showing Settings Autofill Vault & Wallet with Pending Fill Approvals (Personal Visa •••• 4821, TOTAL €186.15, Approve Fill Only Never Submit), Saved Cards and Personal Details tabs, spend caps, Offline Practice Sandbox, and metadata-only fill receipts",
    caption:
      "Encrypted Autofill Vault — Pending per-fill card approval (FILL ONLY · NEVER SUBMITS), Saved Cards & Personal Details presets, spend caps, and metadata-only audit receipts.",
    reversed: false,
  },
];

const automationLayers = [
  {
    n: "01",
    icon: Bot,
    title: "Adaptive Profile Agent",
    text: "Run multi-step browser tasks inside any profile with Live Steer, step_started/task_finished SSE streaming, automatic stall recovery, and selectable Copy / Edit / Re-run results.",
  },
  {
    n: "02",
    icon: Activity,
    title: "Local & Hosted Model Hub",
    text: "Connect Ollama, LM Studio, or vLLM alongside OpenRouter and OpenAI—with one-click GET /agent/config/health checks and per-task token and USD budget limits.",
  },
  {
    n: "03",
    icon: Workflow,
    title: "70 Native MCP Tools",
    text: "Connect Claude Desktop, Cursor, or Codex over stdio (hollow-mcp) to manage profiles, proxies, cookies, audits, Vault secrets, and live browser tabs.",
  },
  {
    n: "04",
    icon: Radio,
    title: "CDP Sessions & Filtered Network Tap",
    text: "Drive pages imperatively using DOM refs and 14 typed browser actions, and capture filtered JSON/HTTP responses with automatic header redaction.",
  },
  {
    n: "05",
    icon: Layers3,
    title: "Self-Healing Hybrid Playbooks & Fleets",
    text: "Record live steps into reusable playbooks with quarantined selector repairs, and run parallel workloads across profiles with Fleet Batches.",
  },
  {
    n: "06",
    icon: TerminalSquare,
    title: "Local API, Vault & Web Panel",
    text: "Automate via 127.0.0.1:8787 with profile-scoped bearer tokens (hlw_tok_…), origin-pinned Vault secrets, and the built-in localhost control panel.",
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
    relatedSpecIndices: [8],
    items: [
      {
        icon: Layers3,
        title: "Separate profiles.",
        text: "Dedicated browser data directory, color badge, and window geometry per identity—switchable via the rail or ⌘K.",
      },
      {
        icon: Archive,
        title: "Portable archives.",
        text: "Export stopped profiles to encrypted archives, inspect manifests, and move setups cleanly between Macs.",
      },
    ],
  },
  {
    n: "02",
    icon: Cpu,
    title: "Browser signals",
    summary:
      "Start from realistic device footprints and keep every signal consistent.",
    relatedSpecIndices: [0, 1, 2, 3],
    items: [
      {
        icon: Cpu,
        title: "48 Chrome 146 blueprints.",
        text: "Curated macOS, Windows, Android, and Linux device templates plus direct WebGL, CPU, RAM, and screen editing.",
      },
      {
        icon: Fingerprint,
        title: "Hollow Engine & signals.",
        text: "Coordinated Navigator, fonts, keyboard layout, and noise seeds—with an opt-in native Chromium 146 fork.",
      },
    ],
  },
  {
    n: "03",
    icon: Cable,
    title: "Network & location",
    summary:
      "Route each profile through its own proxy and match where it claims to be.",
    relatedSpecIndices: [4, 5],
    items: [
      {
        icon: Cable,
        title: "Proxy route locks.",
        text: "Fail-closed proxy enforcement with encrypted credentials, egress verification, and WebRTC leak suppression.",
      },
      {
        icon: Globe2,
        title: "Geo identities.",
        text: "Reusable timezone, language, and GPS presets that can stay synced to your verified exit country.",
      },
    ],
  },
  {
    n: "04",
    icon: Cookie,
    title: "Cookies & checks",
    summary: "Manage what a profile remembers and verify it before launch.",
    relatedSpecIndices: [6, 7],
    items: [
      {
        icon: Cookie,
        title: "Cookie Studio.",
        text: "Live cookie search and cleanup plus encrypted offline staging for Netscape and JSON jars.",
      },
      {
        icon: ScanSearch,
        title: "Coherence & WAF purge.",
        text: "Pre-flight audits with one-click Auto-fix, IP collision detection, and login-safe WAF token clearing.",
      },
    ],
  },
  {
    n: "05",
    icon: Activity,
    title: "Agents & secrets",
    summary:
      "Let local agents work in a profile with clear confirmations and blind credentials.",
    relatedSpecIndices: [9],
    items: [
      {
        icon: Activity,
        title: "Adaptive agent & guardrails.",
        text: "Inline model switching, mid-run steering, stall recovery, health probes, and per-task budget caps.",
      },
      {
        icon: KeyRound,
        title: "Origin-pinned Vault.",
        text: "Encrypted logins, TOTP secrets, and tokens injected locally on matching origins—never exposed to LLMs.",
      },
    ],
  },
  {
    n: "06",
    icon: Radio,
    title: "Automation",
    summary:
      "Script, record, and scale browser work from the tools you already use.",
    relatedSpecIndices: [9],
    items: [
      {
        icon: Radio,
        title: "Sessions & Playbooks.",
        text: "Imperative CDP sessions, filtered HTTP taps, and record-and-replay playbooks with quarantined selector repairs.",
      },
      {
        icon: TerminalSquare,
        title: "70 MCP tools & Fleets.",
        text: "Native stdio MCP server for coding agents, parallel Fleet Batches, and scoped loopback API tokens.",
      },
    ],
  },
];

const faqs = [
  {
    q: "Which Macs are supported?",
    a: "Hollow ships as an Apple silicon (M1 or later) macOS disk image (Hollow-macOS.dmg). No separate Intel build is listed, and Windows is planned for a future release.",
  },
  {
    q: "What stays local vs. what leaves my Mac?",
    a: "Profiles, browser data directories, cookies, Secret Vault entries, and the loopback API (127.0.0.1:8787) stay strictly local. Only Stripe billing, license verification, and any hosted LLM provider you choose to configure communicate externally.",
  },
  {
    q: "Which AI models can I bring?",
    a: "Connect any OpenAI-compatible server—local Ollama, LM Studio, or vLLM over loopback, or hosted OpenRouter and OpenAI—with write-only stored keys and optional per-task token and USD budget limits.",
  },
  {
    q: "How do subscriptions, Access Keys, and cancellation work?",
    a: "Subscriptions are billed monthly via Stripe Checkout with applicable tax calculated automatically. Your Access Key is issued immediately on confirmation, and you can manage invoices or cancel anytime through the Stripe Billing Portal.",
  },
  {
    q: "Can I migrate existing cookies or move profiles to another Mac?",
    a: "Yes. Import Netscape or JSON cookie jars into running or stopped profiles, and export any stopped profile as a portable encrypted archive to inspect and import on another workstation.",
  },
  {
    q: "What do the screenshots and walkthroughs show?",
    a: "Captures of the macOS Hollow interface rendered with an offline preview model to illustrate real workflows without exposing live credentials or production accounts.",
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

function Header({
  onSelectTourMode,
  onSelectStudioTab,
}: {
  onSelectTourMode: (mode: "workspace" | "settings") => void;
  onSelectStudioTab: (tab: "demos" | "mcp") => void;
}) {
  const [open, setOpen] = useState(false);
  return (
    <header className="header">
      <div className="header-inner">
        <Brand />
        <nav className="desktop-nav" aria-label="Main navigation">
          <a href="#inside" onClick={() => onSelectTourMode("workspace")}>
            Workspace
          </a>
          <a href="#automation" onClick={() => onSelectStudioTab("demos")}>
            Automation
          </a>
          <a href="#capabilities">Specs</a>
          <Link href="/antidetect-browser-for-mac">Mac</Link>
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
          <a href="#inside" onClick={() => onSelectTourMode("workspace")}>
            Workspace
          </a>
          <a
            href="#profile-settings"
            onClick={() => onSelectTourMode("settings")}
          >
            Profile settings
          </a>
          <a href="#automation" onClick={() => onSelectStudioTab("demos")}>
            Automation
          </a>
          <a href="#capabilities">Specs</a>
          <Link href="/antidetect-browser-for-mac">Mac</Link>
          <a href="#availability">
            Get Hollow <ArrowUpRight size={16} />
          </a>
        </nav>
      )}
    </header>
  );
}

function UnifiedProductTour({
  mode,
  onModeChange,
}: {
  mode: "workspace" | "settings";
  onModeChange: (next: "workspace" | "settings") => void;
}) {
  const [workspaceIdx, setWorkspaceIdx] = useState(0);
  const [settingsIdx, setSettingsIdx] = useState(0);

  const isWorkspace = mode === "workspace";
  const activeIdx = isWorkspace ? workspaceIdx : settingsIdx;
  const totalInMode = isWorkspace
    ? gallery.length
    : profileSettingScreens.length;
  const counterLabel = `${String(activeIdx + 1).padStart(2, "0")} / ${String(
    totalInMode
  ).padStart(2, "0")}`;

  const stepPrev = () => {
    if (isWorkspace) {
      if (workspaceIdx > 0) setWorkspaceIdx(workspaceIdx - 1);
      else {
        onModeChange("settings");
        setSettingsIdx(profileSettingScreens.length - 1);
      }
    } else if (settingsIdx > 0) {
      setSettingsIdx(settingsIdx - 1);
    } else {
      onModeChange("workspace");
      setWorkspaceIdx(gallery.length - 1);
    }
  };

  const stepNext = () => {
    if (isWorkspace) {
      if (workspaceIdx < gallery.length - 1) setWorkspaceIdx(workspaceIdx + 1);
      else {
        onModeChange("settings");
        setSettingsIdx(0);
      }
    } else if (settingsIdx < profileSettingScreens.length - 1) {
      setSettingsIdx(settingsIdx + 1);
    } else {
      onModeChange("workspace");
      setWorkspaceIdx(0);
    }
  };

  const activeWorkspace = gallery[workspaceIdx];
  const activeSetting = profileSettingScreens[settingsIdx];

  return (
    <section className="tour-section band-light" id="inside">
      <div className="section-wrap">
        <span id="profile-settings" className="sr-only" aria-hidden="true" />
        <div className="section-heading compact-heading">
          <div>
            <span className="eyebrow">
              <span className="eyebrow-dot" /> INSIDE HOLLOW
            </span>
            <h2>
              Isolated profiles.
              <br />
              <span>Verified before launch.</span>
            </h2>
          </div>
          <p>
            Manage your profile fleet, lock proxies, tune Chrome 146 hardware or
            the Hollow Engine fork, and run pre-flight coherence audits from one
            native macOS workspace.
          </p>
        </div>

        <div
          className="stage-hub"
          role="region"
          aria-label="Interactive workspace and profile settings tour"
        >
          <div className="stage-topbar">
            <div className="info-hub-brand">
              <span className="frame-dots" aria-hidden="true">
                <i />
                <i />
                <i />
              </span>
              <span className="info-hub-crumb">
                HOLLOW /{" "}
                {isWorkspace ? "MACOS WORKSPACE" : "PROFILE SETTINGS DRAWER"}
              </span>
            </div>

            <div
              className="info-hub-modes"
              role="tablist"
              aria-label="Choose workspace or profile settings tour"
            >
              <button
                type="button"
                role="tab"
                aria-selected={isWorkspace}
                aria-controls="tour-panel-workspace"
                className={
                  isWorkspace ? "info-mode-btn active" : "info-mode-btn"
                }
                onClick={() => onModeChange("workspace")}
              >
                <span>Workspace</span>
                <span className="info-mode-count">04</span>
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={!isWorkspace}
                aria-controls="tour-panel-settings"
                className={
                  !isWorkspace ? "info-mode-btn active" : "info-mode-btn"
                }
                onClick={() => onModeChange("settings")}
              >
                <span>Profile Settings</span>
                <span className="info-mode-count">04</span>
              </button>
            </div>

            <div className="info-hub-stepper">
              <button
                type="button"
                className="info-step-btn"
                onClick={stepPrev}
                aria-label="Previous screenshot"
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
                aria-label="Next screenshot"
              >
                <ChevronRight size={15} />
              </button>
            </div>
          </div>

          <div
            id="tour-panel-workspace"
            role="tabpanel"
            hidden={!isWorkspace}
            className="stage-body"
          >
            <div className="stage-rail">
              <div
                className="stage-tab-list"
                role="group"
                aria-label="Choose a workspace view"
              >
                {gallery.map((g, i) => (
                  <button
                    key={g.id}
                    type="button"
                    className={
                      i === workspaceIdx ? "stage-tab active" : "stage-tab"
                    }
                    onClick={() => setWorkspaceIdx(i)}
                    aria-pressed={i === workspaceIdx}
                  >
                    <span className="tab-number">{g.number}</span>
                    <span>{g.name}</span>
                    <ChevronRight size={14} aria-hidden="true" />
                  </button>
                ))}
              </div>
              <div className="stage-caption">
                <span className="tiny-label">
                  WORKSPACE / {activeWorkspace.number}
                </span>
                <h3>{activeWorkspace.title}</h3>
                <p>{activeWorkspace.description}</p>
                <span className="gallery-disclaimer">
                  {activeWorkspace.disclaimer}
                </span>
              </div>
            </div>

            <div className="stage-media">
              <div
                className={
                  activeWorkspace.isLight
                    ? "stage-image-wrap light-surface"
                    : "stage-image-wrap"
                }
              >
                <img
                  src={activeWorkspace.image}
                  alt={activeWorkspace.alt}
                  width={2160}
                  height={1350}
                  loading="lazy"
                  decoding="async"
                />
              </div>
              <div className="stage-media-foot">
                <span>{activeWorkspace.label}</span>
                <button
                  type="button"
                  className="info-switch-link"
                  onClick={() => onModeChange("settings")}
                >
                  Inspect Profile Settings (04)
                  <ChevronRight size={13} aria-hidden="true" />
                </button>
              </div>
            </div>
          </div>

          <div
            id="tour-panel-settings"
            role="tabpanel"
            hidden={isWorkspace}
            className="stage-body"
          >
            <div className="stage-rail">
              <div
                className="stage-tab-list"
                role="group"
                aria-label="Choose a profile settings tab"
              >
                {profileSettingScreens.map((screen, i) => (
                  <button
                    key={screen.id}
                    type="button"
                    className={
                      i === settingsIdx ? "stage-tab active" : "stage-tab"
                    }
                    onClick={() => setSettingsIdx(i)}
                    aria-pressed={i === settingsIdx}
                  >
                    <span className="tab-number">{screen.number}</span>
                    <span>{screen.name}</span>
                    <ChevronRight size={14} aria-hidden="true" />
                  </button>
                ))}
              </div>
              <div className="stage-caption">
                <span className="tiny-label">
                  PROFILE SETTINGS / {activeSetting.number}
                </span>
                <h3>{activeSetting.title}</h3>
                <p>{activeSetting.description}</p>
                <div className="chip-row compact-chips">
                  {activeSetting.chips.map(chip => (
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

            <div className="stage-media">
              <div className="stage-image-wrap">
                <img
                  src={activeSetting.image}
                  alt={activeSetting.alt}
                  width={2160}
                  height={1350}
                  loading="lazy"
                  decoding="async"
                />
              </div>
              <div className="stage-media-foot">
                <span>{activeSetting.label}</span>
                <button
                  type="button"
                  className="info-switch-link"
                  onClick={() => onModeChange("workspace")}
                >
                  Back to Workspace (04)
                  <ChevronRight size={13} aria-hidden="true" />
                </button>
              </div>
            </div>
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
      className={
        isControls ? "capabilities" : "capabilities capabilities-light"
      }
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
              ? "Switch between a plain-English overview of your controls and the ten technical layers underneath every profile."
              : "Exact parameters, storage formats, and verification boundaries for every layer of a Hollow profile."}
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
                <span className="info-mode-count">
                  {String(profileSettingSpecs.length).padStart(2, "0")}
                </span>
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
                  <span>{String(controlIdx + 1).padStart(2, "0")} / 06</span>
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
                    {String(specIdx + 1).padStart(2, "0")} /{" "}
                    {String(profileSettingSpecs.length).padStart(2, "0")}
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
                    const parentControl = capabilityGroups[relatedControlIndex];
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
                            {number} /{" "}
                            {String(profileSettingSpecs.length).padStart(
                              2,
                              "0"
                            )}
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
                              onClick={() => jumpToControl(relatedControlIndex)}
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
                  ? `Inspect under the hood (${String(profileSettingSpecs.length).padStart(2, "0")})`
                  : "View your controls (06)"}
                <ChevronRight size={14} aria-hidden="true" />
              </button>
            </div>
          </div>
        </div>

        <div className="cap-foot">
          <span>
            <Sparkles size={16} /> Diagnostic tools, not a guarantee of evasion
            or anonymity.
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

function UnifiedAutomationStudio({
  tab,
  onTabChange,
}: {
  tab: "demos" | "mcp";
  onTabChange: (next: "demos" | "mcp") => void;
}) {
  const [activeDemo, setActiveDemo] = useState(0);
  const item = automationScreens[activeDemo];

  return (
    <section
      className="studio-section automation-section"
      id="automation"
      style={{
        backgroundImage: `linear-gradient(180deg, var(--night) 0%, color-mix(in srgb, var(--night) 66%, transparent) 14%, color-mix(in srgb, var(--night) 48%, transparent) 50%, color-mix(in srgb, var(--night) 70%, transparent) 86%, var(--night) 100%), radial-gradient(circle at 26% 42%, color-mix(in srgb, var(--night) 18%, transparent) 0%, color-mix(in srgb, var(--night) 78%, transparent) 68%), url(${emblemBg})`,
      }}
    >
      <div className="section-wrap">
        <div className="section-heading compact-heading">
          <div>
            <span className="eyebrow">
              <span className="eyebrow-dot" /> AUTOMATION &amp; MCP
            </span>
            <h2>
              Built-in AI agents,
              <br />
              <span>MCP &amp; local API.</span>
            </h2>
          </div>
          <p>
            Automate inside the same isolated profiles you inspect by hand—watch
            live agent runs or connect Claude, Cursor, and Codex over stdio MCP.
          </p>
        </div>

        <div
          className="stage-hub studio-hub"
          role="region"
          aria-label="Automation walkthroughs, MCP tools, and local API"
        >
          <div className="stage-topbar">
            <div className="info-hub-brand">
              <span className="frame-dots" aria-hidden="true">
                <i />
                <i />
                <i />
              </span>
              <span className="info-hub-crumb">
                HOLLOW / {tab === "demos" ? "LIVE DEMOS" : "MCP & LOCAL API"}
              </span>
            </div>

            <div
              className="info-hub-modes"
              role="tablist"
              aria-label="Choose an automation view"
            >
              <button
                type="button"
                role="tab"
                id="studio-tab-demos"
                aria-selected={tab === "demos"}
                aria-controls="studio-panel-demos"
                className={
                  tab === "demos" ? "info-mode-btn active" : "info-mode-btn"
                }
                onClick={() => onTabChange("demos")}
              >
                <span>Live Demos</span>
                <span className="info-mode-count">04</span>
              </button>
              <button
                type="button"
                role="tab"
                id="studio-tab-mcp"
                aria-selected={tab === "mcp"}
                aria-controls="studio-panel-mcp"
                className={
                  tab === "mcp" ? "info-mode-btn active" : "info-mode-btn"
                }
                onClick={() => onTabChange("mcp")}
              >
                <span>MCP &amp; API</span>
                <span className="info-mode-count">70</span>
              </button>
            </div>

            <div className="studio-topbar-meta">
              <span className="tiny-label">LOOPBACK · 127.0.0.1:8787</span>
            </div>
          </div>

          <div
            id="studio-panel-demos"
            role="tabpanel"
            aria-labelledby="studio-tab-demos"
            hidden={tab !== "demos"}
            className="stage-body"
          >
            <div className="stage-rail">
              <div
                className="stage-tab-list"
                role="group"
                aria-label="Choose a walkthrough video"
              >
                {automationScreens.map((screen, i) => (
                  <button
                    key={screen.id}
                    type="button"
                    className={
                      i === activeDemo ? "stage-tab active" : "stage-tab"
                    }
                    onClick={() => setActiveDemo(i)}
                    aria-pressed={i === activeDemo}
                  >
                    <span className="tab-number">{screen.number}</span>
                    <span>{screen.name}</span>
                    <ChevronRight size={14} aria-hidden="true" />
                  </button>
                ))}
              </div>
              <div className="stage-caption">
                <span className="tiny-label">WALKTHROUGH / {item.number}</span>
                <h3>{item.title}</h3>
                <p id={`${item.id}-walkthrough`}>{item.description}</p>
                <div className="chip-row compact-chips">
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

            <div className="stage-media">
              <div className="stage-video-wrap">
                <ShowcaseVideo item={item} />
              </div>
              <div className="stage-media-foot">
                <span>{item.label}</span>
                <button
                  type="button"
                  className="info-switch-link"
                  onClick={() => onTabChange("mcp")}
                >
                  Inspect MCP &amp; API (70)
                  <ChevronRight size={13} aria-hidden="true" />
                </button>
              </div>
            </div>
          </div>

          <div
            id="studio-panel-mcp"
            role="tabpanel"
            aria-labelledby="studio-tab-mcp"
            hidden={tab !== "mcp"}
            className="studio-mcp-panel"
          >
            <div className="code-strip studio-code-strip">
              <div className="code-strip-copy">
                <span className="eyebrow">
                  <span className="eyebrow-dot" /> MCP &amp; LOOPBACK QUICKSTART
                </span>
                <h3>Connect Claude Desktop, Cursor, or Codex in seconds.</h3>
                <p>
                  Point any MCP client at <code>hollow-mcp</code> for 70 native
                  tools over stdio, or call <code>http://127.0.0.1:8787</code>{" "}
                  with profile-scoped bearer tokens (<code>hlw_tok_…</code>).
                </p>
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

            <div className="auto-grid auto-grid-compact">
              {automationLayers.map(({ n, icon: Icon, title, text }) => (
                <article className="auto-card auto-card-compact" key={n}>
                  <div className="auto-card-top">
                    <span className="cap-icon cap-icon-sm">
                      <Icon size={16} strokeWidth={1.6} />
                    </span>
                    <span className="number-mark">{n} / 06</span>
                  </div>
                  <h3>{title}</h3>
                  <p>{text}</p>
                </article>
              ))}
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}

function AgentSpotlights() {
  return (
    <section
      className="studio-section auto-spotlight-section band-light"
      id="agent-spotlights"
    >
      <div className="section-wrap">
        <div className="section-heading compact-heading auto-spotlight-heading">
          <div>
            <span className="eyebrow">
              <span className="eyebrow-dot" /> AGENT WORKSPACE, MODELS &amp;
              WALLET
            </span>
            <h2>
              Live agent control, model hub
              <br />
              <span>&amp; encrypted autofill wallet.</span>
            </h2>
          </div>
          <p>
            Steer running profile tasks over live SSE, probe local and cloud
            model endpoints in one click, and fill forms or checkouts with
            encrypted saved cards and personal detail presets only after you
            approve each fill.
          </p>
        </div>

        <div
          className="auto-spotlight-stack"
          aria-label="Profile agent, model hub, and encrypted autofill wallet examples"
        >
          {automationSpotlights.map(spotlight => {
            const Icon = spotlight.icon;
            return (
              <article
                id={spotlight.id}
                key={spotlight.id}
                className={
                  spotlight.reversed
                    ? "auto-spotlight-row auto-spotlight-row--reversed"
                    : "auto-spotlight-row"
                }
              >
                <div className="auto-spotlight-copy">
                  <div className="auto-spotlight-meta">
                    <span className="cap-icon cap-icon-sm">
                      <Icon size={16} strokeWidth={1.6} />
                    </span>
                    <span className="eyebrow">
                      <span className="eyebrow-dot" /> {spotlight.eyebrow}
                    </span>
                  </div>
                  <h3>{spotlight.title}</h3>
                  <p>{spotlight.text}</p>
                  <div className="chip-row compact-chips">
                    {spotlight.chips.map(chip => (
                      <span className="spec-chip" key={chip}>
                        {chip}
                      </span>
                    ))}
                  </div>
                  <span className="gallery-disclaimer">
                    macOS HollowApp · real UI rendered with offline preview data
                  </span>
                </div>

                <figure className="auto-spotlight-media">
                  <div className="auto-spotlight-chrome">
                    <span className="frame-dots" aria-hidden="true">
                      <i />
                      <i />
                      <i />
                    </span>
                    <span className="auto-spotlight-chrome-label">
                      {spotlight.chromeLabel}
                    </span>
                    <span className="number-mark">
                      {spotlight.n} /{" "}
                      {String(automationSpotlights.length).padStart(2, "0")}
                    </span>
                  </div>
                  <div className="auto-spotlight-image-wrap">
                    <img
                      src={spotlight.image}
                      alt={spotlight.alt}
                      width={spotlight.width}
                      height={spotlight.height}
                      loading="lazy"
                      decoding="async"
                    />
                  </div>
                  <figcaption className="auto-spotlight-foot">
                    {spotlight.caption}
                  </figcaption>
                </figure>
              </article>
            );
          })}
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
    <section id="availability" className="availability band-light">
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
            One local-first macOS app—no cloud profile sync, no seat tiers, and
            no per-profile fees. Subscribe to receive your Access Key
            immediately, then download Hollow.app and activate locally.
          </p>
          <div className="availability-links">
            <a className="text-link bright" href="#questions">
              Read the details <ArrowUpRight size={16} />
            </a>
            <Link
              className="text-link bright"
              href="/antidetect-browser-for-mac"
            >
              Anti-detect browser for Mac <ArrowUpRight size={16} />
            </Link>
          </div>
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
  const [tourMode, setTourMode] = useState<"workspace" | "settings">(
    "workspace"
  );
  const [studioTab, setStudioTab] = useState<"demos" | "mcp">("demos");

  useEffect(() => {
    const syncFromHash = () => {
      const hash = window.location.hash;
      if (hash === "#profile-settings") setTourMode("settings");
      else if (hash === "#inside") setTourMode("workspace");
      else if (hash === "#automation") setStudioTab("demos");
    };
    syncFromHash();
    window.addEventListener("hashchange", syncFromHash);
    return () => window.removeEventListener("hashchange", syncFromHash);
  }, []);

  return (
    <div id="top" className="site">
      <a className="skip-link" href="#main">
        Skip to content
      </a>
      <Header onSelectTourMode={setTourMode} onSelectStudioTab={setStudioTab} />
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
                  Explore the workspace
                </a>
              </div>
              <div className="hero-note">
                <span className="status-dot" /> Apple silicon (M1+) · Access key
                required after install <span className="note-separator" />{" "}
                <a
                  href="#open-unsigned"
                  onClick={() => {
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
        <UnifiedProductTour mode={tourMode} onModeChange={setTourMode} />
        <UnifiedAutomationStudio tab={studioTab} onTabChange={setStudioTab} />
        <div className="signal-strip">
          <div className="section-wrap signal-inner">
            <span>
              <CircleDot size={15} /> PROFILE ISOLATION, SIGNAL ALIGNMENT &amp;
              AI AUTOMATION
            </span>
            <span className="signal-right">
              48 BLUEPRINTS <i /> HOLLOW ENGINE <i /> PROFILE AGENTS <i /> 70
              MCP TOOLS
            </span>
          </div>
        </div>
        <AgentSpotlights />
        <div
          className="midpage-stage"
          style={{
            backgroundImage: `linear-gradient(180deg, var(--night) 0%, color-mix(in srgb, var(--night) 56%, transparent) 15%, color-mix(in srgb, var(--night) 28%, transparent) 54%, color-mix(in srgb, var(--night) 58%, transparent) 84%, var(--night) 100%), radial-gradient(circle at 72% 62%, color-mix(in srgb, var(--night) 76%, transparent) 0%, color-mix(in srgb, var(--night) 22%, transparent) 62%), url(${midpageOrbit})`,
          }}
        >
          <ProfileInfoContainer />
          <section className="statement-bar-wrap section-wrap">
            <div className="statement-bar">
              <div className="statement-bar-head">
                <span className="eyebrow">
                  <span className="eyebrow-dot" /> OUR POINT OF VIEW
                </span>
                <h2>
                  Control the signals. <span>Understand the limits.</span>
                </h2>
              </div>
              <p>
                Hollow puts granular profile-isolation controls and diagnostic
                coherence checks in your hands. Configuring browser signals does
                not guarantee anonymity or bypass of third-party detection;
                verify each setup before relying on it.
              </p>
              <a href="#questions" className="text-link bright">
                Read FAQ <ArrowUpRight size={16} />
              </a>
            </div>
          </section>
        </div>
        <Availability />
        <div className="faq-band">
          <section className="faq faq-compact section-wrap" id="questions">
            <div className="faq-head">
              <div>
                <span className="eyebrow">
                  <span className="eyebrow-dot" /> GOOD TO KNOW
                </span>
                <h2>
                  A few things, <span>clearly.</span>
                </h2>
              </div>
              <p className="faq-sub">
                Practical answers on macOS compatibility, local privacy, models,
                portability, and billing.
              </p>
            </div>
            <div className="faq-grid">
              <div className="faq-col">
                {faqs
                  .slice(0, Math.ceil(faqs.length / 2))
                  .map(({ q, a }, i) => (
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
              <div className="faq-col">
                {faqs.slice(Math.ceil(faqs.length / 2)).map(({ q, a }, i) => (
                  <details key={q}>
                    <summary>
                      <span className="faq-number">
                        {String(i + 1 + Math.ceil(faqs.length / 2)).padStart(
                          2,
                          "0"
                        )}
                      </span>
                      <span>{q}</span>
                      <span className="faq-plus" aria-hidden="true" />
                    </summary>
                    <p>{a}</p>
                  </details>
                ))}
              </div>
            </div>
          </section>
        </div>
      </main>
      <footer className="footer">
        <div className="section-wrap">
          <div className="footer-top">
            <div>
              <Brand />
              <p>
                Local-first browser profile control &amp; AI automation for
                macOS.
              </p>
            </div>
            <div className="footer-links">
              <a href="#inside" onClick={() => setTourMode("workspace")}>
                Workspace
              </a>
              <a
                href="#profile-settings"
                onClick={() => setTourMode("settings")}
              >
                Profile settings
              </a>
              <a href="#automation" onClick={() => setStudioTab("demos")}>
                Automation
              </a>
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
