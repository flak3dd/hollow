import { useEffect, useRef, useState } from "react";
import { HOME_PAGE } from "@shared/seo";
import { usePageMeta } from "@/usePageMeta";
import { useCheckout } from "@/lib/checkout";
import { SiteFooterLinks } from "@/components/SiteChrome";
import { PRODUCT_FACTS } from "@shared/productFacts";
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
  Lock,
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
  MacDownloadEmailForm,
} from "@/components/EarlyAccessForm";

const logo = "/manus-storage/hollow-icon-128.webp";
const hero = "/manus-storage/hollow-hero-stack.webp?v=2";
const heroSrcSet =
  "/manus-storage/hollow-hero-stack-960.webp 960w, /manus-storage/hollow-hero-stack.webp?v=2 2688w";
const emblemBg = "/manus-storage/hollow-emblem-bg.webp";
const midpageOrbit = "/hollow-midpage-orbit.webp";

// Only builds that open on the stated platform are offered for download.
// macOS: Developer ID signed (not yet notarized) Apple silicon build; 7-day
// trial, then email + Access Key sign-in.
// Windows: developer preview built from source, so there is deliberately no
// download link. iOS: companion built with Xcode; not on the App Store.
const DOWNLOADS = {
  macOS: {
    href: "/downloads/Hollow-macOS.dmg",
    filename: "Hollow-macOS.dmg",
    label: "Download for macOS",
    subtitle:
      "For Macs with Apple silicon (M1 or later). Open the app for a 7-day trial with no card, or sign in with your billing email and Access Key.",
    packageLabel: "Hollow.app (.dmg), Apple silicon",
  },
  Windows: {
    href: null,
    filename: null,
    label: "Windows: developer preview",
    subtitle:
      "The Windows client is a developer preview you build from source, so there is no Windows download here yet.",
    packageLabel: "Build from source",
  },
} as const;

const GATEKEEPER_STEPS = [
  "Open Hollow-macOS.dmg and drag Hollow.app into Applications.",
  "Control-click Hollow.app and choose Open.",
  "If macOS still blocks it, go to System Settings → Privacy & Security and click Open Anyway.",
];

const gallery = [
  {
    id: "workspace",
    number: "01",
    name: "Workspace",
    title: "Everything in one clean window.",
    description:
      "Your profiles sit on the left, the live browser sits in the middle, and the built-in AI assistant stays out of the way until you need it—in dark or light mode.",
    image: "/manus-storage/screen-workspace-light.webp",
    alt: "Hollow on macOS in light mode showing a live browser profile",
    label: "MACOS WORKSPACE · LIGHT MODE",
    badge: "MACOS LIGHT",
    disclaimer: "macOS app screenshot using sample data",
    isLight: true,
  },
  {
    id: "fleet",
    number: "02",
    name: "All Profiles",
    title: "See every profile, its proxy, and its status at a glance.",
    description:
      "Check which profiles are running, filter by folder, tag, OS, or health status, fix setup mismatches in one click, and start or stop browsers from one screen.",
    image: "/manus-storage/screen-fleet-dark.webp",
    alt: "Hollow on macOS in dark mode showing four separate browser profiles",
    label: "ALL PROFILES · DARK MODE",
    badge: "MACOS DARK",
    disclaimer: "macOS app screenshot using sample data",
    isLight: false,
  },
  {
    id: "profile",
    number: "03",
    name: "New Profile",
    title: "Create a new profile in three quick steps.",
    description:
      "Press ⌘N to pick a device preset, attach a proxy and location, and choose how hands-on you want the built-in AI assistant to be.",
    image: "/manus-storage/screen-create-profile-calm.webp",
    alt: "Hollow's New Profile window on macOS with device, proxy, and assistant options",
    label: "NEW PROFILE · ⌘N",
    badge: "⌘N NEW",
    disclaimer: "macOS app screenshot using sample data",
    isLight: false,
  },
  {
    id: "command-palette",
    number: "04",
    name: "Quick Jump (⌘K)",
    title: "Switch profiles without touching the mouse.",
    description:
      "Press ⌘K from anywhere to jump to another profile, open its proxy, device, health, or agent settings, or start and stop a browser right away.",
    image: "/manus-storage/screen-command-palette.webp",
    alt: "Hollow's Command-K quick jump menu on macOS",
    label: "QUICK JUMP · ⌘K",
    badge: "⌘K MENU",
    disclaimer: "macOS app screenshot using sample data",
    isLight: false,
  },
];

const profileSettingScreens = [
  {
    id: "browser",
    number: "01",
    name: "Device & Engine",
    title: "Device presets, custom hardware, and Hollow Engine.",
    description:
      "Start from a real device preset, edit graphics and hardware values yourself, or switch any profile between standard Chromium and the optional Hollow Engine build.",
    image: "/manus-storage/screen-profile-browser.webp",
    alt: "Hollow Profile Settings Device tab showing 48 Chrome 146 presets and hardware controls",
    label: "PROFILE SETTINGS → DEVICE",
    chips: [
      "48 Chrome 146 Presets",
      "Hollow Engine (Optional)",
      "Editable WebGL & Hardware",
      "Consistent Noise Seed",
    ],
  },
  {
    id: "overview",
    number: "02",
    name: "Route & Proxy",
    title: "Dedicated proxies and matching locations.",
    description:
      "Lock a profile to its own proxy so it never connects over your home IP by accident, clear old challenge cookies when an IP changes, and match timezone and language to the proxy's country.",
    image: "/manus-storage/screen-profile-overview.webp",
    alt: "Hollow Profile Settings Route tab showing proxy lock and Berlin location settings",
    label: "PROFILE SETTINGS → ROUTE",
    chips: [
      "HTTP & SOCKS5 Proxies",
      "Verified Exit IP",
      "Require Proxy Lock",
      "Timezone & Language Sync",
    ],
  },
  {
    id: "fingerprint",
    number: "03",
    name: "Health & Auto-fix",
    title: "Catch setup mismatches before you open a site.",
    description:
      "Run a quick pre-launch check to spot mismatched timezones, proxies, or browser settings, fix common issues in one click, and clear old bot-check cookies without signing yourself out.",
    image: "/manus-storage/screen-profile-fingerprint.webp",
    alt: "Hollow Profile Settings Health tab showing setup checks and one-click Auto-fix",
    label: "PROFILE SETTINGS → HEALTH",
    chips: [
      "Pre-Launch Health Check",
      "1-Click Auto-fix",
      "Keep Login Cookies",
      "53 Coherence Checks",
    ],
  },
  {
    id: "agent-drawer",
    number: "04",
    name: "Agent & Memory",
    title: "Control how the AI assistant works in each profile.",
    description:
      "Choose when the assistant should ask before acting, pick which local or cloud AI model it uses, replay saved workflows, and review notes saved for each site.",
    image: "/manus-storage/screen-profile-agent-drawer.webp",
    alt: "Hollow Profile Settings Agent tab showing approval settings, model picker, and saved workflows",
    label: "PROFILE SETTINGS → AGENT",
    chips: ["Approval Rules", "Model Picker", "Site Notes", "Saved Workflows"],
  },
];

