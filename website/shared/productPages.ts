import { GITHUB_REPO_URL, PRODUCT_FACTS } from "./productFacts";

const F = PRODUCT_FACTS;

export type ProductPageKind =
  | "automation"
  | "integrations"
  | "self-host"
  | "download"
  | "pricing";

export interface ProductSection {
  id: string;
  heading: string;
  paragraphs?: string[];
  bullets?: string[];
  steps?: string[];
  code?: { label: string; text: string };
  table?: { caption: string; columns: string[]; rows: string[][] };
}

export interface ProductPageCopy {
  kind: ProductPageKind;
  path: `/${ProductPageKind}`;
  navLabel: string;
  eyebrow: string;
  title: string;
  description: string;
  h1: string;
  lead: string[];
  /** Which purchase actions the page shows under the lead. */
  actions: "download" | "download-and-subscribe";
  sections: ProductSection[];
}

export const MCP_CONFIG_SNIPPET = `{
  "mcpServers": {
    "hollow": {
      "command": "/Applications/Hollow.app/Contents/Resources/hollow-mcp",
      "env": { "HOLLOW_API_URL": "http://${F.loopbackApi}" }
    }
  }
}`;

export const DOCKER_SNIPPET = `git clone ${GITHUB_REPO_URL}.git && cd hollow
docker build -t hollow-node:latest .
docker compose up -d
docker exec -it hollow-node hollow-node pair --name "My iPhone" --scopes full`;

export const AUTOMATION_PAGE: ProductPageCopy = {
  kind: "automation",
  path: "/automation",
  navLabel: "Automation",
  eyebrow: "AGENTS & AUTOMATION",
  title: "Browser agents you can steer and audit — Hollow",
  description:
    "Run AI browser tasks in isolated Hollow profiles: a four-tier harness, live steering, team runs, fleet batches, playbooks, schedules, and approval gates.",
  h1: "Agents you can steer, pause, and audit.",
  lead: [
    "Hollow runs browser tasks inside the same isolated profiles you use by hand. Every step is recorded with the model's decision and its result, and you can step in at any point.",
    "Tasks start only from the app, the authenticated local API, or MCP. Web pages you visit can't start a task or read its prompt.",
  ],
  actions: "download",
  sections: [
    {
      id: "harness",
      heading: "A four-tier harness",
      paragraphs: [
        "Each task goes to the cheapest tier that can do it, and drops to the next one only if that tier can't.",
      ],
      steps: [
        "Recorded playbook: replay a saved trace with no model call.",
        "Grok over the Agent Client Protocol (ACP), signed in from the app.",
        "Claude, Codex, or OpenCode over ACP.",
        "Your own OpenAI-compatible model: Ollama, LM Studio, or vLLM on your machine, or OpenRouter and OpenAI.",
      ],
      bullets: [
        "If a reply doesn't match the expected result, Hollow asks once for a repair, then stops instead of guessing.",
        "Set a token or dollar limit before a task starts. Loop protection stops an agent that keeps repeating itself.",
      ],
    },
    {
      id: "steering",
      heading: "Steer a live run",
      bullets: [
        "Send a message or a nudge mid-run, extend the step budget, or change max steps.",
        "Pause and resume, take over the browser and hand it back, or let the agent yield, skip, or continue.",
        "Approve a gated step yourself, or turn on auto-approve for a run you trust.",
        "Steps stream live over SSE. The full prompt is readable, and artifacts download from the task.",
        "Runs keep going when you close the agent view. They stop when you cancel them or quit the app.",
      ],
    },
    {
      id: "scale",
      heading: "Team runs, batches, playbooks, and schedules",
      bullets: [
        "Multi-agent team runs, coordinated by the harness, with steering on every member.",
        "Fleet batches run one task across many profiles, with sharded inputs (`{{shard.<key>}}`) per profile.",
        "Record a task once, or compile a finished task into a playbook. Suggested selector fixes wait for your review before they're kept.",
        "Schedules and budgets under `/agent/*`. On a headless node, the schedule ticker and watchers keep running.",
        "Completion webhooks post the final task JSON to your URL.",
        "Downloads land in an isolated folder, listed with sizes and SHA-256 checksums.",
      ],
    },
    {
      id: "gates",
      heading: "Approval and payment gates",
      bullets: [
        "Cards and addresses stay encrypted on your machine (XChaCha20-Poly1305). Agents only see a card's nickname and last four digits.",
        "Every card or address fill needs your approval.",
        "Hollow refuses a fill when the card is on cooldown, attempts are too fast, or the billing country doesn't match the profile.",
        "Hollow never presses Pay. You submit the payment yourself.",
        "Saved logins and 2FA secrets fill into matching sites and are never sent to a model.",
      ],
    },
  ],
};

