# Phase 5 — Browser Core (Minimal Chromium Fork)

**Weeks 10–22 · Lead: C++ (Chromium) engineer**

## Purpose

Carry only what must live in-browser: expose profile metadata to the daemon, host passive observers for WAF/DBSC/network telemetry, drive the existing stealth-masking surface, and render the HUD. Everything else stays in the Phase 3 daemon. The fork's defining constraint is **rebase-tax discipline** across the 2-week Chromium train.

## Entry gates

- Phase 3 daemon interface (Mojo/UDS contract) agreed.
- CI build job for browser-fork patches (Phase 2.5) live.

## 5.1 Fork strategy (rebase-tax discipline)

- Minimal, **additive, browser-process-only** patches to Chromium (primary). Never Blink DOM/V8 diagnostics patches.
- Target: rebase across 26 milestones/year in ≤ 5 engineer-days each.
- ≥ 60% of diagnostics live in the daemon (Phase 3); the fork only:
  1. Exposes profile metadata to the daemon.
  2. Carries the passive observers below.
  3. Drives stealth masking (existing anti-detect surface: canvas/audio/WebGL/font/TZ/UA).
- Track upstream rapidly (kernel ≤ 4 milestones behind; red > 8).
- Firefox/Gecko optional secondary via System-Principal observers.

## 5.2 Passive observers (native C++, zero renderer footprint)

- `content::WebContentsObserver` (`DidFinishNavigation`, `PrimaryPageChanged`) + `URLLoaderNetworkServiceObserver` for headers/status — captures cross-origin `x-amzn-waf-action` invisible to page JS.
- `network::mojom::CookieManager::AddGlobalChangeListener` — HttpOnly/WAF token state flips (`abck` `-1`→`0`, `cfclearance`) without touching `document.cookie`.
- `network::mojom::DeviceBoundSessionAccessObserver` + `DeviceBoundSessionManager` — DBSC registration/refresh awareness (Chrome 146+ Windows TPM, 147 macOS Secure Enclave; Edge; Google/Workspace default-on May 2026; Vercel; Electron 43 ignores it — our fork must not).
- **Never:** `Runtime.enable` / `Console.enable` CDP domains in live navigation (V8 serialization + timing side channel r² 0.35–0.80 detectable); no `Page.addScriptToEvaluateOnNewDocument`; no `Object.defineProperty` overrides in page context.
- **HUD:** native toolbar pill (`views::BubbleDialogDelegateView`) + privileged Mojo `WebUIController` side panel; strongly-typed Mojo structs; no Mojo interfaces exposed to content renderers (~12 KB per Remote/Receiver pair — keep one profile-level observer).

## 5.3 Passive WAF/challenge telemetry (live timeline, no DOM touching)

| Vendor | Observable signals |
|---|---|
| Cloudflare | `cf-mitigated: challenge`, `cf_clearance`, `_cfbm`, `chl_ray`, `precursor/` |
| Akamai | 403 GHost, 428 PoW, `abck` states, `bm`, `seccpt` `3`, `sbsd`, `/akam/` |
| DataDome | `x-datadome`, 403, datadome token rotation, `ct.captcha-delivery` |
| HUMAN | `px3` 6-min HMAC-UA-bound rotation, `_pxvid`, `_pxhd` |
| Imperva | `reese84` PoW, `__utmvc` RC4, `incapses_` |
| AWS WAF | 202+challenge / 405+captcha / 403; `aws-waf-token` ~300 s immunity |
| Kasada | `x-kpsdk-ct` |

- Fraud-SDK presence via CSP: `api.fpjs.io`, `fpjscdn.net`, `cdn.seondf.com`, `sardine.ai` loader → HUD badge "heavy tamper-detection site".
- **Boundary (documented ceiling):** enforced friction is observable; silent shadow scores (CF Enterprise 1–99, Akamai 0–100 log-only) and backend ML verdicts are NOT. Feed only what's observable into the matrix.

## 5.4 Testing

- CDP-bisection leak suite: zero page-visible leaks (`hasInconsistentTimingResolution` r² < 0.1).
- Fixture traffic replay: HUD parses all 7 WAF vendors correctly.
- Rebase drill on two consecutive Chrome trains, timed.

## 5.5 Exit criteria

1. Fork rebases on 2 consecutive Chrome trains in ≤ 5 days each.
2. Zero page-visible leaks on the CDP-bisection test suite.
3. Passive HUD correctly parses fixture traffic for all 7 WAF vendors.
4. DBSC observer fires on fixture Secure-Session-Registration domains.
5. Patch surface documented; every patch tagged `atlas:` for rebase tooling.