const profileSettingSpecs = [
  {
    id: "device-blueprints",
    number: "01",
    shortName: "Device presets",
    relatedControlIndex: 1,
    icon: Cpu,
    kicker: "DEVICE PRESETS",
    title: "48 Chrome 146 presets plus manual hardware controls",
    text: "Pick from 48 ready-made Chrome 146 setups across Mac, Windows, Android, and Linux (plus 30 common everyday configs), or set CPU cores, memory, WebGL graphics strings, and screen size yourself.",
    tags: [
      "48 Chrome 146 Presets",
      "Mac · Win · Android · Linux",
      "Custom WebGL & CPU/RAM",
      "Custom Screen Size",
    ],
  },
  {
    id: "hollow-engine-fork",
    number: "02",
    shortName: "Hollow Engine",
    relatedControlIndex: 1,
    icon: Layers3,
    kicker: "HOLLOW ENGINE",
    title: "Optional Chromium 146 build with startup-level settings",
    text: "Run profiles on standard Chromium or switch on the Hollow Engine Chromium 146 build. Hollow passes the profile's user-agent, hardware, timezone, language, WebGL, and noise settings at browser startup so they are in place before any webpage script runs.",
    tags: [
      "Chromium 146 Build",
      "Applied at Startup",
      "Per-Profile Choice",
      "Tested for Consistency",
    ],
  },
  {
    id: "deterministic-entropy",
    number: "03",
    shortName: "Consistent noise",
    relatedControlIndex: 1,
    icon: Fingerprint,
    kicker: "CONSISTENT NOISE",
    title: "Repeatable Canvas, audio, and layout noise per profile",
    text: "Each profile has its own saved 64-bit seed for optional Canvas, audio, page-layout, and media-device noise. That keeps readings steady for the same profile across tabs, iframes, and workers without messing up WebGL graphics.",
    tags: ["Canvas 2D", "Audio", "Page Layout", "Tabs, Iframes & Workers"],
  },
  {
    id: "identity-consistency",
    number: "04",
    shortName: "Matching browser details",
    relatedControlIndex: 1,
    icon: UserRound,
    kicker: "BROWSER DETAILS",
    title: "Keep user-agent, fonts, keyboard, and headers lined up",
    text: "Match Client Hints headers, Navigator fields, font lists, and keyboard layouts to the operating system your profile claims to use—with a plain warning if your user-agent doesn't match your chosen location.",
    tags: [
      "Client Hints",
      "OS Font Lists",
      "Keyboard Layout",
      "Mismatch Warnings",
    ],
  },
  {
    id: "network-isolation",
    number: "05",
    shortName: "Proxy protection",
    relatedControlIndex: 2,
    icon: ShieldCheck,
    kicker: "PROXY PROTECTION",
    title: "Per-profile proxies, exit IP checks, and WebRTC leak blocking",
    text: "Connect each profile through HTTP or SOCKS5 proxies with passwords encrypted on your Mac. Hollow checks the exit IP on launch, blocks the browser from opening if a required proxy is down, and turns off non-proxied WebRTC UDP traffic.",
    tags: [
      "Exit IP Check",
      "HTTP & SOCKS5",
      "Encrypted Passwords",
      "WebRTC Leak Protection",
    ],
  },
  {
    id: "locale-geolocation",
    number: "06",
    shortName: "Location & timezone",
    relatedControlIndex: 2,
    icon: Globe2,
    kicker: "LOCATION & TIMEZONE",
    title: "Reusable locations that match your proxy country",
    text: "Save timezone, browser language, GPS coordinates, and operating system as reusable locations. Turn on automatic proxy sync to keep a profile's timezone and language matched to where its proxy exits.",
    tags: ["Timezone", "GPS Coordinates", "Language Match"],
  },
  {
    id: "session-persistence",
    number: "07",
    shortName: "Cookie manager",
    relatedControlIndex: 3,
    icon: Cookie,
    kicker: "COOKIES & LOGINS",
    title: "Import, search, clean up, and export cookies",
    text: "Bring in or export cookies in Netscape or JSON format. If you import cookies while a profile is closed, Hollow stores them encrypted and loads them before your homepage opens; while it's running, you can search or delete cookies live.",
    tags: ["Netscape & JSON", "Encrypted When Closed", "Live Search & Delete"],
  },
  {
    id: "coherence-hygiene",
    number: "08",
    shortName: "Health checks",
    relatedControlIndex: 3,
    icon: ScanSearch,
    kicker: "HEALTH CHECKS",
    title: "Pre-launch checks, one-click fixes, and safe cookie cleanup",
    text: "Check a profile's proxy, browser headers, hardware settings, and cookies before or during a session. Fix mismatches in one click, spot two profiles sharing the same IP, and clear old Cloudflare, DataDome, or Akamai challenge cookies while keeping your logins.",
    tags: ["Pre-Launch Check", "1-Click Auto-fix", "Keep Logins Intact"],
  },
  {
    id: "portable-archives",
    number: "09",
    shortName: "Profile backups",
    relatedControlIndex: 0,
    icon: Archive,
    kicker: "PROFILE BACKUPS",
    title: "Export and move profiles between Macs",
    text: "Save any closed profile—including its settings, noise seed, location, imported cookies, and proxy lock—into a single archive file. Preview what's inside before importing it on another Mac.",
    tags: ["Export File", "Preview Contents", "Keeps Proxy Lock"],
  },
  {
    id: "secret-vault-network-tap",
    number: "10",
    shortName: "Passwords & limits",
    relatedControlIndex: 4,
    icon: KeyRound,
    kicker: "PASSWORDS & SAFETY LIMITS",
    title: "Saved logins, 2FA codes, loop protection, and spend caps",
    text: "Store usernames, passwords, 2FA secrets, and API tokens encrypted on your Mac and tied to specific websites, so AI models never see your real passwords. Add per-task token or dollar limits, and let Hollow stop an agent automatically if it repeats itself.",
    tags: [
      "Site-Locked Passwords",
      "Loop Protection",
      "Token & Dollar Limits",
      "Network Inspector",
    ],
  },
];

const automationScreens = [
  {
    id: "agent-walkthrough",
    number: "01",
    name: "Checkout Autofill",
    title: "Fill addresses and cards with your approval—never auto-buy.",
    description:
      "Watch an agent apply a discount code, fill in a saved shipping address and card (seeing only the card nickname and last four digits) after you approve on your Mac, and then stop so you click Pay yourself.",
    video: "/manus-storage/hollow-agent-demo.mp4",
    captions: "/captions/hollow-agent-demo.en.vtt",
    poster: "/manus-storage/hollow-agent-demo-poster.webp",
    image: "/manus-storage/hollow-agent-demo-poster.webp",
    alt: "Video walkthrough of Hollow filling a checkout form with saved details and card approval without submitting payment",
    label: "CHECKOUT AUTOFILL · 16S DEMO",
    chips: [
      "Saved Cards & Addresses",
      "Approve Every Fill",
      "Stops Before Paying",
      "Card Cooldown Gates",
    ],
  },
  {
    id: "login-automation",
    number: "02",
    name: "Sign-In & 2FA",
    title: "Sign in with saved passwords and pause for 2FA.",
    description:
      "See a profile sign into a seller dashboard using encrypted saved credentials without exposing the password to the AI model, pause for you to enter a 6-digit 2FA code, and keep the session signed in for next time.",
    video: "/manus-storage/hollow-login-demo.mp4",
    captions: "/captions/hollow-login-demo.en.vtt",
    poster: "/manus-storage/hollow-login-demo-poster.webp",
    image: "/manus-storage/hollow-login-demo-poster.webp",
    alt: "Video walkthrough of Hollow signing into a portal with saved credentials and pausing for a 2FA code",
    label: "SIGN-IN & 2FA · 16S DEMO",
    chips: [
      "Hidden Passwords",
      "Pauses for 2FA",
      "Hollow Engine",
      "Keeps You Signed In",
    ],
  },
  {
    id: "profile-agent",
    number: "03",
    name: "Downloading Invoices",
    title: "Download monthly PDFs, guide the agent live, and export a summary.",
    description:
      "Watch a profile open a billing portal, download four monthly PDF invoices, take a quick mid-run note from you to include your tax ID without starting over, and export a clean JSON summary.",
    video: "/manus-storage/hollow-profile-agent-demo.mp4",
    captions: "/captions/hollow-profile-agent-demo.en.vtt",
    poster: "/manus-storage/hollow-profile-agent-demo-poster.webp",
    image: "/manus-storage/hollow-profile-agent-demo-poster.webp",
    alt: "Video walkthrough of Hollow downloading four monthly PDF invoices and exporting a clean summary",
    label: "INVOICE DOWNLOADS · 16S DEMO",
    chips: [
      "4 PDF Invoices",
      "Guide Mid-Run",
      "Verified Totals",
      "Copy · Edit · Re-run",
    ],
  },
  {
    id: "agents-hub",
    number: "04",
    name: "Multi-Country Store Check",
    title: "Check UK, German, and Japanese storefronts at the same time.",
    description:
      "See Hollow test a local Ollama model in one click, then open London, Berlin, and Tokyo profiles side by side to check local prices, taxes, and languages in seconds.",
    video: "/manus-storage/hollow-model-hub-demo.mp4",
    captions: "/captions/hollow-model-hub-demo.en.vtt",
    poster: "/manus-storage/hollow-model-hub-demo-poster.webp",
    image: "/manus-storage/hollow-model-hub-demo-poster.webp",
    alt: "Video walkthrough of Hollow checking model connection health and testing UK, German, and Japanese storefronts at once",
    label: "MULTI-PROFILE CHECK · 16S DEMO",
    chips: [
      "1-Click Model Test",
      "3 Profiles at Once",
      "UK · DE · JP Checks",
      "Local Ollama ($0.00)",
    ],
  },
];

