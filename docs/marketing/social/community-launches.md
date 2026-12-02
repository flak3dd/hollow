# Hollow Browser — Community Launch Packs (Product Hunt · Show HN · Reddit · Discord)

---

## 1. Product Hunt Launch Pack

- **Name:** `Hollow Browser`
- **Tagline (58 chars):** `Local-first anti-detect browser with 10-gate audit & MCP`
- **Alternate Tagline (56 chars):** `Unlimited local anti-detect profiles & AI agents for Mac`
- **Topics:** `Developer Tools`, `Privacy`, `Artificial Intelligence`, `Mac`, `Productivity`
- **Gallery Order (`5` assets):**
  1. `docs/marketing/social/assets/x-launch-hero-16x9.png` — *Every Signal Agrees — Local-First Anti-Detect Workspace (free developer preview)*
  2. `docs/marketing/social/assets/ig-coherence-square-1x1.png` — *4-Pillar, 10-Gate Coherence Auditor + 1-Click Quick Fix Config*
  3. `docs/marketing/social/assets/ig-mcp-automation-square-1x1.png` — *68 Native MCP Tools & Autonomous Profile Agents (Claude, Cursor, Ollama)*
  4. `docs/marketing/social/assets/linkedin-comparison-4x5.png` — *Zero Cloud Tax: Unlimited Local Profiles vs. \$149/mo Capped Suites*
  5. `https://assets.hollowbrowser.com/email/workspace-dark-preview.png` — *Native Rust + SwiftUI Workspace with Named, Color-Coded Windows*

### Maker First Comment
> Hey Product Hunt! 👋
>
> We built **Hollow** because we were frustrated by two things in the browser isolation / anti-detect space:
> 1. **Per-profile cloud rent:** Paying \$99–\$149+/month just to keep 50–100 Chromium `--user-data-dir` folders isolated—while syncing sensitive session cookies and proxy passwords to third-party servers.
> 2. **Opaque "stealth scores" & brittle automation:** Tools that give you a fake green badge while your Windows UA contradicts an Apple Metal GPU, or leave AI agents with no separate, persistent browser profile.
>
> **What makes Hollow different:**
> - **100% Local-First (Rust + SwiftUI):** Unlimited profiles on your own disk, Keychain-backed `XChaCha20-Poly1305` secret sealing, write-only proxy/vault credentials, and a loopback API hardened against DNS rebinding.
> - **4-Pillar, 10-Gate Coherence & Hygiene Auditor + One-Click Quick Fix:** Runs offline *and* live over CDP to detect workspace IP collisions, stale cross-IP WAF cookies (`cf_clearance`, `_abck`, `datadome`, `_px3`), geo/timezone drift, and OS ↔ GPU contradictions—with a **Quick Fix Config** button that repairs auto-fixable browser settings in one click.
> - **Zero-Extension Cookie Studio:** Stage Netscape `cookies.txt` or JSON jars offline on stopped profiles and selectively purge stale WAF clearance tokens without logging out.
> - **Built-In AI Agents & 68 MCP Tools (`hollow-mcp`):** Drive real isolated profiles from Claude Code, Cursor, Codex, or local Ollama/vLLM models—complete with endpoint health probes, live SSE streaming, completion proofs, human-in-the-loop 2FA pause/resume, and multi-profile Fleet Batches.
> - **Pricing:** free developer preview now; planned US\$9.99/month, unlimited local profiles, zero cloud tax.
>
> Happy to dive deep into the Rust/CDP architecture, coherence scoring formula, or MCP tooling in the comments!

---

## 2. Hacker News (`Show HN`) Post

- **Title (79 chars):** `Show HN: Hollow – Local-first anti-detect Chromium workspace in Rust + SwiftUI`
- **URL:** `https://hollowbrowser.com`
- **Body / Top Comment (Authentic Engineering Tone — Zero Marketing Fluff):**
> Hi HN,
>
> I've been building Hollow, a local-first Chromium profile isolation and automation workspace written in Rust (10-crate workspace) with a native macOS SwiftUI frontend (and local CSP-hardened web panel).
>
> A few technical problems I wanted to solve cleanly:
>
> 1. **Cross-layer consistency auditing instead of flat scores:** Flat averages hide fatal contradictions (e.g., Windows UA paired with Apple Metal WebGL, or two profiles sharing a static egress IP). `hollow-validator` computes four normalized pillars (`L1` IP/network, `L2` transport, `L3` browser/GPU, `L4` storage maturity) multiplied across 10 deterministic gates (`G1`–`G10`), plus read-only offline SQLite forensics on Chromium's `Cookies` DB (detecting storage decoupling, synthetic timestamp bursts, Windows `v20` ABE cookies, and stale cross-IP WAF tokens). There's also an explicit one-click auto-remediation endpoint (`POST /profiles/{id}/coherence/fix`) that aligns mismatched static settings and selectively purges WAF tokens without wiping logins.
> 2. **Strict local security boundaries:** Proxy and vault secrets are sealed at rest with `XChaCha20-Poly1305` + row-bound AAD (key resolved via macOS Keychain), write-only across both HTTP and MCP. The loopback HTTP server enforces exact loopback `Host` validation against DNS rebinding, single-use bootstrap nonces for the web panel, per-profile scoped bearer tokens, and an origin-pinned secret vault with a cross-origin taint fence for autonomous agents.
> 3. **Driving real headful profiles via MCP (`hollow-mcp`):** Both the HTTP server (`hollow-api`) and the stdio MCP binary (`hollow-mcp`, 68 tools) share the same SQLite WAL store (with 5s `busy_timeout`), so agents in Claude Code / Cursor / local Ollama can operate stateful CDP sessions with declarative completion proofs (`ResultJson`, DOM/cookie/URL checks) and human-in-the-loop `awaiting_human` pause/resume.
>
> We explicitly frame the coherence score as a diagnostic hygiene check rather than an evasion guarantee. Would love feedback on the architecture, CDP edge cases, or security model.

