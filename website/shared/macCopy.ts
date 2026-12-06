/** Visible FAQ copy for the Mac landing page. JSON-LD repeats these strings. */
export const MAC_FAQS: readonly { q: string; a: string }[] = [
  {
    q: "What is the best anti-detect browser for Mac?",
    a: "If you want an Apple silicon Mac app that keeps profiles on your own disk—with unlimited profiles, device and proxy controls, a built-in AI assistant, and MCP tools for US$9.99 a month—Hollow is the best fit. If you want a free 3-profile plan and cloud profiles, start with GoLogin. If you want a cloud team browser starting at €10 a month with no free plan, look at Octo Browser. If you want a free plan plus Selenium, Puppeteer, or Playwright on paid tiers, look at Dolphin Anty. If you want a free, open-source local browser, look at Donut.",
  },
  {
    q: "Does Hollow work on Apple silicon, including M1, M2, M3 and M4?",
    a: "Yes. Hollow is built for Apple silicon Macs (M1, M2, M3, M4, and newer) running macOS 14.0 or later, and includes Mac M1–M4 Pro device presets. It does not support Intel Macs.",
  },
  {
    q: "How much does Hollow cost? Is there a free plan?",
    a: "Start with a 7-day trial, no card required. Then Hollow is US$9.99 a month through Stripe Checkout (plus any local tax calculated at checkout), with unlimited profiles and no per-seat limits. You get your Access Key right after payment. There is no ongoing free plan.",
  },
  {
    q: "Can I automate Hollow with Claude, Cursor, or an API?",
    a: "Yes. Hollow includes native Tier 1 Grok Build (`grok agent stdio` for Grok 4.6 and Grok 4.5 with 1-click SHA-256 verified install, xAI OAuth sign-in, a Seatbelt-isolated `grok_workspace`, and per-profile `GROK.md` memory) at the front of its four-tier harness: recorded playbook, Grok Build, Claude/Codex/OpenCode over ACP, then a model you choose (Ollama, vLLM, LM Studio, OpenRouter, or OpenAI). For external editors and scripts, Hollow ships 76 MCP tools (`hollow-mcp`) for Claude Desktop, Cursor, or Codex, a 14-tool worker MCP fence, and a local API at `127.0.0.1:8787`.",
  },
  {
    q: "How do I download and open Hollow on macOS?",
    a: "Download `Hollow-macOS.dmg` from the Hollow homepage, open it, and drag `Hollow.app` into Applications. The installer is signed with an Apple Developer ID certificate but is not yet notarized, so the first time, Control-click Hollow.app and choose Open (or use Open Anyway in System Settings → Privacy & Security). Open the app and sign in with your billing email and Access Key.",
  },
  {
    q: "Is there a Windows version? Does Hollow run on Intel Macs?",
    a: "The Windows client (WPF, Windows 10/11) is a developer preview you build from source, so there is no Windows download or sale yet. An iOS companion that pairs over an HTTPS tunnel is also in preview and is not on the App Store or TestFlight. The current Mac app is Apple silicon only and will not run on Intel Macs.",
  },
  {
    q: "Does Hollow guarantee anonymity, or that accounts will not be linked?",
    a: "No. Hollow is built to keep profiles separate and make your settings easy to check. It does not guarantee anonymity or bypass of third-party detection. Always test your own setup—including using a dedicated proxy per profile when keeping accounts apart.",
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

export const MAC_COMPARE_COLUMNS = [
  "Hollow",
  "GoLogin",
  "Octo Browser",
  "Dolphin Anty",
  "Donut",
] as const;

export const MAC_COMPARE_ROWS: readonly {
  feature: string;
  cells: readonly [string, string, string, string, string];
}[] = [
  {
    feature: "Native Apple silicon",
    cells: [
      "Yes. Built for Apple silicon Macs on macOS 14.0 or later. Does not run on Intel Macs.",
      "Yes. Official docs list M-series, Mac Neo, and Intel Macs.",
      "Yes. Official docs list Apple M-series chip support.",
      "Yes. Official macOS download supports Intel and M-series on macOS 13 Ventura and newer.",
      "Yes. Official download is an Apple silicon DMG (M1–M4 and newer); Intel Macs are not supported.",
    ],
  },
  {
    feature: "Starting price",
    cells: [
      "US$9.99 a month for unlimited profiles, plus any local tax at Stripe Checkout.",
      "US$9 a month for 10 profiles (Professional), or US$4.50 a month billed yearly.",
      "€10 a month for 3 profiles (Lite), before VAT.",
      "From US$10 a month for 20 profiles (Starter).",
      "Free for personal use with unlimited local profiles. Paid plans start at US$29 a month (Solo).",
    ],
  },
  {
    feature: "Free tier",
    cells: [
      "No free plan. 7-day trial with no card, then US$9.99 a month.",
      "Yes. Free forever for 3 profiles with no card required, plus a 7-day trial.",
      "No free plan listed. Paid plans start at €10 a month (Lite).",
      "Yes. Free for 3 saved profiles, with up to 20 new profiles created per month.",
      "Yes. Free for personal use with no account or card; commercial use starts with a 2-week trial.",
    ],
  },
  {
    feature: "Built-in AI agent / MCP",
    cells: [
      "Native Tier 1 Grok Build (`Grok 4.6 / 4.5` over ACP with 1-click install, xAI OAuth sign-in, Seatbelt-isolated `grok_workspace`, `GROK.md` memory & 14-tool worker fence) inside a four-tier harness (recorded playbook, Grok Build, Claude/Codex/OpenCode over ACP, then Ollama, vLLM, LM Studio, OpenRouter, or OpenAI), plus 76 MCP tools (`hollow-mcp`) and a local API at `127.0.0.1:8787`.",
      "Official MCP server for managing profiles, proxies, and sessions, plus an Agent Browser CLI. No built-in in-app agent is listed.",
      "REST API from the Base plan (€79 a month). No official MCP server or built-in AI agent was listed.",
      "Scenario builder plus Selenium, Puppeteer, and Playwright on paid plans, with docs for Dolphin MCP and `chrome-devtools-mcp`. Not included on the Free plan.",
      "Local REST API and MCP tools in the free app; remote MCP on paid plans from US$29 a month.",
    ],
  },
  {
    feature: "Local vs cloud profiles",
    cells: [
      "Stored on your Mac. Profiles, cookies, device settings, and proxy passwords stay on your disk rather than syncing to a cloud server.",
      "Cloud profiles that you can open from the desktop app, web app, or cloud browser.",
      "Encrypted in Octo's cloud storage so you can open profiles on multiple computers.",
      "Free-plan profiles stay on your computer; paid plans add cloud sync.",
      "Stored on your disk, with optional cloud backups on paid plans.",
    ],
  },
];

export const MAC_SOURCE_GROUPS: readonly {
  name: string;
  href: string;
  links: readonly { label: string; href: string }[];
}[] = [
  {
    name: "GoLogin",
    href: "https://gologin.com/pricing/",
    links: [
      { label: "Pricing", href: "https://gologin.com/pricing/" },
      {
        label: "Pricing help",
        href: "https://support.gologin.com/en/articles/14617029-pricing",
      },
      {
        label: "Supported platforms",
        href: "https://support.gologin.com/en/articles/3452486-supported-platforms-installation",
      },
      {
        label: "MCP server",
        href: "https://gologin.com/docs/api-reference/ai-integrations/mcp-server",
      },
      { label: "AI overview", href: "https://gologin.com/docs/ai/overview" },
    ],
  },
  {
    name: "Octo Browser",
    href: "https://octobrowser.net/pricing/",
    links: [
      { label: "Pricing", href: "https://octobrowser.net/pricing/" },
      {
        label: "System requirements",
        href: "https://docs.octobrowser.net/en/start/system-requirements/",
      },
      {
        label: "Install FAQ",
        href: "https://docs.octobrowser.net/en/faq/faq-install-setup/",
      },
    ],
  },
  {
    name: "Dolphin Anty",
    href: "https://dolphin-anty.com/download/macos/",
    links: [
      {
        label: "Plans",
        href: "https://docs.dolphin-anty.com/en/personal-cabinet/plans-in-dolphin-anty",
      },
      {
        label: "Free plan updates",
        href: "https://dolphin-anty.com/blog/en/free-plan-updates/",
      },
      {
        label: "macOS download",
        href: "https://dolphin-anty.com/download/macos/",
      },
      {
        label: "Quick start",
        href: "https://docs.dolphin-anty.com/en/getting-started/quick-start-in-dolphin-anty",
      },
      {
        label: "MCP docs",
        href: "https://docs.dolphin-anty.com/en/api/connecting-chrome-devtools-mcp-to-dolphin-anty",
      },
    ],
  },
  {
    name: "Donut",
    href: "https://donutbrowser.com/",
    links: [
      { label: "Homepage", href: "https://donutbrowser.com/" },
      { label: "Pricing", href: "https://donutbrowser.com/pricing/" },
      {
        label: "Open-source overview",
        href: "https://donutbrowser.com/open-source-antidetect-browser/",
      },
      { label: "Install docs", href: "https://donutbrowser.com/docs/install/" },
      { label: "About", href: "https://donutbrowser.com/about/" },
    ],
  },
];
