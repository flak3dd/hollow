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

export const API_SNIPPET = `curl -s http://${F.loopbackApi}/healthz \\
  -H "Authorization: Bearer $(cat "$HOLLOW_DATA_DIR/api.token")"`;

export const DOCKER_SNIPPET = `git clone ${GITHUB_REPO_URL}.git && cd hollow
docker build -t hollow-node:latest .
docker compose up -d
docker exec -it hollow-node hollow-node pair --name "My iPhone" --scopes full`;

export const AUTOMATION_PAGE: ProductPageCopy = {
  kind: "automation",
  path: "/automation",
  navLabel: "Automation",
  eyebrow: "SESSIONS, PLAYBOOKS & BATCHES",
  title: "Scripted browser sessions and playbooks — Hollow",
  description:
    "Drive Hollow profiles with the local session API, save those steps as playbooks, and run one playbook across a batch of profiles. No model calls.",
  h1: "Automation you can read back as steps.",
  lead: [
    "Hollow can launch the same isolated profiles you use by hand and drive them with explicit browser steps: navigate, click, type, wait, and screenshot.",
    "Those steps live in playbooks and batches on the local API. A web page you visit cannot start them.",
  ],
  actions: "download",
  sections: [
    {
      id: "sessions",
      heading: "Browser sessions",
      bullets: [
        "Open a leased session on a profile and attach to its tabs.",
        "Observe the page, then act with typed commands: click, fill, press, scroll, and wait.",
        "Capture network entries and downloads for that session.",
        "Close the session when the script is done. The profile's cookies stay in its own folder.",
      ],
    },
    {
      id: "playbooks",
      heading: "Saved playbooks",
      bullets: [
        "A playbook is an ordered list of browser steps with typed parameters.",
        "Vault secrets are referenced by alias. The step receives the value only at fill time.",
        "If a selector misses, a suggested replacement waits for you to promote it.",
        "Run the same playbook on one profile or as a batch across many profiles.",
      ],
    },
    {
      id: "api",
      heading: "Where a script calls it",
      paragraphs: [
        `The local API is on \`${F.loopbackApi}\`, loopback only, with a bearer token from the data directory.`,
      ],
      code: { label: "shell", text: API_SNIPPET },
    },
  ],
};

export const INTEGRATIONS_PAGE: ProductPageCopy = {
  kind: "integrations",
  path: "/integrations",
  navLabel: "Integrations",
  eyebrow: "API, CLI, PANEL & COMPANIONS",
  title: "Hollow integrations: local API, CLI, and companions",
  description:
    "The Mac app, the control panel, the CLI, hollow-node, and the iOS companion all use the same loopback service.",
  h1: "One local service. The tools you already script.",
  lead: [
    "The Mac app, the Windows preview, the iOS companion, the CLI, and the control panel drive the same local service.",
  ],
  actions: "download",
  sections: [
    {
      id: "api",
      heading: "Local HTTP API, control panel, and CLI",
      bullets: [
        `HTTP API on \`${F.loopbackApi}\`, loopback only, with a bearer token.`,
        "Scoped `hlw_tok_` tokens for companions and scripts. The root token never leaves the machine.",
        "Route families for profiles, cookies, identities, archives, sessions, playbooks, batches, vault, companion pairing, and tunnels.",
        "A built-in HTML control panel on the same port.",
        "`hollow`, a thin CLI over the same API.",
      ],
      code: { label: "shell", text: API_SNIPPET },
    },
    {
      id: "companions",
      heading: "Companions and nodes",
      bullets: [
        "Pair an iOS companion with a QR code and a scoped token.",
        "An optional HTTPS tunnel keeps the API bound to loopback while the phone connects.",
        "`hollow-node` runs the same service without a desktop window.",
      ],
    },
    {
      id: "network",
      heading: "Proxies, tunnels, and cookies",
      bullets: [
        "HTTP and SOCKS5 proxies per profile, with exit-IP checks and route locks.",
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
    "`hollow-node` runs the same service as the desktop app (local API and control panel) with no window, plus the extras an always-on machine needs.",
    "There is no published image yet. You build the node or the Docker image from the public repository.",
  ],
  actions: "download",
  sections: [
    {
      id: "node",
      heading: "What the node adds",
      bullets: [
        "The same profile, proxy, cookie, and session API as the desktop app.",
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
        "The repository's Dockerfile builds `hollow-node`. `docker-compose.yml` runs it with a restart policy and a health check.",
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
            "`hollow` CLI",
            "Included",
            "The CLI builds from the repository with Cargo and calls the local API.",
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
            `The macOS app, local API, CLI, control panel, and scripted playbooks`,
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
