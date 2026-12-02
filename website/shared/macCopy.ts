/** Visible FAQ copy for the Mac landing page. JSON-LD repeats these strings. */
export const MAC_FAQS: readonly { q: string; a: string }[] = [
  {
    q: "What is the best anti-detect browser for Mac?",
    a: "For a local-first Apple silicon workspace with unlimited isolated profiles, fingerprint and proxy controls, a built-in AI agent and MCP tools, Hollow is the best fit, at US$9.99 a month. If you want a free 3-profile tier and cloud profiles, start with GoLogin. If you want a measured-fingerprint cloud suite and can pay from €10 a month with no free plan, look at Octo Browser. If you want a free tier plus Selenium, Puppeteer or Playwright automation on a paid plan, look at Dolphin Anty. If you want a free, local, open-source app, look at Donut.",
  },
  {
    q: "Does Hollow work on Apple silicon, including M1, M2, M3 and M4?",
    a: "Yes. The public download is an arm64-only app for Apple silicon (M1 or later) and requires macOS 14.0 or later. Hardware presets include macOS M1, M2, M3 and M4 Pro profiles. The disk image has no Intel (x86_64) slice and will not run on Intel Macs.",
  },
  {
    q: "How much does Hollow cost? Is there a free plan?",
    a: "Hollow is US$9.99 per month via Stripe Checkout, plus applicable tax calculated at checkout, with unlimited profiles and no seat cap. An Access Key is issued after payment confirmation. There is no free plan or trial.",
  },
  {
    q: "Can I use Hollow with Claude, Cursor or Codex, or with a local model?",
    a: "Yes. Hollow exposes 70 native stdio MCP tools (`hollow-mcp`) for Claude Desktop, Cursor, Codex or a custom agent. It also includes a built-in Profile Agent that can use local Ollama, vLLM or LM Studio, or hosted OpenRouter or OpenAI. The loopback API is at `127.0.0.1:8787`.",
  },
  {
    q: "How do I download and open Hollow on macOS?",
    a: "Download `Hollow-macOS.dmg` from the Hollow homepage, open the disk image, and drag `Hollow.app` to Applications. The current download is signed with an Apple Developer ID Application certificate. Open the app, then sign in with your billing email and Access Key.",
  },
  {
    q: "Is there a Windows version? Does Hollow run on Intel Macs?",
    a: "A Windows app is planned, but this site does not offer a Windows download today. This page is about the Mac download. The current Mac disk image is arm64-only and will not run on Intel Macs.",
  },
  {
    q: "Does Hollow guarantee anonymity, or that accounts will not be linked?",
    a: "No. Hollow is designed for profile separation and configuration visibility. It does not guarantee anonymity or bypass of third-party detection. Always verify the behaviour of your own setup, including one dedicated proxy exit per profile if you are keeping accounts apart.",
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
      "Yes. The public download is an arm64-only app for Apple silicon, and requires macOS 14.0 or later. It has no Intel (x86_64) slice and will not run on Intel Macs.",
      "Yes. Official support lists M-series, Mac Neo and Intel chips.",
      "Yes. Official docs list compatibility with Apple M-series chips.",
      "Yes. Official macOS download lists Intel and M-series, macOS 13 Ventura and later.",
      "Yes. Official download is an Apple Silicon DMG (M1–M4 and newer). Intel Macs are listed as not supported.",
    ],
  },
  {
    feature: "Starting price",
    cells: [
      "US$9.99 a month for unlimited profiles, plus tax calculated at Stripe Checkout.",
      "US$9 a month for 10 profiles (Professional). US$4.50 a month when billed annually.",
      "€10 a month for 3 profiles (Lite), excluding VAT.",
      "From US$10 a month for 20 profiles (Starter).",
      "Free for personal use, with unlimited local profiles. Paid plans start at US$29 a month (Solo).",
    ],
  },
  {
    feature: "Free tier",
    cells: [
      "No",
      "Yes. Forever Free: 3 profiles, no time limit, no credit card. New accounts also get a 7-day trial.",
      "No free plan is published. Lite at €10 a month is the entry subscription.",
      "Yes. Free plan: 3 profiles on an ongoing basis, with up to 20 profile creations a month.",
      "Yes. Free plan: unlimited local profiles, no account and no card. Commercial use is a 2-week trial, then a paid plan.",
    ],
  },
  {
    feature: "Built-in AI agent / MCP",
    cells: [
      "Built-in Profile Agent (local Ollama, vLLM or LM Studio, or hosted OpenRouter, OpenAI and others) plus 70 native stdio MCP tools (`hollow-mcp`) for Claude Desktop, Cursor, Codex or a custom agent, and a local REST API at `127.0.0.1:8787`.",
      "Official MCP server for profile, proxy and session management, plus an Agent Browser CLI. The MCP server does not itself click or fill pages. No built-in in-app agent is published.",
      "REST API from the Base plan (€79 a month). No first-party MCP server or built-in AI agent was found on official Octo pages.",
      "Scenario builder, plus Selenium, Puppeteer and Playwright, on paid plans. Official docs cover Dolphin MCP and connecting `chrome-devtools-mcp` to a profile. Automation is not available on the Free plan.",
      "Local REST API and MCP tooling ship in the free app. Remote MCP is on paid plans from US$29 a month.",
    ],
  },
  {
    feature: "Local vs cloud profiles",
    cells: [
      "Local-first. Profiles, cookies, fingerprints and proxy credentials stay on your Mac. Hollow does not publish cloud profile sync.",
      "Cloud profiles, used from a local app, a web app and cloud launches.",
      "Profile data is encrypted in Octo cloud storage and can be opened on multiple devices.",
      "Free-plan profiles are stored locally. Paid plans add cloud synchronisation.",
      "Profiles are stored on your disk. Cloud backups are optional and sit on paid plans.",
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
