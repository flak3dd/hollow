``# Hollow — Detailed Customer Guide

> The companion to the Simplified User Guide. Where that document gets you
> running in 60 seconds, this one explains **how everything works, where it
> lives, and how to drive it programmatically** — for customers who want the
> technical detail.

## Contents

1. [System requirements](#1-system-requirements)
2. [Installation & first run](#2-installation--first-run)
3. [The data directory](#3-the-data-directory)
4. [Core concepts](#4-core-concepts)
5. [The five front ends](#5-the-five-front-ends)
6. [HTTP API reference](#6-http-api-reference)
7. [MCP integration](#7-mcp-integration)
8. [The `hollow` CLI](#8-the-hollow-cli)
9. [The AI agent](#9-the-ai-agent)
10. [Autonomy, approvals & proofs](#10-autonomy-approvals--proofs)
11. [Fleets, schedules & playbooks](#11-fleets-schedules--playbooks)
12. [Agent memory](#12-agent-memory)
13. [The coherence validator](#13-the-coherence-validator)
14. [Security model](#14-security-model)
15. [Themed browsers & engines](#15-themed-browsers--engines)
16. [Cloud sync](#16-cloud-sync)
17. [Troubleshooting & FAQ](#17-troubleshooting--faq)

---

## 1. System requirements

| Requirement | Detail |
|---|---|
| OS | macOS 13+ (Apple Silicon or Intel) |
| Browser engine | Any installed Chromium browser for unthemed launches; **Chrome for Testing** pinned for themed launches |
| AI agent (optional) | Any OpenAI-compatible endpoint — local (Ollama `http://127.0.0.1:11434/v1`, LM Studio `http://127.0.0.1:1234/v1`) or hosted (OpenAI, OpenRouter, Anthropic via proxy) |
| Disk | ~300 MB per vendored engine + per-profile browser data |
| Network | Loopback only for the API; outbound only through your proxies |

Hollow is **local-first**: no account, no telemetry, no cloud dependency.

---

## 2. Installation & first run

### From the repository (developer install)

```bash
# 1. Build the workspace
cargo build --workspace --release

# 2. Choose a data directory — every binary requires it
export HOLLOW_DATA_DIR=~/.local/share/hollow

# 3. (Optional, for themed browsers) pin a Chrome for Testing engine
HOLLOW_DATA_DIR="$HOLLOW_DATA_DIR" ./scripts/fetch-engine.sh
#    or clone an installed copy: ./scripts/fetch-engine.sh --from-local

# 4. Start the local API (serves the control panel too)
cargo run -p hollow-api --bin hollow-api

# 5. Or serve the MCP tools over stdio instead
cargo run -p hollow-api --bin hollow-mcp
```

On first start Hollow creates the data directory, generates the master key
(macOS keychain when the login keychain is unlocked, otherwise a `0600` file),
and mints the API token.

### Environment variables

| Variable | Used by | Meaning |
|---|---|---|
| `HOLLOW_DATA_DIR` | all binaries | **Required.** Where Hollow stores everything. No default on purpose: a default in one place and not another would let a tool report success into a directory nothing reads. |
| `HOLLOW_API_PORT` | `hollow-api`, `hollow` CLI | HTTP port; default `8787` |
| `HOLLOW_MASTER_KEY` | store | Last-resort master key source for CI/scripted installs; consulted after keychain and key file |
| `HOLLOW_AGENT_BASE_URL` / `HOLLOW_AGENT_MODEL` / `HOLLOW_AGENT_API_KEY` | agent runner | Override the active endpoint for scripted runs without editing `agent.json` |

### First launch of Hollow.app

If macOS warns about an unsigned preview, Control-click `Hollow.app` →
**Open**. The app embeds and manages the same local server the CLI starts —
you do not run both.

---

## 3. The data directory

Everything Hollow owns lives under one root (`HOLLOW_DATA_DIR`):

```
<data_root>/
  hollow.db            SQLite database: profiles, proxies, identities, tasks, memory
  hollow.db-wal/-shm   SQLite write-ahead log
  master.key           0600; key file fallback (keychain preferred on macOS)
  api.token            0600; 64-hex-char bearer token for the HTTP API
  agent.json           0600; AI endpoint configuration (local endpoints, active model)
  appearance.json      Panel/browser skin (closed enums only)
  browser-theme/       Generated Chrome theme extension
  engines/<version>/   Pinned Chrome for Testing builds; `engines/current` is the pin
  branded/<profile>/   Per-profile renamed browser copy (APFS clone where allowed)
  profiles/<uuid>/
    manifest.json      Versioned profile manifest (the only file Hollow owns here)
    fingerprint.json   Engine-level fingerprint spec (v1 contract)
    data/              The browser's --user-data-dir (treated as opaque)
  task-uploads/        Sandbox for agent file uploads — paths outside it are refused
  locks/               Launch locks & liveness rows
```

**Delete a profile in the UI, not the filesystem** — the manifest, branded copy,
engine data, and database row are removed in a safe order. Reaching into
`profiles/<uuid>/data/` by hand is how profile state gets corrupted.

---

## 4. Core concepts

### Profiles

A profile is a **complete, isolated browser**: its own user-data directory
(cookies, cache, local storage), its own CDP debug port, its own proxy, its
own fingerprint (User-Agent, Client Hints, GPU, screen, CPU/RAM, noise
seeds), and — when themed — its own renamed browser copy so the Dock and
menu bar read the profile's name. Profiles share nothing.

### Geo Identities

A reusable bundle of timezone, coordinates, and language. Identity is a
**separate entity attachable to profiles**: invent a coherent identity once,
reuse it across many profiles. `auto_adjust_from_proxy_geo` aligns a profile's
locale to its proxy's country automatically.

### Proxies

Per-profile HTTP CONNECT or **SOCKS5h (remote DNS)**. Each launch spins the
profile's own local endpoint, so upstream credentials never touch the browser
process. **Proxy Required** is a leak guard: a profile that was ever proxied
refuses to launch direct without explicit consent. WebRTC UDP and QUIC are
disabled on proxied launches so the real IP cannot leak beside proxied traffic.

### The Secret Vault

Write-only storage for site credentials and **TOTP seeds**. Sealed with
XChaCha20-Poly1305 bound to the row (ciphertext cannot be copied between
rows), backed by the macOS keychain master key. Values are referenced by
handles in task text:

```
{{secret:alias.username}}  {{secret:alias.password}}  {{secret:alias.totp}}
```

`.totp` handles generate live RFC 6238 six-digit codes, so the agent can
complete 2FA without the secret ever being shown. Passwords and seeds are
never echoed back over HTTP or MCP — API responses only report presence.

### Cookie jars

Import Netscape `cookies.txt` or JSON jars onto a **stopped** profile. Cookies
are encrypted at rest and staged offline; hydration happens through native CDP
at launch, before any page loads — no extensions, no pre-visit footprint.
`Purge WAF Cookies` selectively clears stale Cloudflare/Akamai challenge
tokens after a route change without logging you out.

---

## 5. The five front ends

One service layer (`hollow-api`), five ways to reach it:

| Front end | How | Auth |
|---|---|---|
| **HollowApp** | Native SwiftUI macOS app | Embedded server, panel session |
| **Control panel** | `http://127.0.0.1:8787/` — single self-contained page | Token paste or ephemeral panel session (`/panel/bootstrap` → `/panel/exchange`) |
| **HTTP API** | REST over loopback | `Authorization: Bearer <api.token>` |
| **MCP server** | `hollow-mcp` over stdio | Local process; 76 tools |
| **`hollow` CLI** | Thin argv client | Reads `api.token` from the data directory |

### Authentication model (why it is shaped this way)

- The token is 64 random hex chars in a `0600` file — a web page cannot read
  it, and it is never placed in argv or the environment, because both leak to
  anything that can list processes.
- The server rejects DNS-rebinding `Host` headers, duplicate `Host` or
  `Authorization` headers, and cross-origin exchanges, and rate-limits
  callers. A page at `evil.com` that resolves to `127.0.0.1` gets a `403`
  before the token is even considered.
- Rejections return the bare body `forbidden` — naming the failed check
  would hand a prober a map of what to try next.
- Honest limit: malware already running as your user can read the token file.
  The token defends against other local processes and against web pages, not
  against code with your privileges.

---

## 6. HTTP API reference

All routes on loopback (`127.0.0.1:$HOLLOW_API_PORT`). Every request needs
the bearer token unless noted.

### Health, auth, appearance

| Method & route | Purpose |
|---|---|
| `GET /healthz` | Liveness probe |
| `POST /panel/bootstrap` → `POST /panel/exchange` | Mint an ephemeral panel session token |
| `GET/POST /auth/tokens`, `DELETE /auth/tokens/{id}` | Scoped session token management |
| `GET/PUT /appearance` | The closed-enum skin (theme/accent/radius/density) |

### Profiles, proxies, identities

| Method & route | Purpose |
|---|---|
| `GET/POST /profiles`, `GET/PUT/DELETE /profiles/{id}` | Profile CRUD (settings are atomic per update) |
| `GET /profiles/{id}/route` | Observed egress IP / geo route status |
| `POST /profiles/{id}/launch`, `POST /profiles/{id}/stop` | Lifecycle (launch starts the profile's proxy first) |
| `GET /profiles/{id}/tabs` | Live tabs of a running profile |
| `GET/POST /proxies`, `POST /proxies/{id}/test`, `POST /proxies/test` | Proxy CRUD + connection check (exit IP, country, latency, UDP) |
| `GET/POST /identities`, `GET/PUT/DELETE /identities/{id}` | Geo identity CRUD |
| `POST /profiles/{id}/lifecycle` | Lifecycle state transitions |

### Fingerprint & coherence

| Method & route | Purpose |
|---|---|
| `POST /profiles/{id}/fingerprint` | Live fingerprint inspection |
| `GET /profiles/{id}/coherence` | The 10-gate coherence report |
| `GET /profiles/{id}/coherence/history` | Report history |
| `POST /profiles/{id}/coherence/fix` | Quick Fix: align locale/timezone/language to the route |

### Cookies & archives

| Method & route | Purpose |
|---|---|
| `GET /profiles/{id}/cookies`, `POST /profiles/{id}/cookies/import` | List / stage-import Netscape or JSON jars |
| `POST /profiles/{id}/cookies/delete`, `POST /profiles/{id}/cookies/purge-waf` | Selective delete / WAF token purge |
| `POST /profiles/{id}/cookies/export` | Export the live jar |
| `GET /profiles/{id}/export`, `POST /archives/inspect`, `POST /archives/import` | Portable `.zip` profile archives |

### Sessions (manual CDP automation)

| Method & route | Purpose |
|---|---|
| `POST /profiles/{id}/sessions`, `GET /sessions`, `GET /sessions/{sid}` | Observe/act sessions over CDP |
| `POST /sessions/{sid}/observe` / `act` | Snapshot the page / execute a verb (click, fill, …) |
| `GET /sessions/{sid}/network/entries` | Observed network entries |
| `POST /sessions/{sid}/record/start|stop` | Session recording |

### Vault

| Method & route | Purpose |
|---|---|
| `GET/POST /vault/secrets`, `PUT/DELETE /vault/secrets/{id}` | Write-only secret CRUD (values never echoed) |

---

## 7. MCP integration

`hollow-mcp` exposes **76 tools** over stdio for Claude Desktop, Claude Code,
Cursor, and any MCP client — covering profiles, proxies, identities, cookies,
appearance, launches, sessions, tasks, agent config, playbooks, batches,
schedules, vault, and archives. The Agents hub in HollowApp shows a pre-filled
configuration snippet; the minimal shape is:

```json
{
  "mcpServers": {
    "hollow": {
      "command": "/path/to/hollow-mcp",
      "env": { "HOLLOW_DATA_DIR": "/Users/you/.local/share/hollow" }
    }
  }
}
```

Because the MCP server is a local process started by your client, it holds the
same privileges as `hollow-api` itself — no extra token is needed.

---

## 8. The `hollow` CLI

A thin HTTP client for a running `hollow-api` (it embeds no service rules —
it reads `HOLLOW_DATA_DIR` + `api.token` and issues bearer requests):

```bash
export HOLLOW_DATA_DIR=~/.local/share/hollow
cargo run -p hollow-api --bin hollow -- health
cargo run -p hollow-api --bin hollow -- profiles list
cargo run -p hollow-api --bin hollow -- profiles launch <id> --themed
cargo run -p hollow-api --bin hollow -- cookies list <profile-id>
```

Exit status is non-zero on HTTP errors, so it composes with shell scripts and
CI.

---

## 9. The AI agent

The agent runs a task **in words** inside a profile's browser:
observe → decide → act, one action at a time, until the task finishes or the
step budget runs out. It works with any OpenAI-compatible chat-completions
endpoint; local models (Ollama, LM Studio, vLLM) are first-class.

### Endpoint configuration

- **Agents hub** in HollowApp: manage named local endpoints (name, base URL,
  model, optional API key), pick the active one, and **Test endpoint** — the
  `/agent/config/health` probe captures HTTP status, content type, and a body
  preview right in the live SSE stream when something breaks.
- Config lives in `<data_root>/agent.json` (mode 0600). API keys are stored
  write-only: views report only whether one is present.
- `HOLLOW_AGENT_*` environment variables override the active endpoint for
  scripted runs.

### Starting a task

From HollowApp (Profile → Agent), HTTP `POST /profiles/{id}/task`, or MCP
`run_task`. The profile's browser is started if it is not already running —
one call whether the profile is stopped or not. Every step records the
model's decision and its outcome; the step list is the whole truth of what
the model did. Runs are owned by the `hollow-api` process: closing the UI
does not cancel them, but quitting the API does (no mid-run resume).

### Task specification (the full field set)

| Field | Type | Meaning |
|---|---|---|
| `task` | string | The task, in words (≤ 4096 bytes). May reference `{{secret:…}}` handles |
| `url` | string? | Where to start; omitted means "wherever the browser is now" |
| `max_steps` | u32? | Step budget. Default 24, hard cap 64 |
| `credentials` | list | Legacy inline site credentials (prefer vault handles) |
| `closure_tier` | enum | `auto` (default — machine-provable completion finishes directly), `skim` (operator digest), `human_gate` (explicit `POST /tasks/{id}/resume` before consequential steps or closure) |
| `human_timeout_secs` / `human_timeout_policy` | | Lease for `awaiting_human` states; `detach_keep_browser` (default, keeps a live 2FA session alive) or `stop_browser` |
| `navigation_policy` | object? | Host allowlist + post-secret navigation taint policy |
| `input_realism` | enum | `instant` or `natural_seeded` pointer/typing cadence |
| `proofs` | list | Declarative world-truth assertions (URL contains, DOM selector, cookie presence, ResultJson schema) checked before `verifying → done` |
| `claim_schema` | JSON schema? | Enables Read≠Act isolated claim extraction from untrusted page text |
| `require_action_approval` | bool | Pause before each mutating action for inline approval (default `false`) |
| `target_tab_id` | string? | Attach to a specific CDP target instead of auto-detecting the focused tab |
| `selected_text` / `scope_selector` / `pinned_locator` / `vision_clip` | | In-page selection snippet, DOM subtree scope (`⌥Click`), pinned locator, viewport crop (`⌘⇧E`) |
| `idempotency_key` | string? | Prevents duplicate task spawns across retries |

### Live control during a run

| Route | Purpose |
|---|---|
| `GET /tasks`, `GET /tasks/{id}`, `GET /tasks/{id}/events` | Observe steps over SSE |
| `POST /tasks/{id}/cancel` | Cancel |
| `POST /tasks/{id}/yield` | Zero-Friction Co-Pilot: hand control to you mid-run |
| `POST /tasks/{id}/resume` | Resume after a human gate (2FA, confirmation) |
| `POST /tasks/{id}/nudge` | Inject a mid-run operator note (`#12`) |
| `GET /profiles/{id}/agent-mirror` | Mirrored cockpit: live viewport frames + manoeuvre focus coordinates |
| `POST /agent/overlay-run` | Start a task from the in-page agent bar itself |

The agent bar is the in-page task field (`crates/gateway/src/overlay.js`):
run a task from the page you are already looking at. Untrusted pages never
receive a page-world bridge — tasks can only be started from authenticated
callers.

---

## 10. Autonomy, approvals & proofs

Three independent knobs decide how much control you hand over:

1. **Closure tier** — `auto` for fully unattended, `human_gate` when you want
   to confirm consequential steps or final closure yourself.
2. **`require_action_approval`** — per-action approval pauses (off by default).
3. **Risk classification (always on)** — every decision is classified along
   `SinkReversibility × Taint`. Uploads are sandboxed to `task-uploads/`;
   cross-host navigation after secret use and high-stakes sink phrases
   ("pay now", "place order", "delete account", …) escalate to
   `HighStakesCommit` and pause for you when the closure tier says they must.

**The unattended recipe:** vault the site's credentials **and TOTP**, stage
cookies so login is already solved, dispatch with `closure_tier: "auto"` and
`proofs` for self-verification. The agent then gets past login walls on its
own and finishes without asking.

**Proofs** are the better replacement for human verification: assert the URL,
a DOM selector, a cookie, or a `ResultJson` shape, and the agent
self-corrects when a proof fails instead of failing the task.

---

## 11. Fleets, schedules & playbooks

- **Batches** (`POST /batches`): multi-profile map/reduce orchestration with
  bounded concurrency, per-partition idempotency keys
  (`{batch_id}:{profile_id}`), proxy-required preflight, and staggered
  launches. Events stream at `GET /batches/{id}/events`; cancel anytime.
- **Schedules** (`/agent/schedules`): recurring task dispatch with run history
  (`/agent/schedules/{id}/runs`) and active-state control.
- **Playbooks** (`/playbooks`): recorded, replayable manoeuvre sequences —
  deterministic steps the agent can invoke mid-task (`InvokePlaybook`). The
  Demonstration-to-Playbook recorder lives under session recording; healed
  selectors can be promoted (`promote-heals`) so a recording survives site
  updates.
- **Budget** (`/agent/budget`): cap token/cost exposure across runs.

---

## 12. Agent memory

The E2EE memory cloud stores per-account **episodic, procedural, and
semantic** memories distilled from completed runs (`domain_fact`,
`operator_rule`, and similar). Frequently recalled, high-success memories
rank higher during hot-path step grounding, so repeat and related tasks
converge instead of starting cold. Manage via `/agent/memory` (list, env,
sync, clear, per-item) — synced end-to-end encrypted, so the server stores
ciphertext only.

---

## 13. The coherence validator

The diagnostic consistency validator audits a live profile's environment
across **10 deterministic gates** — GPU vs User-Agent, Client Hints vs UA,
platform vs UA, headless brands, software renderer, timezone vs IP, locale
vs Accept-Language, and more (~27 live signals collected). It is a
**pre-flight gate**: run it before opening a window, fix what it finds with
**Quick Fix Config**, and re-run.

- In HollowApp: profile → **Fingerprint** tab → **Run Check**.
- Over HTTP: `GET /profiles/{id}/coherence` (JSON report),
  `POST /profiles/{id}/coherence/fix` (one-click alignment).
- CLI: `hollow-validator` attaches to a running profile's debug port, prints
  the `Report` JSON on stdout, exits `0` if coherent, `1` otherwise.
  Expectation JSON fields: `host_os`, `headless_expected`,
  `software_gpu_expected`.

Check ids and severities are stable and catalogued in
`docs/validator-checks.md` (e.g. `os.platform_ua_mismatch` fatal,
`gpu.software_renderer` fatal unless expected). The validator **reports** —
it does not spoof: adversarial bypass guarantees are deliberately out of
scope, which is why the honest wording is "coherent and audited", never
"undetectable".

---

## 14. Security model

### Encryption at rest

- Proxy passwords, vault secrets, and staged cookies are sealed with
  **XChaCha20-Poly1305**, each ciphertext bound to its row by associated data —
  a password lifted out of one row cannot be pasted into another.
- The master key is sourced in a fixed order with **no hidden fallback**:
  macOS keychain (default when the login keychain is unlocked, seeded on
  first run) → `0600` key file (headless/portable fallback) →
  `HOLLOW_MASTER_KEY` (CI/scripts). Generating a second key behind your back
  would strand every sealed row, so the order is strict and failures are
  loud.
- Losing the key loses every stored password — the error says so rather than
  pretending otherwise. There is no re-derivation path.

### API surface

Loopback-only; bearer token in a `0600` file; DNS-rebinding `Host` checks;
duplicate-header refusal; cross-origin exchange blocking; rate limits; panel
session tokens minted through `/panel/bootstrap` → `/panel/exchange` and
never the master token itself.

### Agent trust boundaries

- **No page-world agent bridge**: untrusted pages and iframes never receive a
  CDP binding or injected prompt DOM — visited sites cannot start tasks.
- **Sandboxed uploads**: `upload_file` paths must resolve strictly inside
  `task-uploads/`, so prompt injection on a page can never attach
  `~/.ssh/*`.
- **Navigation taint**: after a secret is used, cross-host navigation can be
  escalated or refused per `navigation_policy`.
- **Read ≠ Act**: with `claim_schema`, claims extracted from untrusted page
text are isolated from the action the model takes on them.

The full threat analysis lives in `docs/adr/2026-09-30-threat-model.md`.

---

## 15. Themed browsers & engines

Two engine modes, neither downloaded implicitly:

- **System** (default) — drives an installed Chrome, Chromium, Brave, or
  Edge. Zero download, but drifts as you update the host browser.
- **Vendored** — a pinned Chrome for Testing build under
  `<data_root>/engines/<version>`, selected by the `engines/current` pin.
  Reproducible; required for themed windows.

Theming recolours Chrome through its native theme-extension table (frame,
toolbar, tab text, omnibox, new-tab page) — no page CSS, no CDP injection.
Chrome-branded builds ignore `--load-extension` (since 137), so a themed
launch requires an unbranded engine; `fetch-engine.sh` installs one. When
nothing is pinned, a themed launch fails with `no_vendored_engine` rather
than silently launching unthemed.

---

## 16. Cloud sync

Optional, end-to-end encrypted, and **off by default**:

- `POST /cloud-sync/generate-key` — create the E2EE key
- `GET /cloud-sync/status`, `PUT /cloud-sync/config` — status and configuration
- `POST /cloud-sync/push` / `pull` — sync profile data between devices
- `/cloud-sync/leases/{profile_id}` — team-style profile locking while a
  member uses it

With an end-to-end password the server stores only ciphertext.

---

## 17. Troubleshooting & FAQ

| Symptom | Cause & fix |
|---|---|
| `no_vendored_engine` on themed launch | No Chrome for Testing pinned. `HOLLOW_DATA_DIR=… ./scripts/fetch-engine.sh`, or Appearance → **Pin installed Chrome for Testing** |
| "profile requires a proxy before launching" | **Proxy Required** is on (the leak guard). Attach a working proxy, or consciously turn the guard off |
| Proxy `407` / credentials rejected | Re-enter credentials in Proxies and **Test proxy**; passwords are write-only so re-typing is expected |
| "Already running" on launch | Stop the profile first; a stale window or lock is cleaned by the stop path |
| Low coherence score | Fingerprint tab → **Quick Fix Config** → `⌘S`, then re-run the check |
| Agent endpoint test fails | Check base URL includes `/v1`, the model name is right, and local servers (Ollama/LM Studio) are running; the health probe shows the HTTP status and body preview |
| Agent pauses at `awaiting_human` | A human gate fired (2FA, high-stakes action). Complete it in the window and `POST /tasks/{id}/resume`; on timeout the browser is kept by default so the session survives |
| Task did not survive app quit | Runs are owned by the API process and intentionally do not persist across restarts |
| 2FA every run | Vault the TOTP seed (`{{secret:alias.totp}}`) or stage authenticated cookies so login is pre-solved |

### FAQ

**Does anything leave my Mac?** Only the traffic of a launched profile,
through the proxy you attached. The API binds to loopback; no telemetry,
no analytics, no account.

**Can the AI agent see my passwords?** No. Vault handles resolve at use
time and are never echoed back to the model's config views or API responses.

**What if my proxy changes country?** Re-run the coherence check; Quick Fix
realgns locale/timezone/language. WAF token purge clears stale challenge
cookies after route changes.

**Is it "undetectable"?** Hollow's guarantee is *coherence*: every signal
agrees, audited by 10 gates before a window opens. Adversarial bypass
guarantees are deliberately out of scope — honest wording matters.

**How do I move to a new Mac?** Export profiles as archives (stopped), copy
the zips, import. Archives contain live session cookies — keep them private.