export const INTEGRATIONS_PAGE: ProductPageCopy = {
  kind: "integrations",
  path: "/integrations",
  navLabel: "Integrations",
  eyebrow: "MCP, API & MODELS",
  title: `Hollow integrations: ${F.mcpTools} MCP tools, API, CLI, models`,
  description: `Connect Claude Desktop, Cursor, or Codex with ${F.mcpTools} MCP tools, script the local API or hollow CLI, and bring Grok, Claude, Codex, OpenCode, or your own model.`,
  h1: "One local service. Every tool you already use.",
  lead: [
    "The Mac app, the Windows preview, the iOS companion, the CLI, the MCP server, and the control panel all drive the same local service. Anything you can do in the app, you can do from a script or an agent.",
  ],
  actions: "download",
  sections: [
    {
      id: "mcp",
      heading: `${F.mcpTools} MCP tools`,
      paragraphs: [
        `\`hollow-mcp\` exposes ${F.mcpTools} tools over stdio: profiles, proxies, geo identities, cookies and archives, launch and fingerprint checks, coherence audits and fixes, sessions (observe, act, tabs, network, downloads), playbooks, fleet batches, tasks, vault handles, and the card ledger.`,
        "The app can add Hollow to Claude Desktop, Cursor, or Codex for you, or you can paste this config into any MCP client:",
      ],
      code: { label: "mcp_config.json", text: MCP_CONFIG_SNIPPET },
      bullets: [
        `Unattended workers get a restricted ${F.mcpWorkerTools}-tool view (\`hollow-mcp --mode=worker\`), scoped to one profile, session, and lease.`,
        "The live tool list is at `GET /mcp/tools`.",
      ],
    },
    {
      id: "api",
      heading: "Local HTTP API, control panel, and CLI",
      bullets: [
        `HTTP API on \`${F.loopbackApi}\`, loopback only, with a bearer token.`,
        "Scoped `hlw_tok_` tokens for companions and scripts. The root token never leaves the machine.",
        "Route families for profiles, cookies, identities, archives, tasks, harnesses, batches, vault, companion pairing, and tunnels.",
        "A built-in HTML control panel on the same port.",
        "`hollow`, a thin CLI over the same API.",
      ],
    },
    {
      id: "models",
      heading: "Agents and models",
      table: {
        caption: "Which agents and model providers Hollow can use",
        columns: ["Integration", "How it connects"],
        rows: [
          ["Grok", "Agent Client Protocol; sign in from the app"],
          [
            "Claude, Codex, OpenCode",
            "Agent Client Protocol; installed from the app",
          ],
          [
            "Ollama, LM Studio, vLLM",
            "OpenAI-compatible endpoint on your machine",
          ],
          [
            "OpenRouter, OpenAI",
            "OpenAI-compatible endpoint with an encrypted API key",
          ],
          ["Browser Use Cloud", "Configured from the Agents hub"],
        ],
      },
    },
    {
      id: "network",
      heading: "Proxies, tunnels, and cookies",
      bullets: [
        "HTTP and SOCKS5 proxies per profile, with exit-IP checks, route locks, and WebRTC leak blocking.",
        "HTTPS tunnel for the iOS companion: Cloudflare Quick or Named Tunnel, Tailscale Serve or Funnel, or your own reverse proxy.",
        "Cookie import and export in Netscape and JSON formats.",
      ],
    },
  ],
};

