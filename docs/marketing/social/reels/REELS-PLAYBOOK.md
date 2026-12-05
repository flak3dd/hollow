# Hollow Browser — Instagram Reels Production Pack (6 Major Features)

All 6 Reels are rendered to Instagram's optimal vertical spec (**`1080×1920` 9:16, 30 fps, H.264 High Level 4.1, `yuv420p`, AAC 48 kHz stereo 192 kbps, `movflags +faststart`**), with all typography, real-usage crops, and proof badges framed inside Instagram's safe zone (`y: 170–1540`).

Each Reel uses **real usage recordings** from Hollow (`Hollow.app` + isolated Chromium + live `hollow-api` output), edited into a 5-beat mobile-readable flow:
1. **0.0–2.4s:** Scroll-stopping Hook & Feature Card (also exported as matching `*-cover.png`)
2. **2.4–6.5s:** Zoomed Left Pane (`Hollow.app` real UI interaction, phone-readable `924×960`)
3. **6.5–10.9s:** Zoomed Right Pane (`Isolated Browser` / live execution close-up, `924×960`)
4. **10.9–14.6s:** Full Dual-Pane Verified Proof View (`960×540` + metric badges)
5. **14.6–16.6s:** Branded Outro CTA (`hollowbrowser.com`)

---

## Reel 1 — Autonomous Local AI Profile Agent & Signal Verification
- **Video:** [`reel-01-local-ai-agent.mp4`](./reel-01-local-ai-agent.mp4)
- **Grid Cover:** [`reel-01-local-ai-agent-cover.png`](./reel-01-local-ai-agent-cover.png)
- **Real Usage Footage:** `hollow-agent-demo.mp4` (`Local Ollama Vision qwen2.5-vl:32b` driving isolated Chromium over Berlin SOCKS5h and verifying UA, WebGL RTX 3060, timezone, seed, and WebRTC)
- **Instagram Caption:**
  > Run local AI agents inside isolated browser profiles — without sending credentials to the model.
  >
  > Here's Hollow running Local Ollama Vision directly inside a Berlin SOCKS5h profile: navigating, extracting via vision, verifying 5/5 runtime signals, and recording a local completion proof.
  >
  > Local-first for macOS → hollowbrowser.com (link in bio)
  >
  > #HollowBrowser #AIAgents #LocalAI #Ollama #BrowserAutomation #DevTools #macOS #MCP

---

## Reel 2 — Encrypted Secret Vault & LLM-Blind Login + Human 2FA Gate
- **Video:** [`reel-02-vault-blind-login-2fa.mp4`](./reel-02-vault-blind-login-2fa.mp4)
- **Grid Cover:** [`reel-02-vault-blind-login-2fa-cover.png`](./reel-02-vault-blind-login-2fa-cover.png)
- **Real Usage Footage:** `hollow-login-demo.mp4` (`XChaCha20-Poly1305` vault injecting `{{secret:portal_email}}` and `{{secret:portal_pass}}` locally on exact origin match, cross-origin taint lock, pausing cleanly for human 2FA)
- **Instagram Caption:**
  > Stop pasting passwords into AI agent prompts.
  >
  > Hollow's encrypted XChaCha20 vault resolves `{{secret:...}}` placeholders locally inside `hollow-api` only on exact origin match — keeping the LLM completely blind to plaintext while pausing cleanly whenever 2FA needs a human.
  >
  > Built local-first for macOS → hollowbrowser.com
  >
  > #HollowBrowser #AISecurity #BrowserAgents #ZeroTrust #DevSecOps #macOS #Automation

---

## Reel 3 — Multi-Model & Local Provider Hub (Zero Vendor Lock-In)
- **Video:** [`reel-03-multi-model-hub.mp4`](./reel-03-multi-model-hub.mp4)
- **Grid Cover:** [`reel-03-multi-model-hub-cover.png`](./reel-03-multi-model-hub-cover.png)
- **Real Usage Footage:** `hollow-model-hub-demo.mp4` (1-click switching across Local Ollama Vision `$0/token`, LM Studio local vision with live `HTTP 200 · 48ms` health check, OpenRouter Sonnet, and macOS Keychain-backed Browser Use Cloud V4)
- **Instagram Caption:**
  > Bring any LLM. Zero vendor lock-in.
  >
  > Switch in one click between local $0/token Ollama or LM Studio endpoints, OpenRouter, or Keychain-backed Cloud V4. API keys are sealed write-only at rest and never echoed back to the UI or logs.
  >
  > Plus 76 native local MCP tools for Claude Code, Cursor & Codex → hollowbrowser.com
  >
  > #HollowBrowser #LocalLLM #LMStudio #Ollama #OpenRouter #MCP #AIWorkflow #DeveloperTools

