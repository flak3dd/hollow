# Hollow Browser — Marketing Feature List

> Grounded in the current codebase: 11 Rust crates, ~1,000 tests, Swift macOS app,
> 70 MCP tools, real-Chrome e2e suite. Everything below ships today except where
> marked "Phase 1+".

## One-liner positioning

**"Every profile, its own world — a local-first anti-detect browser with a built-in
AI agent, one flat price."**

---

## 🏰 Isolation & Identity

- **Unlimited local profiles** — each with its own user-data directory, cookie jar,
  cache, and CDP port; profiles share zero state
- **Branded browser windows** — every profile runs its own APFS-cloned, renamed
  copy of the browser, so the menu bar, Dock, ⌘-Tab and Force Quit all read as
  the *profile's* name, not "Chrome"
- **Hardware-coherent fingerprints** — per-profile CPU cores
  (`hardwareConcurrency`), RAM (`deviceMemory`), WebGL vendor/renderer, screen
  bounds, and logical/mobile touch emulation
- **Crowd-blending or custom User-Agents** — automatic high-entropy Client Hints
  (`Sec-CH-UA`, `platformVersion`, architecture, model) derived from the UA so
  headers and navigator can never contradict each other
- **Reusable Geo Identities** — attachable timezone/coordinates/language entities
  shared across profiles; identity is its own entity, invented once, used everywhere
- **Persistent entropy seeds** — a 64-bit `noiseSeed` drives repeatable Canvas 2D,
  Web Audio, DOM ClientRects, and MediaDevices spoofing across pages,
  cross-origin iframes, and Web Workers, with native
  `Function.prototype.toString` cloaking

## 🛡️ The 10-Gate Coherence Auditor (unique differentiator)

- **Pre-flight coherence gate** audits ~27 live browser signals across 10
  deterministic gates *before a window even opens* — GPU vs UA, Client Hints vs
  UA, platform vs UA, headless brands, software renderer, and more
- **One-click Quick Fix** — align Accept-Language, timezone and locale to the
  attached Geo Identity automatically
- **Stable check IDs + severities** — CI-friendly: exit code 0/1, JSON report,
  `hollow-validator` CLI attaches to any running profile
- **Aggregate Trust Matrix** — ready/caution/veto scoring across four pillars
  (static coherence, jar forensics, proxy/geo trust, storage maturity) with
  remediation reason codes

## 🌐 Network & Routing

- **Per-profile proxying** — HTTP CONNECT and **SOCKS5h with remote DNS** (no DNS
  leak), each profile behind its own locked local endpoint
- **Proxy Required leak guard** — a profile that was ever proxied refuses to
  launch direct without explicit consent
- **Live route locking** — egress IP observation, connection checks, and geo
  expectations per route
- **WebRTC & QUIC suppression** — UDP paths Chrome opens itself are closed on the
  command line, so the real IP can't leak beside a proxied session

## 🍪 Accounts & Cookies

- **Encrypted offline cookie staging** — drop Netscape `cookies.txt` or JSON onto
  a stopped profile; hydration happens natively via CDP the second the browser
  launches — zero extensions, zero pre-visit footprint
- **Line-by-line validation & live pruning** — refused lines reported, stale/WAF
  purge tokens selectively cleared on egress change
- **Write-only Secret Vault** — passwords and **TOTP seeds stored once, never
  echoed back** over HTTP or MCP; live RFC 6238 2FA code generation via
  `{{secret:alias.totp}}` handles
- **Blind logins for the AI agent** — the model executes credentials without
  ever seeing them

## 🤖 Built-in AI Agent (the headline act)

- **A task in words, a browser driven to finish it** — observe → decide → act
  loop with any OpenAI-compatible endpoint: OpenAI, Anthropic-via-proxy, **or
  fully local** (Ollama, LM Studio, vLLM)
- **Free, local, unlimited agent runs** — no per-task cloud tax (vs. competitors
  who paywall automation)
- **Risk-tiered graduated autonomy** — closure tiers (`auto`/`skim`/`human_gate`),
  high-stakes action detection ("pay now", "place order"), sandboxed uploads,
  and navigation taint policies after secret use
- **Completion proofs** — declarative URL/DOM/cookie/schema assertions; the
  agent **self-corrects** when a proof fails
- **Human-in-the-loop 2FA pause/resume** — the agent pauses, you approve, it
  continues
- **Fleet batch orchestration** — multi-profile map/reduce batches with bounded
  concurrency, idempotency keys, and staggered launches
- **Schedules, playbooks & recipes** — recurring runs and recorded, replayable
  manoeuvre sequences
- **E2EE agent memory cloud** — episodic/procedural/semantic memories distilled
  per profile, encrypted end-to-end, recalled to converge repeat tasks
- **Mirrored agent cockpit** — live streamed viewport + manoeuvre stream; the
  in-page agent bar lets you dispatch a task from the page you're already
  looking at
- **Zero-Friction Co-Pilot shared control** — yield/resume mid-run, nudges, and
  mid-run note injection

## 🔐 Privacy & Security Engineering

- **Local-first** — no account required, no telemetry, everything on your machine
- **Authenticated encryption at rest** — XChaCha20-Poly1305 with row-bound AAD
  (ciphertext can't be lifted from one row to another); macOS Keychain key
  storage by default, file/env fallbacks
- **Loopback API hardening** — bearer tokens in 0600 files (never in argv or
  env), DNS-rebinding `Host` checks, duplicate-header refusal, cross-origin
  exchange blocking, rate limits
- **No page-world agent bridge** — visited sites can never trigger tasks or read
  prompts from page DOM

## 🖥️ Five front ends, one service layer

- **Native macOS app (SwiftUI)** — workspace overview, inspector lenses, command
  palette, themed windows
- **HTML control panel** — zero build, self-contained, themeable
- **MCP server (stdio)** — **70 native tools** for Claude, Cursor, and any MCP
  client: "give Claude Code a real browser"
- **Loopback REST API** + Python/Node-friendly JSON
- **Thin `hollow` CLI** — scriptable `profiles launch/stop`, `cookies list`,
  `health`

## 💰 Pricing & platform story

- **One flat subscription — US$9.99/month, unlimited local profiles** (vs.
  $149+/mo cloud suites with profile caps)
- **Rust + SwiftUI native performance** — no Electron
- macOS today; Windows client in development
- *Roadmap (internal):* engine-level fingerprinting via the Hollow engine fork
  (Phase 1+ — spec contract already merged)

---

## Suggested headline claims (proof-pointed)

| Claim | Proof |
|---|---|
| "The only anti-detect browser with a **built-in free AI agent**" | Agent stack ships locally; competitors paywall it |
| "**10 gates** before a window opens" | `docs/validator-checks.md`, stable check ids, CLI |
| "**70 MCP tools** — give your AI a real browser" | `hollow-mcp` stdio server |
| "Your agent logs in **without ever seeing your password**" | Write-only vault + TOTP handles |
| "Unlimited profiles. **$9.99 flat.** No cloud tax." | vs. Donut (automation paywalled) & cloud suites |

## Honesty guardrails for copy

The README is explicit: say **"diagnostic consistency validator"** and
**"coherence audit"**, not "guaranteed undetectable" — adversarial anti-bot
bypass guarantees are deliberately out of scope. Never claim:

- "Undetectable" / "guaranteed bypass" — say "coherent", "audited",
  "validated"
- "Anonymous" — say "isolated", "profile-separated"
- "Cloud-secure" — the story is *local-first*, which is stronger and true