---

## 3. Reddit Community Posts (Tailored Per Subreddit)

### 3a. `r/LocalLLaMA`
- **Title:** `Built a local-first browser workspace with built-in AI agents & 68 MCP tools that works with Ollama / vLLM / LM Studio`
- **Body:**
  > If you've tried running local vision/tool-calling models (Qwen2.5-VL, Llama, etc.) through raw Playwright, you've probably hit two annoyances: sites immediately flag headless Chromium, and opaque `"not JSON"` / 502 errors from local proxies kill runs silently.
  >
  > I built **Hollow** (Rust backend + native macOS UI + HTTP/MCP API) so local OpenAI-compatible endpoints can drive real, isolated Chrome profiles:
  > - **Model Hub + `/agent/config/health` probe:** Tests your local Ollama/vLLM/LM Studio endpoint upfront and captures HTTP status, `Content-Type`, and body preview right in the live SSE stream if anything breaks.
  > - **Real isolated profiles:** Per-profile User-Agent, WebGL, 64-bit Canvas/Audio noise seeds, staged `cookies.txt`, and locked SOCKS5h proxies.
  > - **Completion Proofs + Human Gates:** Pass JSON/DOM/cookie proofs so smaller local models self-correct before finishing, and pause cleanly on 2FA (`awaiting_human`) so you can approve and resume.
  > - **68 native MCP tools (`hollow-mcp`)** over stdio.
  >
  > Happy to share architecture details or test against whatever local inference stack you're running! Link: `https://hollowbrowser.com/#availability`

### 3b. `r/webscraping`
- **Title:** `Why we replaced flat "stealth scores" with a 10-gate multiplicative coherence auditor + surgical WAF cookie purge`
- **Body:**
  > One recurring failure mode in browser automation and scraping fleets is rotating a proxy on a warmed Chromium profile, only for Chrome to replay yesterday's `cf_clearance`, `_abck`, or `datadome` cookie tied to the old IP—or accidentally assigning two profiles to the same static exit IP.
  >
  > We built a read-only SQLite + live CDP **Coherence & Hygiene Auditor** inside **Hollow** (a local-first Rust/CDP browser workspace):
  > - Scans your workspace pre-launch for exit-IP collisions (`G6`)
  > - Inspects Chromium's `Cookies` SQLite DB read-only for storage decoupling, Cookie-Robot timestamp bursts, Windows `v20` ABE cookies, and stale cross-IP WAF clearance cookies (`G5`)
  > - Surgically purges only WAF clearance cookies while preserving authenticated login cookies (`POST /profiles/{id}/cookies/purge-waf`)
  > - Checks 12 static browser/geo/GPU/RAM/screen/entropy hygiene vectors and repairs auto-fixable config contradictions in one click (`POST /profiles/{id}/coherence/fix`)
  > - Exposes stateful CDP sessions, network tap, Fleet Batches, and 68 MCP tools locally.
  >
  > Curious what other pre-flight hygiene checks people run before launching Chromium profiles at scale. (`https://hollowbrowser.com`)

### 3c. `r/macapps`
- **Title:** `Hollow – Native SwiftUI + Rust local-first isolated browser workspace for managing multiple accounts on macOS`
- **Body:**
  > I got tired of Electron-based multi-profile browsers using gigabytes of RAM and charging \$100+/mo for profile caps, so I built **Hollow** in native SwiftUI + Rust.
  >
  > Highlights for Mac users:
  > - Every launched Chrome profile gets its own **named, color-coded window** in your Dock and ⌘-Tab
  > - Proxy credentials & site secrets are sealed with **XChaCha20-Poly1305** backed by **macOS Keychain**
  > - **Unlimited local profiles** stored cleanly on your SSD + portable `.zip` profile export/import
  > - Built-in **Coherence & Hygiene Auditor** with a 1-click **Quick Fix Config** button
  > - Native **68-tool MCP server** (`hollow-mcp`) if you use Claude Code or Cursor on Mac
  >
  > Early access is open now (`https://hollowbrowser.com/#availability`, free developer preview, planned US\$9.99/mo). Would love feedback from fellow macOS native app fans!

