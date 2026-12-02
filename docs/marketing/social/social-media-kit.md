# Hollow Browser — Master Social Media Content Marketing Kit

> **Product:** Hollow — Local-First Anti-Detect Browser & Autonomous AI Workspace (macOS & Windows)
> **Website:** https://hollowbrowser.com · **Early Access:** https://hollowbrowser.com/#availability
> **Public CDN Container:** `https://assets.hollowbrowser.com` (Cloudflare R2 `hollow-media`)
> **Pricing:** Free developer preview now; planned US\$9.99/month subscription (paid checkout not active yet) — unlimited local profiles, 68 native MCP tools, Keychain-sealed secrets

---

## 1. Brand Voice, Positioning & Guardrails

### Core Positioning Pillars
1. **Every Signal Agrees (Cross-Layer Coherence):** Swapping a User-Agent alone fails modern detection. Hollow aligns UA, high-entropy `Sec-CH-UA` Client Hints, `navigator.platform`, WebGL vendor/renderer, CPU/RAM, screen bounds, timezone, `Accept-Language`, and 64-bit deterministic Canvas/Audio/ClientRects/MediaDevices noise across pages, iframes, and Web Workers.
2. **4-Pillar, 10-Gate Coherence & Hygiene Auditor + One-Click Quick Fix:** Pre-launch and live CDP scoring (`L1 IP & Network`, `L2 Transport`, `L3 Browser & GPU`, `L4 Storage Maturity`), offline Chromium SQLite forensics, workspace exit-IP collision checks, selective WAF clearance cookie purge (`cf_clearance`, `_abck`, `datadome`, `_px3` without touching login cookies), Short Audit Report, and one-click **Quick Fix Config**.
3. **100% Local-First Security (Zero Cloud Tax):** Profiles, cookie jars, and XChaCha20-Poly1305 encrypted proxy/vault secrets stay strictly on your disk, backed by macOS Keychain — never metered at \$99–\$149+/mo for 10–100 cloud-hosted profiles.
4. **Native AI & Developer Automation:** Built-in `Profile → Agent` loop (Ollama, vLLM, LM Studio, or cloud OpenAI-compatible endpoints with endpoint health probes & live SSE streaming), declarative completion proofs, human-in-the-loop pause/resume, multi-profile Fleet Batches, recurring schedules, and **68 native MCP tools (`hollow-mcp`)** for Claude Code, Cursor, and Codex.

### Tone & Honest-Framing Rules
- **Voice:** Sharp, technical, operator-to-operator, zero hype. Show real engineering details (Rust + SwiftUI + real Chromium CDP, `socks5h`, `XChaCha20-Poly1305`, `G1`–`G10` gates).
- **Honest Framing (Mandatory):** Always frame Hollow's Coherence Engine as a **diagnostic coherence and hygiene auditor** — never promise "100% undetectable" or "ban-proof" guarantees.
- **Visual Identity ("Midnight Atlas"):**
  - Deep Void Background: `#060913`
  - Elevated Surface Card: `#0C1224` (border `#22305A`)
  - Primary Accent (Electric Periwinkle): `#5B79F2` → `#7C9CFF` → `#A3B8FF`
  - Verified / Live Mint Telemetry: `#7EF2D4`
  - Caution Amber: `#F5B971` · Veto Coral: `#F27474`
  - Typography: Geometric Sans (`Inter` / SF Pro) for headlines + Monospace (`JetBrains Mono` / SF Mono) for technical telemetry pills & code.

---

## 2. Social Media Asset Inventory

