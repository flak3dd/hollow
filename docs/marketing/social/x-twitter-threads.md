# Hollow Browser — X / Twitter Threads & Standalone Post Library

---

## Thread 1 — Flagship Launch Mega-Thread (Pinned Post)
*Attach:* `assets/x-launch-hero-16x9.png`

**1/**
Anti-detect browsers have two broken defaults:
1. They charge \$99–\$149+/mo for 10 to 100 profiles.
2. They upload your cookies, fingerprints, and proxy passwords to vendor clouds.

So we built Hollow: a native Rust + SwiftUI anti-detect browser workspace with unlimited local profiles — free developer preview (planned US\$9.99/mo).

Here's what ships inside 🧵👇

**2/**
Swapping a User-Agent alone doesn't work anymore.

When your UA claims Windows 11, your WebGL says Apple Metal, your `Sec-CH-UA` disagrees, and your WebRTC leaks your real LAN IP, the profile is inconsistent from the first page load.

Hollow aligns every layer per profile—across main documents, iframes, and Web Workers.

**3/**
Every profile in Hollow gets:
• 30 real-world crowd blueprints (Chrome 157/158 & Edge 157/158) or full custom overrides
• Custom CPU cores, RAM, ANGLE/Metal WebGL strings & screen bounds
• Deterministic 64-bit `noise_seed` (Canvas, Audio, ClientRects, MediaDevices)
• Native `Function.prototype.toString` masking

**4/**
Before you even click Launch, Hollow runs a **4-Pillar, 10-Gate Coherence & Hygiene Audit**:
• Workspace exit-IP collision checks (`G6`)
• Offline SQLite cookie/DOM storage forensics (`G5`)
• Geo / timezone / locale alignment (`G3`)
• OS ↔ GPU & hardware parity (`G4`)

Found drift? Click **Quick Fix Config** to repair auto-fixable browser settings in one click.

**5/**
Hate sketchy cookie extensions that alter your extension fingerprint?

Drop Netscape `cookies.txt` or JSON session jars straight onto a *stopped* profile. Hollow seals them at rest and hydrates them into Chrome on launch.

Changed proxies? Hit **Purge Stale WAF Tokens** to clear `cf_clearance`, `_abck`, `datadome`, and `_px3` without touching login cookies.

**6/**
And for developers & AI builders:
• Built-in `Profile → Agent` autonomous runner (Ollama, vLLM, LM Studio, or hosted OpenAI-compatible models)
• Declarative completion proofs + human-in-the-loop 2FA pause/resume
• Multi-profile Fleet Batches & recurring schedules
• **68 native MCP tools (`hollow-mcp`)** for Claude Code, Cursor & Codex

**7/**
Your profiles stay on your SSD.
Your proxy and vault secrets are sealed with XChaCha20-Poly1305 + macOS Keychain.
Zero profile caps. Zero cloud tax.

The free developer preview for Mac is out now:
https://hollowbrowser.com/#availability

---

## Thread 2 — Engineering / Build-in-Public (Rust + SwiftUI + CDP)
*Attach:* `assets/og-social-share-card.png`

**1/**
Why we built Hollow in Rust + native SwiftUI instead of Electron:

When you're running 15+ isolated Chromium profiles at once, your workspace manager shouldn't burn 2 GB of RAM just to render a sidebar.

Inside Hollow's 10-crate Rust architecture 🧵

**2/**
The stack:
• `hollow-core` & `hollow-store`: SQLite WAL persistence + XChaCha20-Poly1305 authenticated sealing (row-bound AAD so ciphertext can't be transplanted)
• `hollow-proxy`: per-profile local HTTP CONNECT / SOCKS5h tunnel with remote DNS + verified egress checks
• `hollow-gateway` & `hollow-cdp`: real Chrome orchestration over CDP, zero browser-fork lag

**3/**
Security boundaries we refused to compromise on:
• Loopback API rejects DNS-rebinding `Host` headers, duplicate `Authorization` headers, and cross-origin exchanges
• Proxy & Vault passwords are write-only across HTTP and MCP—never echoed back
• Secret Vault binds credentials to strict origins (`{{secret:alias.password}}`) and enforces a cross-origin taint fence

**4/**
Both the native macOS SwiftUI app and `hollow-mcp` share the same local SQLite WAL store (with 5s `busy_timeout` contention handling), so a profile you tune visually in the UI can immediately be driven by Claude Code or Cursor over stdio MCP.

**5/**
Built for operators who actually read DevTools and inspect wire headers.

Explore the architecture & join early access:
https://hollowbrowser.com

---

## Thread 3 — 10-Gate Coherence Auditor & One-Click Quick Fix
*Attach:* `assets/ig-coherence-square-1x1.png`

**1/**
Flat "fingerprint scores" lie to you.

If 9 settings look great and 1 fatal setting is broken (like a Windows UA paired with an Apple Metal GPU, or 3 accounts sharing the same static proxy IP), a 90% average hides the exact thing that triggers friction.

Here's how Hollow's multiplicative **Coherence & Hygiene Auditor** works 🧵

**2/**
Instead of a flat average, Hollow computes 4 normalized pillars:
• `L1` IP & Network Hygiene
• `L2` Transport & Wire Alignment
• `L3` Browser & Hardware Integrity
• `L4` Storage & Cookie Maturity

Then multiplies them across 10 deterministic gates (`G1`–`G10`). One fatal contradiction vetoes the score honestly.

**3/**
Even while a profile is *stopped*, Hollow inspects:
• Cross-profile exit IP & proxy collisions across your workspace
• Chromium's SQLite cookie jar (read-only) for Cookie-Robot bursts, storage decoupling, Windows `v20` ABE cookies, and stale cross-IP WAF tokens
• 12 browser/geo/GPU/RAM/screen/entropy hygiene vectors

**4/**
You get a **Short Audit Report** (copyable in one click) listing every fatal, warning, and info finding—plus a **Quick Fix Config** button that automatically repairs safe config contradictions (proxy leak lock, `hide_automation`, Geo Identity timezone/language sync, OS-aligned GPU, hardware buckets, 64-bit noise seed, and stale WAF purge) and shows your before → after score.

**5/**
Diagnostic clarity—not fake "100% stealth" promises.

Try Hollow Early Access:
https://hollowbrowser.com/#availability

---

## Thread 4 — 68 Native MCP Tools + Autonomous Profile Agents
*Attach:* `assets/ig-mcp-automation-square-1x1.png`

**1/**
Raw headless Playwright gives your agent no persistent, separate profile.

Default WebGL SwiftShader, missing plugins, zero cookie history, datacenter IP, `navigator.webdriver = true`.

What if Claude Code, Cursor, or your local Ollama model could drive *real, isolated anti-detect browser profiles* instead? 🧵

**2/**
Hollow ships `hollow-mcp` — **68 native MCP tools** over stdio:
• Create & configure custom fingerprint profiles
• Attach proxies & reusable Geo Identities
• Stage Netscape/JSON cookies offline before launch
• Run live stateful CDP sessions (observe, click, fill, extract, network watch)
• Dispatch autonomous multi-step tasks & multi-profile Fleet Batches

**3/**
Prefer a visual agent loop? Every profile has a built-in **Agent** pane:
• Bring your own endpoint: Ollama, vLLM, LM Studio, OpenAI, OpenRouter, or custom OpenAI-compatible APIs
• Built-in `/agent/config/health` liveness probe catches broken 502 HTML proxies *before* a task starts
• Live SSE streaming (`step_started`, `step_recorded`, `task_finished`)

**4/**
For real production reliability (not brittle demos):
• **Completion Proofs:** Assert URL, DOM selector, cookie presence, or `ResultJson` schema—the agent self-corrects if a proof fails.
• **Human Gates:** Pause cleanly on 2FA/challenges (`awaiting_human`), let an operator approve with a note, and resume without killing the browser.

**5/**
Unlimited local anti-detect profiles + 68 MCP tools — free developer preview (planned US\$9.99/mo).

Grab early access:
https://hollowbrowser.com/#availability

---

## Thread 5 — Competitor Pricing Tear-Down
*Attach:* `assets/linkedin-comparison-4x5.png`

**1/**
Why do legacy anti-detect browsers charge \$149/month to store 100 Chrome `--user-data-dir` folders?

Let's do the math on cloud anti-detect pricing vs. running local-first 🧵

**2/**
Typical cloud anti-detect tier:
• 10 profiles: \$29–\$49/mo
• 100 profiles: \$99–\$149/mo
• API / automation access: gated behind Pro/Enterprise tiers
• Your cookies & proxy passwords: synced to vendor servers

**3/**
Your Mac or PC already has a fast NVMe SSD, plenty of RAM, and hardware-backed Keychain encryption.

There is zero technical reason to rent profile slots by the dozen.

**4/**
Hollow's model is dead simple:
• **Free developer preview (planned US\$9.99/mo)**
• **Unlimited local profiles** (bound only by your disk)
• Full custom WebGL/Canvas/Audio/ClientRects/Geo/Cookie Studio included
• Built-in AI agents + 68 MCP tools + loopback REST API included
• Export any profile as an encrypted-safe `.zip` archive whenever you want

**5/**
Stop paying cloud rent for your own browser directories.

Lock in early access:
https://hollowbrowser.com/#availability

---

## Thread 6 — Selective WAF Cookie Purge & Proxy Leak Guard
*Attach:* `https://assets.hollowbrowser.com/email/workspace-dark-preview.png`

**1/**
One of the easiest ways to burn a warmed browser profile:

You swap a dead proxy to a new exit IP, launch Chrome, and your browser immediately replays an old `cf_clearance` or `_abck` cookie bound to yesterday's IP + TLS fingerprint.

Instant challenge loop. 🧵

**2/**
Wiping *all* cookies fixes the challenge—but destroys every logged-in session you spent weeks building.

Hollow solves this surgically: **Purge Stale WAF Tokens**.

**3/**
With one click (offline on SQLite *or* live over CDP), Hollow strips only known WAF/bot-management clearance cookies (`cf_clearance`, `__cf_bm`, `_abck`, `bm_sz`, `ak_bmsc`, `datadome`, `_px3`, `reese84`, `aws-waf-token`) while leaving your authenticated login cookies untouched.

**4/**
Paired with Hollow's **Proxy Required** leak guard (which refuses to launch Chrome if a proxy is detached or fails pre-flight egress verification) and automatic `Proxy Required` preservation on `.zip` archive imports, accidental raw-IP leaks stop before a window even opens.

**5/**
Small hygiene primitives make a massive operational difference.

Try Hollow Early Access:
https://hollowbrowser.com/#availability

---

## 20 Standalone Punchy Posts (X / Twitter & Threads)

1. Most "anti-detect" setups fail on basics: Windows User-Agent + Apple Metal GPU + missing `proxy_required` lock + mismatched timezone. Hollow catches all 12 config contradictions pre-launch and fixes them in one click. `hollowbrowser.com`
2. Reminder: if your anti-detect browser charges you \$149/mo for 100 profiles, you're paying rent on your own SSD. Hollow is a free developer preview (planned US\$9.99/mo) with unlimited local profiles.
3. Unpopular opinion: third-party cookie-import Chrome extensions are a fingerprint liability. Stage Netscape `cookies.txt` or JSON directly onto stopped profiles in Hollow—hydrated via native CDP on launch.
4. Just wired **68 native MCP tools** (`hollow-mcp`) directly into Claude Code. Now my AI agent spins up a geo-coherent profile, loads staged cookies, verifies the DOM with completion proofs, and never touches my personal Chrome.
5. Swapped proxies on a warmed profile? Don't nuke your whole cookie jar. Hollow's **Purge Stale WAF Tokens** removes `cf_clearance`, `_abck`, `datadome`, and `_px3` while preserving every login cookie.
6. What's the most common mix-up in agency multi-profile setups? Two "isolated" profiles accidentally assigned to the same static exit IP. Hollow's Gate `G6` scans your entire workspace for IP collisions before you click Launch.
7. Every Hollow profile has its own persistent 64-bit `noise_seed` for Canvas 2D, Web Audio, ClientRects, and MediaDevices—consistent across reloads for *that* profile, completely distinct from every sibling profile.
8. Running AI browser agents against local Ollama or vLLM? Nothing is worse than an opaque `"not JSON"` error. Hollow's `/agent/config/health` probe tests your endpoint first and surfaces HTTP status + content-type + body preview if a proxy returns HTML.
9. Real engineering rule we live by in Hollow: never claim "100% undetectable." Give operators transparent 4-pillar, 10-gate coherence diagnostics and one-click hygiene fixes instead.
10. Every launched Chrome window in Hollow carries its own profile name and color theme in macOS Dock & ⌘-Tab. Managing 20 live client profiles shouldn't feel like guessing across 20 identical grey windows.
11. Your proxy credentials and site login secrets shouldn't sit in plaintext JSON. Hollow seals them with XChaCha20-Poly1305 authenticated encryption tied to macOS Keychain—write-only across both HTTP and MCP.
12. Want to hand a warmed client profile to a teammate without risking a raw-IP launch? Export a portable `.zip` archive in Hollow. Proxied archives automatically enforce `Proxy Required` on import.
13. 30 real-world desktop & mobile crowd blueprints across Chrome 157/158 and Edge 157/158—or type your own custom WebGL vendor, ANGLE renderer, CPU cores, RAM, and screen dimensions.
14. Headless Playwright gets blocked because it *looks* like headless Playwright. Drive real headful Chrome profiles through Hollow's stateful CDP session API or `hollow-mcp` instead.
15. Built-in Human Gates (`awaiting_human`): when an autonomous browser agent hits 2FA or a consequential checkout step, Hollow pauses cleanly, lets you review & approve with an operator note, and resumes without killing the browser session.
16. **Poll:** How many isolated browser profiles do you run weekly? `1–10` / `11–50` / `50–200` / `200+ (fleet)`. (Drop what you're paying per month below 👇)
17. **Poll:** Biggest headache with your current anti-detect browser? `Monthly price / profile caps` / `Inconsistent profiles` / `Weak API / AI automation` / `Cloud privacy concerns`.
18. A German SOCKS5 proxy paired with an `Australia/Sydney` timezone and `en-AU` `Accept-Language` is an inconsistent profile. Hollow's reusable Geo Identities lock timezone, GPS, locale, and proxy country together.
19. Need to run the same task across 10 isolated profiles with staggered launch jitter and unique-egress-IP enforcement? One `POST /batches` call in Hollow handles the whole fleet.
20. Early access for Hollow is open. Local-first Rust + SwiftUI anti-detect workspace. Unlimited profiles. 10-gate coherence auditor. 68 MCP tools. Free developer preview (planned US\$9.99/mo). → `hollowbrowser.com/#availability`