const automationSpotlights = [
  {
    id: "profile-agent-sse",
    n: "01",
    icon: Bot,
    eyebrow: "01 · BUILT-IN AGENT",
    title: "Built-In Profile Agent you can watch and guide live",
    text: "Run multi-step tasks inside any browser profile and watch each step happen in real time. Send a quick note mid-run to adjust course, pause to take over the mouse yourself, or copy and re-run finished tasks.",
    chips: [
      "Guide Mid-Run",
      "Pause & Take Over",
      "Loop Protection",
      "Copy · Edit · Re-run",
    ],
    chromeLabel: "HOLLOW · BERLIN RESEARCH · LIVE AGENT",
    image: "/manus-storage/screen-profile-agent.webp",
    width: 2160,
    height: 1350,
    alt: "Hollow on macOS showing the built-in Profile Agent running live with Pause, Take over, and Steer controls",
    caption:
      "Watch every step live, send instructions mid-run, or pause and take over the browser yourself.",
    reversed: false,
  },
  {
    id: "model-hub-health",
    n: "02",
    icon: Activity,
    eyebrow: "02 · GROK BUILD & AI MODELS",
    title: "A four-tier harness, then your own model",
    text: "Hollow tries a recorded playbook first, then Tier 1 Grok Build (Grok 4.6 and Grok 4.5) over the Agent Client Protocol with native xAI sign-in and Seatbelt isolation, then Claude, Codex, or OpenCode, then a model you choose. Connect Ollama, LM Studio, or vLLM on your Mac, or OpenRouter and OpenAI. Test the connection in one click and set a spend limit before a task. If a reply does not match the expected result, Hollow asks once to repair it, then stops.",
    chips: [
      "Tier 1 Grok Build · Grok 4.6",
      "Playbook · Claude · Codex · OpenCode",
      "Ollama · OpenRouter · OpenAI",
      "One Repair Turn · Spend Caps",
    ],
    chromeLabel: "HOLLOW · GROK BUILD, AI MODELS & SPEND LIMITS",
    image: "/manus-storage/screen-model-hub.webp",
    width: 2360,
    height: 1656,
    alt: "Hollow on macOS showing local Ollama, OpenRouter, and OpenAI model settings with a 42 ms connection check",
    caption:
      "Use local models on your Mac or cloud APIs, test reachability in one click, and cap spend per task.",
    reversed: true,
  },
  {
    id: "autofill-vault-wallet",
    n: "03",
    icon: CreditCard,
    eyebrow: "03 · ENCRYPTED AUTOFILL WALLET",
    title: "Saved cards and addresses, filled only when you say yes",
    text: "Keep payment cards and address presets encrypted on your Mac with XChaCha20-Poly1305. AI agents only ever see a card's nickname and last four digits. Every fill asks for your approval. Hollow also refuses a fill when the card is on cooldown, the charge pattern is too fast, or the billing country does not match the profile, and it never presses Pay.",
    chips: [
      "Cards Show Last 4 Only",
      "Saved Address Presets",
      "Approve Every Fill",
      "Never Auto-Submits Payment",
    ],
    chromeLabel: "HOLLOW · SETTINGS · AUTOFILL WALLET",
    image: "/manus-storage/screen-autofill-vault.webp",
    width: 2280,
    height: 1760,
    alt: "Hollow on macOS showing the encrypted Autofill Wallet with per-fill card approval and saved addresses",
    caption:
      "Approve every card or address fill on your Mac. Hollow fills the fields and leaves the final Pay button to you.",
    reversed: false,
  },
];