export const SELF_HOST_PAGE: ProductPageCopy = {
  kind: "self-host",
  path: "/self-host",
  navLabel: "Self-host",
  eyebrow: "HEADLESS NODE & DOCKER",
  title: "Run Hollow headless with hollow-node and Docker",
  description:
    "hollow-node runs Hollow headless on a Mac mini, Linux box, NAS, or VPS with schedules, watchers, an HTTPS tunnel, and iOS pairing. Build the Docker image.",
  h1: "An always-on Hollow node.",
  lead: [
    "`hollow-node` runs the same service as the desktop app (local API, control panel, and MCP) with no window, plus the extras an always-on machine needs.",
    "There is no published image yet. You build the node or the Docker image from the public repository.",
  ],
  actions: "download",
  sections: [
    {
      id: "node",
      heading: "What the node adds",
      bullets: [
        "The schedule ticker and proactive watchers.",
        "An Xvfb supervisor on Linux (`--display auto`).",
        "The HTTPS tunnel for the iOS companion.",
        "The encrypted-mailbox worker.",
      ],
    },
    {
      id: "commands",
      heading: "Four commands",
      table: {
        caption: "hollow-node subcommands",
        columns: ["Command", "What it does"],
        rows: [
          ["`hollow-node run`", "Start the node (the default)."],
          [
            "`hollow-node pair`",
            "Create a scoped `hlw_tok_` token and print a QR code and `hollow://pair` link for the iOS companion.",
          ],
          [
            "`hollow-node status`",
            "Health, tunnel URL, mailbox, browser, and display. `--quiet` exits 0 or 1 for health checks.",
          ],
          [
            "`hollow-node doctor`",
            "Preflight checks for the data folder, master key, and browser.",
          ],
        ],
      },
    },
    {
      id: "docker",
      heading: "Docker",
      paragraphs: [
        "The repository's Dockerfile builds `hollow-node` and `hollow-mcp` in two stages. `docker-compose.yml` runs it with a restart policy and a health check.",
      ],
      code: { label: "Build, start, and pair", text: DOCKER_SNIPPET },
    },
    {
      id: "security",
      heading: "What stays private",
      bullets: [
        "The root `api.token` and the control panel stay loopback only.",
        "Remote clients use scoped `hlw_tok_` tokens over the HTTPS tunnel, and you can revoke them.",
        "Secrets are encrypted at rest with a master key (the macOS keychain when it's unlocked).",
      ],
    },
  ],
};

export const DOWNLOAD_PAGE: ProductPageCopy = {
  kind: "download",
  path: "/download",
  navLabel: "Download",
  eyebrow: "DOWNLOAD",
  title: "Download Hollow for macOS — Windows and iOS status",
  description: `Download Hollow for Apple silicon Macs with a ${F.trialDays}-day trial, no card. Windows is a source-built developer preview; the iOS companion is not on the App Store.`,
  h1: "Get Hollow.",
  lead: [
    `The macOS app is the supported release. Open it for a ${F.trialDays}-day trial with no card, or sign in with your billing email and Access Key.`,
    "The Windows client and the iOS companion are previews you build from source. There is no download for them on this site.",
  ],
  actions: "download-and-subscribe",
  sections: [
    {
      id: "platforms",
      heading: "Platforms",
      table: {
        caption: "Release status of each Hollow client",
        columns: ["Client", "Status", "How to get it"],
        rows: [
          [
            "macOS (HollowApp)",
            "Available",
            "`Hollow-macOS.dmg` from this page. Apple silicon (M1 or later), macOS 14 or later.",
          ],
          [
            "Windows 10/11 (HollowWindows)",
            "Developer preview",
            "Build from source with `apps/HollowWindows/scripts/build-windows.ps1 -IncludeRustBinaries`. Not on sale, no installer here.",
          ],
          [
            "iPhone and iPad (HollowiOS)",
            "Companion preview",
            "Build with Xcode from `apps/HollowiOS`. Not on the App Store or TestFlight.",
          ],
          [
            "Headless node and Docker",
            "From source",
            "Build `hollow-node` or the Docker image from the repository. See Self-host.",
          ],
          [
            "`hollow` CLI and `hollow-mcp`",
            "Included",
            "`hollow-mcp` ships inside Hollow.app. Both build from the repository with Cargo.",
          ],
        ],
      },
    },
    {
      id: "macos",
      heading: "Install on macOS",
      paragraphs: [
        "The disk image is signed with an Apple Developer ID certificate but is not yet notarized, so macOS blocks the first open:",
      ],
      steps: [
        "Open `Hollow-macOS.dmg` and drag Hollow.app into Applications.",
        "Control-click Hollow.app and choose Open.",
        "If macOS still blocks it, go to System Settings → Privacy & Security and click Open Anyway.",
      ],
    },
    {
      id: "windows",
      heading: "Windows preview",
      bullets: [
        "A native WPF (.NET 10) client for Windows 10 and 11 that drives the same local service.",
        "Profiles, proxies, geo identities, coherence audits, cookies, agents with live steering, fleet batches, the HTTPS tunnel, and companion pairing.",
        "Built and tested in CI. It hasn't been release-tested, so there's no download or support for it yet.",
      ],
    },
    {
      id: "ios",
      heading: "iOS companion",
      bullets: [
        "Pairs with the Mac app or a `hollow-node` by scanning a QR code. It gets a scoped `hlw_tok_` token, never the root token.",
        "Connects over an HTTPS tunnel, so your local API stays loopback only.",
        "Watch agent runs, approve or auto-approve pending actions, and check profiles and alerts.",
        "Not on the App Store or TestFlight. Build it with Xcode from the repository.",
      ],
    },
  ],
};

