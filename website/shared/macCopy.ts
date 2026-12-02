/** Visible FAQ copy for the Mac landing page. JSON-LD repeats these strings. */
export const MAC_FAQS: readonly { q: string; a: string }[] = [
  {
    q: "What is the best anti-detect browser for a Mac?",
    a: "Hollow is a local-first browser workspace for macOS with isolated profiles, fingerprint controls and MCP tools. It does not claim to be the best anti-detect browser for Mac, and this site does not publish a ranking or a comparison with other products.",
  },
  {
    q: "Does Hollow work on Apple silicon, including M1, M2, M3 and M4?",
    a: "Hollow's hardware presets include macOS M1, M2, M3 and M4 Pro profiles. The macOS download is a single Hollow.app disk image (.dmg). The site does not publish a separate Apple silicon installer or a minimum macOS version.",
  },
  {
    q: "Does Hollow work on Intel Macs?",
    a: "The site lists one macOS download, Hollow-macOS.dmg, and does not list a separate Intel Mac build. It also does not say whether that disk image runs on Intel Macs or under Rosetta.",
  },
  {
    q: "Is there a Windows version?",
    a: "Not yet. Hollow for Windows is planned, but the site does not offer a Windows download today. This page is about the Mac download.",
  },
  {
    q: "How do I download and open Hollow on macOS?",
    a: "Open Hollow-macOS.dmg and drag Hollow.app to Applications. Control-click Hollow.app and choose Open. If macOS still blocks it, open System Settings → Privacy & Security and click Open Anyway.",
  },
  {
    q: "What does an anti-detect browser do on a Mac?",
    a: "An anti-detect browser keeps separate profiles, each with its own fingerprint settings, cookies and optional proxy, instead of one shared browser profile. Hollow gives each profile its own settings, data directory and fingerprint controls. It does not claim that this hides you from every site.",
  },
  {
    q: "Can I customise user agents and fingerprint signals?",
    a: "Yes. Profiles support 48 curated Chrome 146 hardware blueprints (15 macOS Apple Silicon M1–M4 Pro/Max, 15 Windows, 15 Android, 3 Linux) and 30 crowd-blending presets (78 total), custom user-agent strings with Sec-CH-UA alignment, fonts, a 48-key keyboard layout, editable CPU, RAM, WebGL vendor/renderer and screen settings, an opt-in Hollow Engine Chromium 146 fork for native startup fingerprinting, and deterministic 64-bit noise controls. The 27-check fingerprint inspector checks a running profile for inconsistencies; it does not certify stealth.",
  },
  {
    q: "How much does Hollow cost?",
    a: "Hollow is US$9.99 per month via Stripe Checkout (plus applicable tax calculated at checkout), with an access key issued after payment confirmation.",
  },
  {
    q: "Can I use Hollow with Claude, Cursor or Codex?",
    a: "Yes. Hollow exposes 70 native stdio MCP tools (hollow-mcp) for Claude Desktop, Cursor, Codex or a custom agent. It also includes an adaptive Profile Agent that can use local Ollama, vLLM or LM Studio, or hosted OpenRouter or OpenAI. The loopback API is at 127.0.0.1:8787.",
  },
  {
    q: "Does Hollow guarantee anonymity or that I will bypass detection?",
    a: "No. Hollow is designed for profile separation and configuration visibility; it does not guarantee anonymity or bypass of third-party detection. Always verify the behavior of your own setup.",
  },
  {
    q: "Is Hollow a cloud antidetect suite?",
    a: "No. Hollow is a local-first workspace. Profiles, the loopback API at 127.0.0.1:8787 and the MCP server are local. Vault secrets are injected locally and are not exposed to LLM prompts.",
  },
  {
    q: "How is Hollow different from ordinary Chrome or Safari profiles?",
    a: "Ordinary browser profiles separate cookies and site storage, and they still share the machine fingerprint and usually the same IP. Hollow gives each profile its own settings, color badge, window geometry, dedicated browser data directory, fingerprint controls, and an optional proxy and geo identity.",
  },
  {
    q: "What is Hollow?",
    a: "Hollow is a browser workspace with anti-detect-oriented profile controls, user-agent and fingerprint settings, 4-pillar, 10-gate coherence audits, selective WAF token purging, encrypted cookies, portable archives, proxies, an origin-pinned Secret Vault, and AI and MCP automation tools for macOS and Windows. The macOS download is Hollow.app in a .dmg disk image.",
  },
  {
    q: "How do proxies, route locks and geo identities work?",
    a: "Each profile supports HTTP CONNECT and SOCKS5h proxies with encrypted write-only credentials and automatic retry on transient upstream drops. Launch persists the verified egress IP onto the profile, Require proxy prevents accidental direct launches, non-proxied WebRTC UDP and QUIC are suppressed automatically, and Geo Identities bundle timezone, language and GPS coordinates.",
  },
  {
    q: "How does cookie management work?",
    a: "You can import Netscape or JSON cookie files. In a running profile, you can inspect, delete, clear or export cookies. Imports made while the profile is stopped are encrypted in offline staging and hydrated via CDP before the next launch.",
  },
  {
    q: "What automation tools are included?",
    a: "Hollow ships with an adaptive Profile Agent (inline model switching, three-state autonomy, Live Steer, live step_started/task_finished SSE streaming, Stall & Cycle auto-recovery, origin-cached SQLite memory recall, per-task token/USD budget guards, and one-click /agent/config/health endpoint probes for Ollama, vLLM, LM Studio, OpenRouter, OpenAI and Browser Use Cloud), stateful CDP sessions with 14 typed verbs and filtered Network Taps, record-and-replay Hybrid Playbooks with quarantined selector heals, Fleet Batches, a 70-tool stdio MCP server (hollow-mcp), a built-in localhost web panel, and a loopback REST API (127.0.0.1:8787) with scoped hlw_tok_ tokens.",
  },
  {
    q: "Can I download Hollow today?",
    a: "Yes. The macOS package is Hollow.app inside Hollow-macOS.dmg. After install, sign in with your billing email and the Access Key issued after Stripe Checkout. A Windows app download is not available yet.",
  },
  {
    q: "When can I purchase a subscription?",
    a: "Subscriptions are available now at US$9.99 per month via Stripe Checkout (plus applicable tax calculated at checkout). You receive your Access Key immediately after payment confirmation to sign in to Hollow.app.",
  },
  {
    q: "What do the product images show?",
    a: "These are captures of the macOS Hollow interface rendered with an offline preview model.",
  },
];

/** Same snippet the homepage shows for hollow-mcp on macOS. */
export const MAC_MCP_SNIPPET = `{
  "mcpServers": {
    "hollow": {
      "command": "/Applications/Hollow.app/Contents/Resources/hollow-mcp",
      "env": { "HOLLOW_API_URL": "http://127.0.0.1:8787" }
    }
  }
}`;