const automationLayers = [
  {
    n: "01",
    icon: Bot,
    title: "Built-In Profile Agent",
    text: "Give plain-English instructions inside any profile, watch every step live, pause to step in yourself, or re-run finished tasks.",
  },
  {
    n: "02",
    icon: Activity,
    title: "Four-tier agent harness",
    text: "Replay a saved playbook with no model call, run Tier 1 Grok Build (Grok 4.6 / 4.5) in a Seatbelt-fenced workspace, fall back to Claude, Codex, or OpenCode over ACP, or use your own OpenAI-compatible model. One repair turn, then Hollow stops.",
  },
  {
    n: "03",
    icon: Workflow,
    title: "76 Native MCP Tools",
    text: "Connect Claude Desktop, Cursor, or Codex in one click to manage profiles, proxies, cookies, health checks, and browser tabs.",
  },
  {
    n: "04",
    icon: Radio,
    title: "Browser Sessions & Network View",
    text: "Control tabs step by step (click, type, select, upload, screenshot) and inspect JSON/HTTP responses with auth headers automatically hidden.",
  },
  {
    n: "05",
    icon: Layers3,
    title: "Saved Workflows & Batch Runs",
    text: "Record browser steps once to replay later. Split one job across profiles, substitute a shard value per profile, get a webhook when the task finishes, and collect files in that profile's download folder with a checksum.",
  },
  {
    n: "06",
    icon: TerminalSquare,
    title: "Local REST API & Web Panel",
    text: "Script everything over http://127.0.0.1:8787 with profile-scoped tokens, encrypted passwords, and a built-in localhost control panel.",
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
    summary:
      "Give every account its own separate browser, folders, and backups.",
    relatedSpecIndices: [8],
    items: [
      {
        icon: Layers3,
        title: "Separate profiles.",
        text: "Each profile gets its own browser folder, cookies, colour tag, folders, and window size—easy to switch from the sidebar or ⌘K.",
      },
      {
        icon: Archive,
        title: "Portable backups.",
        text: "Export any closed profile to a single file, check what's inside, and move it cleanly to another Mac.",
      },
    ],
  },
  {
    n: "02",
    icon: Cpu,
    title: "Browser signals",
    summary:
      "Start from realistic device setups and keep every browser detail consistent.",
    relatedSpecIndices: [0, 1, 2, 3],
    items: [
      {
        icon: Cpu,
        title: "48 Chrome 146 presets.",
        text: "Ready-made Mac, Windows, Android, and Linux device templates, plus manual controls for WebGL, CPU, memory, and screen size.",
      },
      {
        icon: Fingerprint,
        title: "Hollow Engine & signals.",
        text: "Matching headers, fonts, keyboard layout, and repeatable noise—plus an optional Chromium 146 build.",
      },
    ],
  },
  {
    n: "03",
    icon: Cable,
    title: "Network & location",
    summary:
      "Give each profile its own proxy and match its timezone and language.",
    relatedSpecIndices: [4, 5],
    items: [
      {
        icon: Cable,
        title: "Proxy route locks.",
        text: "Block traffic if a profile's proxy is offline, check the exit IP on launch, and prevent WebRTC IP leaks.",
      },
      {
        icon: Globe2,
        title: "Locations & timezones.",
        text: "Save timezone, language, and GPS presets—or let Hollow match them automatically to your proxy's country.",
      },
    ],
  },
  {
    n: "04",
    icon: Cookie,
    title: "Cookies & checks",
    summary: "Manage saved logins and check your setup before opening a site.",
    relatedSpecIndices: [6, 7],
    items: [
      {
        icon: Cookie,
        title: "Cookie manager.",
        text: "Search and clean up cookies in a running browser, or import Netscape and JSON cookie files while a profile is closed.",
      },
      {
        icon: ScanSearch,
        title: "Health checks & cleanup.",
        text: "Spot setup mistakes with one-click Auto-fix, catch shared IPs across profiles, and clear old bot-check cookies without losing logins.",
      },
    ],
  },
  {
    n: "05",
    icon: Activity,
    title: "Agents & secrets",
    summary:
      "Let AI assistants help inside a profile without ever seeing your passwords.",
    relatedSpecIndices: [9],
    items: [
      {
        icon: Activity,
        title: "Guided agent & limits.",
        text: "Pause or take over anytime, approve sensitive actions before they happen, and cap tokens or spend per task.",
      },
      {
        icon: KeyRound,
        title: "Encrypted Vault & Wallet.",
        text: "Saved logins, 2FA codes, and cards stay encrypted on your Mac and fill directly into matching sites—never sent to AI models.",
      },
    ],
  },
  {
    n: "06",
    icon: Radio,
    title: "Automation",
    summary:
      "Connect your favourite coding tools or replay workflows across profiles.",
    relatedSpecIndices: [9],
    items: [
      {
        icon: Radio,
        title: "Sessions & Workflows.",
        text: "Drive tabs step by step, record reusable workflows, and inspect filtered network responses.",
      },
      {
        icon: TerminalSquare,
        title: "76 MCP tools & Batches.",
        text: "Connect Claude Desktop, Cursor, or Codex over MCP. Split one job across profiles with a shard value, a completion webhook, and checksummed downloads, or call the local API.",
      },
    ],
  },
];

const faqs = [
  {
    q: "Which Macs are supported?",
    a: "Hollow runs on Macs with Apple silicon (M1, M2, M3, M4, or newer) running macOS 14 or later. Intel Macs aren't supported. A Windows client is in developer preview (built from source), and an iOS companion app is in preview.",
  },
  {
    q: "What stays on my Mac vs. what goes online?",
    a: "Your profiles, browser folders, cookies, saved passwords, cards, and local API (127.0.0.1:8787) stay on your Mac. The app only connects out for websites you open, proxies you attach, license/trial checks, Stripe billing, and any cloud AI provider you choose to set up.",
  },
  {
    q: "Which AI models can I use?",
    a: "Hollow runs a four-tier harness: a recorded playbook (0 tokens), then native Tier 1 Grok Build (Grok 4.6 and Grok 4.5 via xAI OAuth sign-in or API key, with optional grok_strict profile pinning), then Claude, Codex, or OpenCode over the Agent Client Protocol, then any OpenAI-compatible model. Local options are Ollama, LM Studio, and vLLM. Cloud options are OpenRouter and OpenAI, with encrypted keys and optional spend limits.",
  },
  {
    q: "How does the Grok Build integration work?",
    a: "Hollow bundles or installs a pinned grok-build binary (verified by SHA-256 and an ACP v1 canary handshake, rejecting script shims) and spawns grok agent stdio inside a macOS Seatbelt sandbox (hollow-grok.sb). Each profile gets an isolated grok_workspace/ with persistent GROK.md site notes, read-only SKILL.md playbooks, host shell/write/search tools disabled in requirements.toml, Plan Mode step approval, and a 14-tool lease-fenced hollow-mcp --mode=worker server.",
  },
  {
    q: "How do billing, Access Keys, and cancellation work?",
    a: "Start with a 7-day trial, no card required. After that, Hollow is US$9.99 a month through Stripe Checkout (plus any local tax calculated at checkout), with unlimited profiles. You get your Access Key right after payment, and you can view invoices or cancel anytime in the Stripe Billing Portal.",
  },
  {
    q: "Can I import cookies or move profiles to another Mac?",
    a: "Yes. You can import Netscape or JSON cookie files into open or closed profiles, and export any closed profile as a backup file to move it to another Mac.",
  },
  {
    q: "Does Hollow promise I will not be detected?",
    a: "No. Hollow keeps profiles separate and shows a 53-check coherence audit so you can see mismatches before you open a site. It does not guarantee anonymity, and it does not promise that another website will fail to link accounts. The Mac page states that limit in full.",
  },
  {
    q: "Is there a Windows or iPhone app?",
    a: "Both are previews. The Windows client (WPF, Windows 10/11) drives the same local service and is built from source; there is no Windows download or sale yet. The iOS companion pairs with your Mac or a headless node by QR code and connects over an HTTPS tunnel with a scoped token, so you can watch agent runs and approve actions. It is not on the App Store or TestFlight.",
  },
  {
    q: "Are the screenshots on this site from the real app?",
    a: "Yes. Every screenshot and video is recorded from the Hollow Mac app using sample data, so no real accounts or passwords are shown.",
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
          <a href="#grok-build">Grok Build</a>
          <Link href="/automation">Automation</Link>
          <Link href="/integrations">Integrations</Link>
          <Link href="/self-host">Self-host</Link>
          <Link href="/pricing">Pricing</Link>
          <Link href="/download">Download</Link>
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
          <a href="#grok-build">Grok Build</a>
          <a
            href="#profile-settings"
            onClick={() => onSelectTourMode("settings")}
          >
            Profile settings
          </a>
          <a href="#automation" onClick={() => onSelectStudioTab("demos")}>
            Live demos
          </a>
          <a href="#capabilities">Specs</a>
          <Link href="/automation">Automation</Link>
          <Link href="/integrations">Integrations</Link>
          <Link href="/self-host">Self-host</Link>
          <Link href="/pricing">Pricing</Link>
          <Link href="/download">Download</Link>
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
              Separate profiles.
              <br />
              <span>Checked before you browse.</span>
            </h2>
          </div>
          <p>
            Organise your browser profiles, attach a proxy to each one, pick a
            Chrome 146 device preset or the Hollow Engine build, and run a quick
            health check before you open a site.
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
                  macOS app screenshot using sample data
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
              {isControls ? "WHAT YOU CONTROL" : "TECHNICAL DETAILS"}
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
                  How each profile
                  <br />
                  <span>works under the hood.</span>
                </>
              )}
            </h2>
          </div>
          <p>
            {isControls
              ? "Start with a clear overview of what you can set per profile, or switch tabs to see the technical details."
              : "A closer look at how Hollow handles device presets, proxies, cookies, and safety limits."}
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
            <Sparkles size={16} /> Built to help you check your setup—not a
            promise of anonymity or undetectable browsing.
          </span>
          <span>MADE FOR EVERYDAY USE</span>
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
            Let AI work inside the exact same browser profiles you use by
            hand—with native Tier 1 Grok Build (Grok 4.6 &amp; 4.5) in a
            Seatbelt-fenced workspace, or from Claude, Cursor, and Codex over
            MCP.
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
                <span className="info-mode-count">
                  {PRODUCT_FACTS.mcpTools}
                </span>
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
                  macOS app screenshot using sample data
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
                  Inspect MCP &amp; API ({PRODUCT_FACTS.mcpTools})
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
                  <span className="eyebrow-dot" /> MCP &amp; LOCAL API SETUP
                </span>
                <h3>Connect Claude Desktop, Cursor, or Codex in seconds.</h3>
                <p>
                  Add <code>hollow-mcp</code> to your MCP client for 76 built-in
                  tools, or call <code>http://127.0.0.1:8787</code> directly
                  with per-profile API tokens (<code>hlw_tok_…</code>).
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
            Watch and guide tasks as they run, test local or cloud AI models in
            one click, and fill saved cards or addresses only when you approve
            them.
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
                    macOS app screenshot using sample data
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