### Copy & Campaign Playbooks (`docs/marketing/social/`)
| File | Contents |
| --- | --- |
| [social-media-kit.md](file:///Users/adminuser/hollow/docs/marketing/social/social-media-kit.md) | Master brand guide, profile bios, CDN URLs, UTM matrix, hashtags |
| [content-calendar-30d.md](file:///Users/adminuser/hollow/docs/marketing/social/content-calendar-30d.md) | 30-day multi-channel launch & growth publishing schedule |
| [x-twitter-threads.md](file:///Users/adminuser/hollow/docs/marketing/social/x-twitter-threads.md) | 6 complete X/Twitter threads + 20 standalone punchy posts |
| [linkedin-posts.md](file:///Users/adminuser/hollow/docs/marketing/social/linkedin-posts.md) | 8 executive/builder LinkedIn posts + 7-slide PDF carousel deck copy |
| [short-form-video-scripts.md](file:///Users/adminuser/hollow/docs/marketing/social/short-form-video-scripts.md) | 8 TikTok / Reels / Shorts scripts (`30s–60s`) with shot lists |
| [community-launches.md](file:///Users/adminuser/hollow/docs/marketing/social/community-launches.md) | Product Hunt, Show HN, Reddit (`5` subs), and Discord/Telegram packs |
| [instagram-carousel-templates.html](file:///Users/adminuser/hollow/docs/marketing/social/instagram-carousel-templates.html) | Browser-viewable & exportable pixel-crisp Midnight Atlas card deck |

### Generated Visual Graphics (`docs/marketing/social/assets/`)
| Asset | Ratio | Best Channels |
| --- | --- | --- |
| `x-launch-hero-16x9.png` | `16:9` | X/Twitter launch pinned post, LinkedIn, Product Hunt thumbnail, Reddit |
| `linkedin-comparison-4x5.png` | `4:5` | LinkedIn feed, Instagram feed, Threads |
| `ig-coherence-square-1x1.png` | `1:1` | Instagram, X/Twitter feature card, Discord announcement |
| `ig-mcp-automation-square-1x1.png` | `1:1` | Developer X/Twitter, LinkedIn AI posts, GitHub/MCP communities |
| `story-reel-cover-9x16.png` | `9:16` | TikTok cover, Instagram Reels/Stories, YouTube Shorts thumbnail |
| `og-social-share-card.png` | `16:9` | OpenGraph (`og:image`), X Summary Large Image, Slack/Discord embeds |

### Ready-to-Use Public CDN Media (`https://assets.hollowbrowser.com`)
| Asset | Public HTTPS URL |
| --- | --- |
| Brand Logo (PNG) | https://assets.hollowbrowser.com/email/hollow-logo.png |
| Brand Vector Mark (SVG) | https://assets.hollowbrowser.com/brand/hollow-icon.svg |
| Hero Orbit Banner (JPG) | https://assets.hollowbrowser.com/email/hollow-hero-orbit.jpg |
| Dark Workspace Preview (PNG) | https://assets.hollowbrowser.com/email/workspace-dark-preview.png |
| Create Profile Studio (PNG) | https://assets.hollowbrowser.com/email/create-profile-preview.png |
| Geo Identities Preview (PNG) | https://assets.hollowbrowser.com/email/identities-preview.png |
| Promo Hero (WebP) | https://assets.hollowbrowser.com/email/promo-hero.webp |
| Agents Hub Screenshot (WebP) | https://assets.hollowbrowser.com/screenshots/agents-hub.webp |
| Fingerprint Inspector (WebP) | https://assets.hollowbrowser.com/screenshots/profile-fingerprint.webp |

### Existing Ready-to-Cut Screen Recording Clips (`website/client/public/manus-storage/`)
- `hollow-agent-demo.mp4` — Autonomous agent multi-step run inside an isolated profile
- `hollow-model-hub-demo.mp4` — Multi-provider Model Hub + live endpoint health probe
- `hollow-profile-agent-demo.mp4` — Per-profile Agent pane workflow
- `hollow-login-demo.mp4` — Session / profile launch & workspace flow

---

## 3. Ready-to-Paste Channel Profiles & Bios

### X / Twitter (`@hollowbrowser`)
- **Display Name:** `Hollow Browser`
- **Bio (151 chars):** `Local-first anti-detect browser + AI workspace. 10-gate coherence auditor, 68 MCP tools, Keychain-sealed secrets. Unlimited profiles. Free Mac preview.`
- **Link:** `https://hollowbrowser.com/?utm_source=x&utm_medium=bio&utm_campaign=launch_2026`
- **Pinned Post:** Thread #1 from [x-twitter-threads.md](file:///Users/adminuser/hollow/docs/marketing/social/x-twitter-threads.md) + `x-launch-hero-16x9.png`.

### LinkedIn Company Page
- **Tagline (119 chars):** `Local-first anti-detect browser workspace with 10-gate coherence auditing, staged cookies & 68 MCP tools. Free preview.`
- **About:**
  > Hollow is a native Rust + SwiftUI anti-detect browser workspace built for multi-profile agencies, QA/geo-testing engineers, privacy researchers, and AI automation builders. Unlike cloud-metered suites that cap your profiles and upload session data to vendor servers, Hollow stores unlimited isolated browser profiles locally on your machine, seals proxy and vault credentials with XChaCha20-Poly1305 + macOS Keychain, audits cross-layer fingerprint and cookie coherence across 10 deterministic gates with one-click Quick Fix, and exposes 68 native MCP tools (`hollow-mcp`) for Claude Code, Cursor, and Codex.

### Instagram / Threads (`@hollowbrowser`)
- **Bio (149/150 chars):**
  ```
  Local-first anti-detect browser & AI workspace
  ⬡ 10-gate coherence audit + 1-click Quick Fix
  ⬡ Unlimited local profiles · 68 MCP tools
  ↓ Early access
  ```
- **Link:** `https://hollowbrowser.com/?utm_source=instagram&utm_medium=bio&utm_campaign=launch_2026#availability`

### TikTok / YouTube Shorts (`@hollowbrowser`)
- **Bio (80/80 chars):** `Local-first anti-detect browser + AI agents for Mac. 68 MCP tools ↓ Early access`

### GitHub Org / Repo Description
- **Description:** `Local-first anti-detect Chromium workspace in Rust & SwiftUI — 10-gate coherence auditor, offline cookie staging, Keychain vault, autonomous agents & 68 MCP tools.`

---

## 4. Hashtag & Keyword Clusters

- **Core Anti-Detect / Agencies:** `#antidetectbrowser` `#multiaccount` `#browserfingerprinting` `#ecommerceops` `#adverification` `#proxies`
- **AI / MCP / DevTools:** `#MCP` `#ModelContextProtocol` `#AIAgents` `#BrowserAutomation` `#ClaudeCode` `#CursorAI` `#LocalLLM` `#RustLang` `#SwiftUI`
- **Privacy / Local-First:** `#localfirst` `#opsec` `#privacytools` `#cybersecurity` `#macapps`

> **Platform Rules:** Use `0–2` hashtags max on X/Twitter (clean copy outperforms hashtag spam), `3–5` targeted tags on LinkedIn, `5–8` mixed niche tags on Instagram/TikTok, and `0` hashtags on Hacker News & Reddit.

---

## 5. UTM Tracking Link Matrix

| Channel | Campaign URL |
| --- | --- |
| X/Twitter Bio | `https://hollowbrowser.com/?utm_source=x&utm_medium=bio&utm_campaign=launch_2026` |
| X/Twitter Launch Thread | `https://hollowbrowser.com/?utm_source=x&utm_medium=thread&utm_campaign=launch_2026#availability` |
| LinkedIn Feed / Carousel | `https://hollowbrowser.com/?utm_source=linkedin&utm_medium=organic&utm_campaign=launch_2026#availability` |
| Instagram / Reels | `https://hollowbrowser.com/?utm_source=instagram&utm_medium=reels&utm_campaign=launch_2026#availability` |
| TikTok / Shorts | `https://hollowbrowser.com/?utm_source=tiktok&utm_medium=short&utm_campaign=launch_2026#availability` |
| Product Hunt | `https://hollowbrowser.com/?utm_source=producthunt&utm_medium=launch&utm_campaign=launch_2026#availability` |
| Hacker News | `https://hollowbrowser.com/?utm_source=hackernews&utm_medium=showhn&utm_campaign=launch_2026` |
| Reddit | `https://hollowbrowser.com/?utm_source=reddit&utm_medium=community&utm_campaign=launch_2026#availability` |