### 3d. `r/SideProject`
- **Title:** `Built a local-first anti-detect browser + 68-tool MCP agent workspace in Rust & SwiftUI (free developer preview)`
- **Body:**
  > After seeing agencies and developers routinely paying \$99–\$149/month for capped cloud anti-detect browsers, I built **Hollow** as a 100% local-first alternative.
  >
  > What's shipped so far:
  > - 10-crate Rust core (`hollow-api`, `hollow-mcp`, `hollow-cdp`, `hollow-proxy`, `hollow-validator`, `hollow-store`) + native macOS SwiftUI app
  > - 30 real-world hardware/WebGL crowd blueprints (Chrome/Edge 157 & 158) + 64-bit deterministic per-profile noise seeds
  > - 4-pillar, 10-gate Coherence & Hygiene Auditor + Short Audit Report + 1-click Quick Fix Config
  > - Offline `cookies.txt`/JSON staging + surgical WAF clearance token purge
  > - Built-in autonomous Profile Agents (Ollama/OpenAI-compatible) + 68 MCP tools
  >
  > Just opened early access at `https://hollowbrowser.com/#availability`. Happy to answer any questions about building native Rust + SwiftUI desktop apps or pricing against enterprise incumbents!

### 3e. `r/affiliatemarketing`
- **Title:** `Built a local-first anti-detect browser (free developer preview) with unlimited profiles, Geo Identities & 1-click WAF token purge`
- **Body:**
  > If you're running multiple ad/testing profiles across geos and tired of paying \$100+/mo for profile limits or untangling timezone/proxy mismatches across profiles, we just opened early access for **Hollow**:
  > - **Unlimited local profiles** (free developer preview, planned US\$9.99/mo; nothing stored on vendor clouds)
  > - **Reusable Geo Identities:** Sync IANA timezone, GPS, `Accept-Language`, and target OS directly with locked `socks5h`/HTTP proxies + WebRTC suppression
  > - **Proxy Required Leak Guard:** Refuses to launch a proxied profile on a raw IP (even after `.zip` team handoffs)
  > - **Pre-Launch Coherence Audit + 1-Click Quick Fix:** Flags workspace exit-IP collisions, geo drift, GPU mismatches, and stale `cf_clearance`/`_abck` cookies before you launch
  >
  > Early access link: `https://hollowbrowser.com/#availability` — happy to answer setup questions!

---

## 4. Discord / Telegram Launch Announcements

### Announcement A — Main Launch Drop
```markdown
⬡ **Hollow Browser — Early Access Is Live**

Stop paying $99–$149/mo for capped cloud browser profiles.

**Hollow** is a 100% local-first anti-detect browser & autonomous AI workspace built in Rust + SwiftUI:
• **Unlimited local profiles** — **free developer preview** (planned US$9.99/mo) (Keychain-sealed XChaCha20-Poly1305 secrets)
• **4-Pillar, 10-Gate Coherence & Hygiene Auditor + 1-Click Quick Fix Config**
• **30 Crowd Blueprints** (Chrome/Edge 157 & 158) + custom WebGL, CPU/RAM & 64-bit noise seeds
• **Zero-Extension Cookie Studio** (offline staging + surgical WAF clearance purge)
• **Autonomous Profile Agents & 68 Native MCP Tools** (`hollow-mcp` for Claude Code, Cursor & local LLMs)

→ Join Early Access: https://hollowbrowser.com/#availability
```

### Announcement B — Coherence & Quick Fix Feature Release
```markdown
🛡️ **Shipped: Enhanced Coherence & Hygiene Auditor + 1-Click Quick Fix**

You can now run a 12-vector browser, geo, GPU, entropy, and SQLite storage audit *before* launching Chrome—get a copyable **Short Audit Report**—and hit **Quick Fix Config** to automatically align:
✓ `proxy_required` leak lock & `hide_automation`
✓ Geo Identity timezone & `Accept-Language` sync
✓ OS-matched Chrome 158 User-Agent & hardware ANGLE WebGL strings
✓ Valid CPU core / Chromium power-of-two RAM & screen bounds
✓ Persistent 64-bit `noise_seed` + Canvas/Audio/ClientRects/MediaDevices noise
✓ Selective purge of stale cross-IP WAF tokens (`cf_clearance`, `_abck`, `datadome`, `_px3`)

Try it in Early Access → https://hollowbrowser.com/#availability
```