const GROK_SEATBELT_SNIPPET = `# profiles/<id>/grok_workspace/.grok/requirements.toml
[permissions]
disallowed_tools = [
  "run_terminal_command", "write", "search_replace", "web_search",
  "scheduler_create", "scheduler_delete", "image_gen", "image_edit"
]

;; profiles/<id>/grok_workspace/hollow-grok.sb (macOS Seatbelt v1)
(version 1)
(allow default)
(deny file-read* file-write*
  (literal "<data>/api.token")   (literal "<data>/hollow.db")
  (literal "<data>/master.key")  (subpath "<data>/grok-auth")
  (subpath "~/.ssh")             (subpath "~/Library/Keychains")
  (subpath "<data>/profiles"))   ;; blocks sibling browser profiles
(allow file-read* file-write*
  (subpath "<data>/profiles/<id>/grok_workspace"))`;

const GROK_MEMORY_SNIPPET = `# profiles/berlin-ops/grok_workspace/GROK.md (persistent, profile-local)
- Seller portal defaults to EUR net; switch VAT toggle before CSV export.
- Cookie banner dismisses via role=button "Nur essenzielle".
- Never touch sibling storefront tabs; invoice table paginates at /api/v2/invoices.

# profiles/berlin-ops/grok_workspace/skills/vat-export-9f31a2c0/SKILL.md
---
name: Monthly VAT Export
description: Read-only (chmod 0444) compiled Hollow browser playbook
---
> Submit broken-selector fixes via propose_playbook_heal (never self-edit SKILL.md).`;

const GROK_WORKER_TOOLS = [
  "open_session",
  "get_session",
  "session_observe",
  "session_act",
  "session_tabs",
  "session_watch_network",
  "session_read_network",
  "session_downloads",
  "list_vault_secrets",
  "request_autofill",
  "replay_trace",
  "propose_playbook_heal",
  "profile_coherence_audit",
  "request_human",
] as const;

const GROK_PLAN_STEPS = [
  {
    step: "01",
    title:
      "Run profile_coherence_audit (verify proxy exit IP & G8–G10 card gates)",
    badge: "COHERENCE PASS",
    tone: "live",
  },
  {
    step: "02",
    title:
      "Sign into merchant portal via {{secret:berlin_ops.login}} (plaintext hidden)",
    badge: "OPAQUE HANDLE",
    tone: "accent",
  },
  {
    step: "03",
    title:
      "Request card autofill @vault:card:ops-visa (shows nickname + •••• 4821 only)",
    badge: "MAC / IOS GATE",
    tone: "accent",
  },
  {
    step: "04",
    title:
      "Pause before final Pay / Submit Order button and hand control to operator",
    badge: "NEVER CLICKS PAY",
    tone: "live",
  },
] as const;