export const PRICING_PAGE: ProductPageCopy = {
  kind: "pricing",
  path: "/pricing",
  navLabel: "Pricing",
  eyebrow: "PRICING",
  title: `Hollow pricing — ${F.trialDays}-day trial, then ${F.priceLabel} a month`,
  description: `Start a ${F.trialDays}-day Hollow trial with no card. Then ${F.priceLabel} a month through Stripe for unlimited local profiles, with your Access Key by email. Cancel anytime.`,
  h1: `${F.trialDays} days free. Then ${F.priceLabel} a month.`,
  lead: [
    `Open the app for a ${F.trialDays}-day trial with no card and no account. When you're ready, subscribe for ${F.priceLabel} a month (plus any local tax worked out at checkout) and get your Access Key right away.`,
  ],
  actions: "download-and-subscribe",
  sections: [
    {
      id: "plan",
      heading: "One plan",
      table: {
        caption: "What the Hollow subscription includes",
        columns: ["", "Hollow"],
        rows: [
          ["Price", `${F.priceLabel} a month, billed by Stripe`],
          ["Trial", `${F.trialDays} days, no card, starts in the app`],
          ["Profiles", "Unlimited, stored on your machine"],
          ["Seats", "No per-seat fees"],
          [
            "Includes",
            `The macOS app, ${F.mcpTools} MCP tools, local API, CLI, and the agent harness`,
          ],
          ["Sign-in", "Billing email and Access Key"],
          ["Cancel", "Anytime in the Stripe Billing Portal"],
        ],
      },
    },
    {
      id: "how",
      heading: "How it works",
      steps: [
        `Download Hollow and start the ${F.trialDays}-day trial. Reinstalling doesn't restart it.`,
        "Subscribe with Stripe Checkout.",
        "Your Access Key appears on the confirmation page and arrives by email.",
        "Sign in to Hollow with your billing email and that key.",
        "See receipts or cancel in the Stripe Billing Portal. Your purchase history is at /orders.",
      ],
    },
    {
      id: "notes",
      heading: "Good to know",
      bullets: [
        "There is no ongoing free plan.",
        "Cloud AI providers you connect (OpenRouter, OpenAI, and others) bill you separately. Local models are free to run.",
        "The Windows and iOS previews aren't sold separately.",
        "Hollow does not guarantee anonymity or that bot detection will be bypassed. Test your setup before relying on it.",
      ],
    },
  ],
};

export const PRODUCT_PAGES: readonly ProductPageCopy[] = [
  AUTOMATION_PAGE,
  INTEGRATIONS_PAGE,
  SELF_HOST_PAGE,
  DOWNLOAD_PAGE,
  PRICING_PAGE,
];

export function productPageFor(path: string): ProductPageCopy | undefined {
  return PRODUCT_PAGES.find(page => page.path === path);
}