---

## Reel 4 — Background Durable Recipes & Structured JSON Extraction
- **Video:** [`reel-04-background-agent-recipes.mp4`](./reel-04-background-agent-recipes.mp4)
- **Grid Cover:** [`reel-04-background-agent-recipes-cover.png`](./reel-04-background-agent-recipes-cover.png)
- **Real Usage Footage:** `hollow-profile-agent-demo.mp4` (1-click recipe execution with max-step budgets, live streamed activity, 24-item structured JSON extraction via DOM accessibility tree, and persistent 1-click prompt history surviving tab switches)
- **Instagram Caption:**
  > Repeatable browser workflows that don't die when you switch tabs.
  >
  > Pick a 1-click recipe, set step budgets & completion proofs, and stream structured JSON straight out of an isolated profile — persisted locally inside `hollow-api` across restarts.
  >
  > Try Hollow on macOS → hollowbrowser.com
  >
  > #HollowBrowser #WebAutomation #AIAgents #Scraping #JSON #Productivity #macOSApps

---

## Reel 5 — 10-Gate Coherence Audit, 1-Click Quick Fix & Live Proxy Probe
- **Video:** [`reel-05-coherence-audit-proxy-verify.mp4`](./reel-05-coherence-audit-proxy-verify.mp4)
- **Grid Cover:** [`reel-05-coherence-audit-proxy-verify-cover.png`](./reel-05-coherence-audit-proxy-verify-cover.png)
- **Real Usage Footage:** Live trace captured directly from `hollow-api` (`GET /profiles/{id}/coherence` → `11.0 VETO` → `POST /coherence/fix` repairing 8 settings to `76.6 READY` + `POST /proxies/{id}/test` catching `HTTP 407 Auth Failed` before launch and verifying live exit IP & country)
- **Instagram Caption:**
  > A raw TCP ping doesn't prove your proxy works — and a mismatched browser config breaks before your first click.
  >
  > Hollow audits every profile across 10 multiplicative coherence gates, repairs broken settings in one click (`11.0 VETO → 76.6 READY`), and tests real proxy credentials, CONNECT/SOCKS5 tunnels, and live exit geo before launch.
  >
  > Download Hollow Anti-Detect Browser for macOS → hollowbrowser.com
  >
  > #HollowBrowser #AntiDetectBrowser #AntiDetect #ProxyTesting #BrowserIsolation #FingerprintProtection #macOS

---

## Reel 6 — Real Anti-Detect Fingerprint Stack & Leak-Proof Local Profiles
- **Video:** [`reel-06-antidetect-fingerprint-stack.mp4`](./reel-06-antidetect-fingerprint-stack.mp4)
- **Grid Cover:** [`reel-06-antidetect-fingerprint-stack-cover.png`](./reel-06-antidetect-fingerprint-stack-cover.png)
- **Real Usage Footage:** `hollow-agent-demo.mp4` (`BrowserLeaks · WebGL & Signal Probe · 5/5 ALIGNED` — OS/UA/Client Hints parity, `ANGLE RTX 3060`, deterministic 64-bit Canvas/Audio/ClientRects noise seeds, `SOCKS5h Remote DNS`, and `WebRTC UDP Blocked`)
- **Instagram Caption:**
  > Real anti-detect — verified live, 100% local on your Mac.
  >
  > Every Hollow profile ships with coherent OS, User-Agent, WebGL GPU, CPU/RAM & viewport signals, deterministic 64-bit Canvas/Audio/ClientRects seeds, SOCKS5h remote DNS, and WebRTC UDP blocking — with zero cloud profile sync.
  >
  > Download Hollow Anti-Detect Browser → hollowbrowser.com (link in bio)
  >
  > #HollowBrowser #AntiDetectBrowser #AntiDetect #FingerprintProtection #MultiAccount #PrivacyTech #macOS #DevTools