function GrokBuildSection() {
  const [activeTab, setActiveTab] = useState(0);
  const tabRefs = useRef<(HTMLButtonElement | null)[]>([]);

  const tabs = [
    {
      id: "signin",
      num: "01",
      label: "Native Grok 4.6 & xAI Sign-In",
      meta: "Tier 1 ACP · 4-Tier Cascade",
    },
    {
      id: "seatbelt",
      num: "02",
      label: "Seatbelt & 14-Tool Fence",
      meta: "hollow-grok.sb · requirements.toml",
    },
    {
      id: "memory",
      num: "03",
      label: "GROK.md Memory & SKILL.md",
      meta: "Persistent Notes · 0444 Skills",
    },
    {
      id: "gates",
      num: "04",
      label: "Plan Review & Vault Gates",
      meta: "Plan Mode · Wallet Last-4",
    },
  ] as const;

  const handleTabKeyDown = (
    e: React.KeyboardEvent<HTMLButtonElement>,
    idx: number
  ) => {
    let next = idx;
    if (e.key === "ArrowRight" || e.key === "ArrowDown") {
      e.preventDefault();
      next = (idx + 1) % tabs.length;
    } else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
      e.preventDefault();
      next = (idx - 1 + tabs.length) % tabs.length;
    } else if (e.key === "Home") {
      e.preventDefault();
      next = 0;
    } else if (e.key === "End") {
      e.preventDefault();
      next = tabs.length - 1;
    } else {
      return;
    }
    setActiveTab(next);
    tabRefs.current[next]?.focus();
  };

  return (
    <section
      className="grok-section"
      id="grok-build"
      aria-labelledby="grok-build-heading"
    >
      <div className="section-wrap">
        <div className="section-heading compact-heading grok-heading">
          <div>
            <span className="eyebrow">
              <span className="eyebrow-dot" /> NATIVE GROK BUILD INTEGRATION
            </span>
            <h2 id="grok-build-heading">
              Built for Grok Build.
              <br />
              <span>Fenced per profile.</span>
            </h2>
          </div>
          <p>
            Hollow treats xAI&apos;s Grok Build (<code>grok agent stdio</code>)
            as its primary Tier 1 agent harness—combining Grok 4.6 and Grok 4.5
            reasoning with per-profile macOS Seatbelt confinement, persistent{" "}
            <code>GROK.md</code> memory, and a 14-tool worker MCP fence.
          </p>
        </div>

        <div
          className="grok-pillars"
          aria-label="Grok Build architectural highlights"
        >
          <div className="grok-pillar">
            <span className="grok-pillar-kicker">TIER 1 ACP HARNESS</span>
            <strong>Verified Mach-O + Canary</strong>
            <span>
              SHA-256 &amp; <code>hollow-harness.json</code> v1 check;{" "}
              <code>#!</code> shims rejected
            </span>
          </div>
          <div className="grok-pillar">
            <span className="grok-pillar-kicker">GROK 4.6 &amp; GROK 4.5</span>
            <strong>Sign in with Grok</strong>
            <span>
              Auto-refreshing xAI OAuth, BYO API key, or{" "}
              <code>grok_strict</code> profile lock
            </span>
          </div>
          <div className="grok-pillar">
            <span className="grok-pillar-kicker">MACOS SEATBELT FENCE</span>
            <strong>
              Isolated <code>grok_workspace/</code>
            </strong>
            <span>
              <code>hollow-grok.sb</code> blocks DB, tokens, Keychain &amp;
              sibling profiles
            </span>
          </div>
          <div className="grok-pillar">
            <span className="grok-pillar-kicker">14-TOOL WORKER MCP</span>
            <strong>
              <code>hollow-mcp --mode=worker</code>
            </strong>
            <span>
              Pinned to 1 profile, 1 session &amp; 1 lease; host shell disabled
            </span>
          </div>
        </div>

        <div
          className="grok-console"
          role="region"
          aria-label="Grok Build Architecture and Workspace Console"
        >
          <div className="grok-console-topbar">
            <div className="info-hub-brand">
              <span className="frame-dots" aria-hidden="true">
                <i />
                <i />
                <i />
              </span>
              <span className="info-hub-crumb">
                HOLLOW / GROK BUILD ARCHITECTURE CONSOLE
              </span>
            </div>
            <span className="grok-live-badge">
              <span className="grok-live-dot" aria-hidden="true" />
              TIER 1 STDIO ACP · SEATBELT ACTIVE
            </span>
          </div>

          <div
            className="grok-tablist"
            role="tablist"
            aria-label="Grok Build integration layers"
          >
            {tabs.map((t, i) => {
              const selected = activeTab === i;
              return (
                <button
                  key={t.id}
                  ref={el => {
                    tabRefs.current[i] = el;
                  }}
                  type="button"
                  role="tab"
                  id={`grok-tab-${t.id}`}
                  aria-selected={selected}
                  aria-controls={`grok-panel-${t.id}`}
                  tabIndex={selected ? 0 : -1}
                  className={selected ? "grok-tab active" : "grok-tab"}
                  onClick={() => setActiveTab(i)}
                  onKeyDown={e => handleTabKeyDown(e, i)}
                >
                  <span className="grok-tab-num">{t.num}</span>
                  <span className="grok-tab-copy">
                    <span className="grok-tab-title">{t.label}</span>
                    <span className="grok-tab-meta">{t.meta}</span>
                  </span>
                </button>
              );
            })}
          </div>

          <div
            id="grok-panel-signin"
            role="tabpanel"
            aria-labelledby="grok-tab-signin"
            hidden={activeTab !== 0}
            className="grok-panel"
          >
            <div className="grok-panel-copy">
              <span className="tiny-label">
                01 · TIER 1 STDIO ACP &amp; XAI SIGN-IN
              </span>
              <h3>
                One-click Grok Build setup, xAI OAuth for Grok 4.6 &amp; 4.5, or
                strict profile pinning.
              </h3>
              <p>
                Install or update a pinned <code>grok-build</code> binary in one
                click from Hollow&apos;s Automation Engine card. Before every
                session, Hollow verifies the compiled Mach-O header (rejecting{" "}
                <code>#!</code> script shims), validates the SHA-256 digest in{" "}
                <code>hollow-harness.json</code>, and runs a cached{" "}
                <code>initialize</code> canary handshake over stdio JSON-RPC.
              </p>
              <p>
                Use <strong>Sign in with Grok</strong> for auto-refreshing xAI
                OAuth credentials covering <strong>Grok 4.6</strong> and{" "}
                <strong>Grok 4.5</strong>—synced ephemerally into the active
                workspace—or supply an encrypted API key. Keep the 4-tier
                fallback armed, or set a profile to <code>grok_strict</code> so
                it never falls through to another provider.
              </p>
              <div className="chip-row compact-chips">
                <span className="spec-chip">Grok 4.6 &amp; Grok 4.5</span>
                <span className="spec-chip">Sign in with Grok (OAuth)</span>
                <span className="spec-chip">SHA-256 + hollow-harness.json</span>
                <span className="spec-chip">grok_strict Profile Pin</span>
              </div>
            </div>

            <div className="grok-panel-inspector">
              <div className="grok-cascade-card">
                <div className="code-panel-bar">
                  <span>HARNESS ROUTING · 4-TIER CASCADE</span>
                  <span>hollow-harness.json · acp_schema: 1</span>
                </div>
                <ol className="grok-cascade-list">
                  <li className="grok-cascade-item">
                    <span className="grok-tier-tag">TIER 0</span>
                    <div>
                      <strong>Recorded Playbook Replay</strong>
                      <p>
                        Deterministic saved trace execution with 0 model tokens
                        and quarantined selector heals.
                      </p>
                    </div>
                  </li>
                  <li className="grok-cascade-item grok-cascade-primary">
                    <span className="grok-tier-tag grok-tier-tag-primary">
                      TIER 1 · PRIMARY
                    </span>
                    <div>
                      <strong>
                        Grok Build (<code>grok agent stdio</code>)
                      </strong>
                      <p>
                        Native Grok 4.6 &amp; Grok 4.5 over ACP, Seatbelt-fenced{" "}
                        <code>grok_workspace/</code>, xAI OAuth or BYO key, plus{" "}
                        <code>grok_strict</code> pinning.
                      </p>
                    </div>
                  </li>
                  <li className="grok-cascade-item">
                    <span className="grok-tier-tag">TIER 2</span>
                    <div>
                      <strong>External ACP CLI</strong>
                      <p>
                        Claude Code, Codex, or OpenCode over the same
                        Seatbelt-confined ACP protocol.
                      </p>
                    </div>
                  </li>
                  <li className="grok-cascade-item">
                    <span className="grok-tier-tag">TIER 3</span>
                    <div>
                      <strong>Built-In BYOM Micro-Loop</strong>
                      <p>
                        Local Ollama, LM Studio, or vLLM on your Mac, or
                        OpenRouter and OpenAI with per-task spend caps.
                      </p>
                    </div>
                  </li>
                </ol>
              </div>
            </div>
          </div>

          <div
            id="grok-panel-seatbelt"
            role="tabpanel"
            aria-labelledby="grok-tab-seatbelt"
            hidden={activeTab !== 1}
            className="grok-panel"
          >
            <div className="grok-panel-copy">
              <span className="tiny-label">
                02 · KERNEL SEATBELT &amp; 14-TOOL WORKER FENCE
              </span>
              <h3>
                Host shell and file writes disabled. Locked to one
                profile&apos;s <code>grok_workspace/</code>.
              </h3>
              <p>
                Every Grok Build process launches through{" "}
                <code>/usr/bin/sandbox-exec -f hollow-grok.sb</code> with{" "}
                <code>$HOME</code> set to{" "}
                <code>profiles/&lt;id&gt;/grok_workspace/</code>. A generated{" "}
                <code>.grok/requirements.toml</code> disables{" "}
                <code>run_terminal_command</code>, <code>write</code>,{" "}
                <code>search_replace</code>, and <code>web_search</code>, while
                macOS Seatbelt blocks <code>api.token</code>,{" "}
                <code>hollow.db</code>, <code>master.key</code>, sibling{" "}
                <code>profiles/*</code>, <code>~/.ssh</code>, and Keychains.
              </p>
              <p>
                Instead of the 76-tool operator MCP server, Grok Build connects
                only to <code>hollow-mcp --mode=worker</code>—14 browser-safe
                tools bound to a single profile ID, session ID, and{" "}
                <code>X-Hollow-Lease-Id</code>.
              </p>
              <div className="chip-row compact-chips">
                <span className="spec-chip">hollow-grok.sb Seatbelt</span>
                <span className="spec-chip">Host Shell Disabled</span>
                <span className="spec-chip">14 Lease-Fenced MCP Tools</span>
                <span className="spec-chip">Zero Keychain / DB Access</span>
              </div>
            </div>

            <div className="grok-panel-inspector">
              <div
                className="code-panel grok-code-panel"
                role="region"
                aria-label="Grok Build Seatbelt and requirements.toml policy"
              >
                <div className="code-panel-bar">
                  <span>requirements.toml + hollow-grok.sb</span>
                  <span>MACOS SEATBELT V1</span>
                </div>
                <pre>
                  <code>{GROK_SEATBELT_SNIPPET}</code>
                </pre>
              </div>
              <div
                className="grok-tool-fence"
                aria-label="14 allowed worker MCP tools"
              >
                <div className="grok-tool-fence-head">
                  <span>
                    <Lock size={13} aria-hidden="true" /> ALLOWED WORKER MCP
                    SURFACE (14 TOOLS)
                  </span>
                  <span>PINNED LEASE</span>
                </div>
                <div className="grok-tool-pills">
                  {GROK_WORKER_TOOLS.map(tool => (
                    <code key={tool}>{tool}</code>
                  ))}
                </div>
              </div>
            </div>
          </div>

          <div
            id="grok-panel-memory"
            role="tabpanel"
            aria-labelledby="grok-tab-memory"
            hidden={activeTab !== 2}
            className="grok-panel"
          >
            <div className="grok-panel-copy">
              <span className="tiny-label">
                03 · PER-PROFILE GROK.MD &amp; EXPORTED SKILL.MD
              </span>
              <h3>
                Persistent site notes per profile and compiled playbooks mounted
                read-only.
              </h3>
              <p>
                Each profile maintains its own isolated{" "}
                <code>grok_workspace/GROK.md</code> (up to 16 KB of site quirks,
                preferred selectors, and account notes) that carries across runs
                and never leaks to other profiles. Hollow also pre-seeds
                perception micro-skills: <code>compact_delta=true</code> DOM
                diffs (saving 60–80% of tokens), <code>include_som=true</code>{" "}
                Set-of-Marks badges on dense visual UIs, and secret-scrubbed
                JSON network capture.
              </p>
              <p>
                Compile any recorded workflow into{" "}
                <code>grok_workspace/skills/&lt;slug&gt;/SKILL.md</code> in one
                click. Hollow mounts <code>SKILL.md</code> read-only (
                <code>0444</code>) so agents cannot rewrite saved procedures—any
                selector repair goes into <code>propose_playbook_heal</code>{" "}
                quarantine for your review.
              </p>
              <div className="chip-row compact-chips">
                <span className="spec-chip">Isolated GROK.md Notes</span>
                <span className="spec-chip">Set-of-Marks Vision</span>
                <span className="spec-chip">Delta DOM Observation</span>
                <span className="spec-chip">Read-Only 0444 SKILL.md</span>
              </div>
            </div>

            <div className="grok-panel-inspector">
              <div
                className="code-panel grok-code-panel"
                role="region"
                aria-label="Per-profile GROK.md memory and read-only SKILL.md export"
              >
                <div className="code-panel-bar">
                  <span>profiles/berlin-ops/grok_workspace/</span>
                  <span>CHMOD 0444 SKILLS</span>
                </div>
                <pre>
                  <code>{GROK_MEMORY_SNIPPET}</code>
                </pre>
              </div>
              <div className="grok-mini-shot">
                <img
                  src="/manus-storage/screen-profile-agent-drawer.webp"
                  alt="Hollow Profile Settings Agent tab showing site notes, saved workflows, and approval rules"
                  width={2160}
                  height={1350}
                  loading="lazy"
                  decoding="async"
                />
                <span>
                  PROFILE SETTINGS → AGENT · EDIT GROK.MD NOTES &amp; EXPORTED
                  WORKFLOWS
                </span>
              </div>
            </div>
          </div>

          <div
            id="grok-panel-gates"
            role="tabpanel"
            aria-labelledby="grok-tab-gates"
            hidden={activeTab !== 3}
            className="grok-panel"
          >
            <div className="grok-panel-copy">
              <span className="tiny-label">
                04 · PLAN MODE REVIEW &amp; ENCRYPTED VAULT GATES
              </span>
              <h3>
                Approve or edit Grok&apos;s plan upfront—and keep cards and
                passwords off the wire.
              </h3>
              <p>
                Turn on <strong>Plan Mode</strong> so Grok Build streams its
                proposed steps over ACP (<code>session/update → plan</code>) and
                waits for you to approve or edit the plan before acting. Send
                live mid-run steering notes over SSE, or let Grok call{" "}
                <code>request_human</code> on CAPTCHAs, 2FA codes, and 3DS
                prompts so you complete verification in the open browser window
                and click Resume.
              </p>
              <p>
                Logins and cards stay sealed on your Mac with
                XChaCha20-Poly1305. Grok sees only opaque{" "}
                <code>{"{{secret:alias.field}}"}</code> handles or a card&apos;s
                nickname and last four digits, checks coherence gates G8–G10
                (geo match, velocity, cooldown), requires Mac or paired iOS
                approval per fill, and never clicks Pay.
              </p>
              <div className="chip-row compact-chips">
                <span className="spec-chip">Plan Mode Step Review</span>
                <span className="spec-chip">Live Mid-Run Steering</span>
                <span className="spec-chip">Cards Expose Last 4 Only</span>
                <span className="spec-chip">Never Clicks Pay</span>
              </div>
            </div>

            <div className="grok-panel-inspector">
              <div className="grok-plan-card">
                <div className="code-panel-bar">
                  <span>ACP PLAN MODE · GROK 4.6 EXECUTION PLAN</span>
                  <span>AWAITING APPROVAL / EDIT</span>
                </div>
                <ol className="grok-plan-list">
                  {GROK_PLAN_STEPS.map(item => (
                    <li key={item.step} className="grok-plan-step">
                      <span className="grok-plan-num">{item.step}</span>
                      <span className="grok-plan-text">{item.title}</span>
                      <span
                        className={
                          item.tone === "live"
                            ? "grok-plan-badge grok-plan-badge-live"
                            : "grok-plan-badge"
                        }
                      >
                        {item.badge}
                      </span>
                    </li>
                  ))}
                </ol>
                <div className="grok-plan-foot">
                  <span>
                    XChaCha20-Poly1305 Vault · Mac &amp; iOS Companion Approval
                  </span>
                  <span>HUMAN FINAL SUBMIT</span>
                </div>
              </div>
            </div>
          </div>

          <div className="grok-console-foot">
            <span>
              GROK BUILD (TIER 1 ACP) · GROK 4.6 &amp; 4.5 · SEATBELT SANDBOX ·
              14 WORKER MCP TOOLS
            </span>
            <div className="grok-console-actions">
              <a href="/automation#grok-build" className="text-link bright">
                Full Grok Build specification <ArrowUpRight size={15} />
              </a>
              <a href="#availability" className="button secondary grok-cta-btn">
                <Download size={14} /> Download for macOS
              </a>
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}

const SURFACES: readonly {
  name: string;
  status: string;
  text: string;
  href: string;
}[] = [
  {
    name: "macOS app",
    status: "Available",
    text: "The native SwiftUI workspace. Apple silicon, macOS 14 or later.",
    href: "/download",
  },
  {
    name: "Agents & Grok Build",
    status: "In the app",
    text: "Tier 1 Grok Build (Grok 4.6/4.5) in a Seatbelt workspace, plus Playbooks, Claude/Codex/OpenCode, and BYO models.",
    href: "/automation",
  },
  {
    name: `MCP · ${PRODUCT_FACTS.mcpTools} tools`,
    status: "In the app",
    text: "hollow-mcp for Claude Desktop, Cursor, and Codex, plus a scoped worker mode.",
    href: "/integrations",
  },
  {
    name: "Local API & CLI",
    status: "In the app",
    text: `Loopback HTTP API on ${PRODUCT_FACTS.loopbackApi}, a control panel, and the hollow CLI.`,
    href: "/integrations",
  },
  {
    name: "Headless node & Docker",
    status: "From source",
    text: "hollow-node with schedules, watchers, an HTTPS tunnel, and companion pairing.",
    href: "/self-host",
  },
  {
    name: "Windows client",
    status: "Developer preview",
    text: "Native WPF for Windows 10/11 over the same API. Built from source.",
    href: "/download",
  },
  {
    name: "iOS companion",
    status: "Preview",
    text: "Pair by QR code, watch runs, and approve actions over an HTTPS tunnel.",
    href: "/download",
  },
];

function Surfaces() {
  return (
    <section
      className="surfaces"
      id="surfaces"
      aria-labelledby="surfaces-title"
    >
      <div className="section-wrap">
        <div className="surfaces-head">
          <span className="eyebrow">
            <span className="eyebrow-dot" /> ONE SERVICE, EVERY SURFACE
          </span>
          <h2 id="surfaces-title">Seven front ends. One local service.</h2>
          <p>
            The app, the CLI, MCP clients, agents, a headless node, and the
            Windows and iOS previews all drive the same service on your machine.
            Each status below is the real release status.
          </p>
        </div>
        <div className="surfaces-grid">
          {SURFACES.map(surface => (
            <Link
              key={surface.name}
              href={surface.href}
              className="surface-card"
            >
              <span className="surface-status">{surface.status}</span>
              <h3>{surface.name}</h3>
              <p>{surface.text}</p>
            </Link>
          ))}
        </div>
      </div>
    </section>
  );
}

function Availability() {
  // Only macOS has a build, so the card shows macOS and notes Windows rather
  // than offering a toggle for a platform with nothing to download.
  const selected = DOWNLOADS.macOS;
  const checkout = useCheckout();

  return (
    <section id="availability" className="availability band-light">
      <div className="section-wrap availability-inner">
        <div className="availability-copy">
          <span className="eyebrow">
            <span className="eyebrow-dot" /> DOWNLOAD &amp; PRICING
          </span>
          <h2>
            Get Hollow for
            <br />
            <span>your Mac.</span>
          </h2>
          <p>
            Everything runs locally on your Mac—no cloud profile limits, no
            per-seat tiers, and no extra charge per profile. Start with a 7-day
            trial, no card. Subscribe when you're ready to get your Access Key
            right away.
          </p>
          <div className="availability-links">
            <Link className="text-link bright" href="/pricing">
              Pricing details <ArrowUpRight size={16} />
            </Link>
            <Link className="text-link bright" href="/download">
              All platforms <ArrowUpRight size={16} />
            </Link>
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
            <span>Trial</span>
            <strong>7 days, no card</strong>
          </div>
          <div className="purchase-line">
            <span>App sign-in</span>
            <strong>Email + Access key</strong>
          </div>
          <button
            type="button"
            className="button primary purchase-download"
            onClick={checkout.start}
            disabled={checkout.busy}
          >
            <span>
              {checkout.busy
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
          {checkout.error ? (
            <p className="purchase-checkout-error" role="alert">
              {checkout.error}
            </p>
          ) : null}
          <p className="purchase-note">
            Checkout powered by Stripe. Applicable tax (including GST) is
            calculated automatically at checkout; cancel anytime.
          </p>
          <details className="gatekeeper-steps" id="open-unsigned">
            <summary>
              How to open Hollow the first time (not yet notarized)
            </summary>
            <ol>
              {GATEKEEPER_STEPS.map(step => (
                <li key={step}>{step}</li>
              ))}
            </ol>
          </details>
          <p className="purchase-unavailable" role="note">
            Windows: developer preview, built from source. iPhone and iPad:
            companion preview that pairs over an HTTPS tunnel, not on the App
            Store or TestFlight. Neither is sold separately.{" "}
            <Link href="/download">Platform details</Link>
          </p>
          {EARLY_ACCESS_FORM_ENABLED ? (
            <EarlyAccessForm source="availability" />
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
        <section className="hero">
          <div className="hero-backdrop" aria-hidden="true">
            <img
              src={hero}
              srcSet={heroSrcSet}
              sizes="100vw"
              alt=""
              width={1920}
              height={1080}
              fetchPriority="high"
              decoding="async"
            />
          </div>
          <div className="hero-inner section-wrap">
            <div className="hero-copy">
              <span className="eyebrow">
                <span className="eyebrow-dot" /> SEPARATE BROWSER PROFILES FOR
                MAC
              </span>
              <h1>
                Separate browser profiles <br />
                <span>you can actually verify.</span>
              </h1>
              <p>
                Each profile gets its own device fingerprint, proxy, cookies,
                and browser window, on your Mac. Run a 53-check coherence audit
                before you open a site, fix drift in one click, and hand the
                profile to a Seatbelt-fenced Grok Build agent when you want to.
              </p>
              <a href="#grok-build" className="hero-grok-pill">
                <span className="hero-grok-pill-dot" aria-hidden="true" />
                <span>
                  Native Grok Build (<code>Grok 4.6</code> / ACP) ·
                  Seatbelt-Fenced Per-Profile Agent · 4-Tier Harness
                </span>
                <ArrowUpRight size={14} aria-hidden="true" />
              </a>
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
              <MacDownloadEmailForm />
              <div className="hero-note">
                <span className="status-dot" /> Apple silicon (M1+) · 7-day
                trial, no card <span className="note-separator" />{" "}
                <a
                  href="#open-unsigned"
                  onClick={() => {
                    const steps = document.getElementById("open-unsigned");
                    if (steps instanceof HTMLDetailsElement) steps.open = true;
                  }}
                >
                  How to open it
                </a>{" "}
                <span className="note-separator" />{" "}
                <Link href="/download">Windows &amp; iOS previews</Link>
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
              <span>48 BLUEPRINTS</span> <i aria-hidden="true" />{" "}
              <span>HOLLOW ENGINE</span> <i aria-hidden="true" />{" "}
              <span>GROK BUILD (TIER 1 ACP)</span> <i aria-hidden="true" />{" "}
              <span>76 MCP TOOLS</span>
            </span>
          </div>
        </div>
        <GrokBuildSection />
        <Surfaces />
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
                  <span className="eyebrow-dot" /> STRAIGHT TALK
                </span>
                <h2>
                  Clear controls. <span>Honest limits.</span>
                </h2>
              </div>
              <p>
                Hollow helps you keep browser profiles separate and check your
                settings before you browse. Changing browser signals does not
                guarantee anonymity or bypass detection on other websites, so
                always test your setup first.
              </p>
              <a
                href="/antidetect-browser-for-mac#limits"
                className="text-link bright"
              >
                Why Hollow does not promise undetectable{" "}
                <ArrowUpRight size={16} />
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
                  <span className="eyebrow-dot" /> COMMON QUESTIONS
                </span>
                <h2>
                  Questions &amp; <span>answers.</span>
                </h2>
              </div>
              <p className="faq-sub">
                Plain answers about Mac support, privacy, AI models, moving
                profiles, and billing.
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
                Separate browser profiles and AI tools, on your own machine.
              </p>
              {EARLY_ACCESS_FORM_ENABLED ? (
                <EarlyAccessForm source="footer" />
              ) : null}
            </div>
            <div className="footer-links">
              <a href="#inside" onClick={() => setTourMode("workspace")}>
                Workspace
              </a>
              <a href="#grok-build">Grok Build</a>
              <a
                href="#profile-settings"
                onClick={() => setTourMode("settings")}
              >
                Profile settings
              </a>
              <a href="#automation" onClick={() => setStudioTab("demos")}>
                Automation
              </a>
              <a href="#availability">Availability</a>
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

export default Home;
