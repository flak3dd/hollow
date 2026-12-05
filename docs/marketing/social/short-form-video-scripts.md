# Hollow Browser — Short-Form Vertical Video Scripts (TikTok · Reels · Shorts)

> **Format:** 9:16 vertical (`1080×1920`), `35s–45s`, visual cut every `2.5–3.5s`, bold burnt-in captions in Midnight Atlas white + `#7EF2D4` mint keyword highlights. Safe zone: keep text inside `y: 170–1540`.
> **Brand tokens (Midnight Atlas):** Deep Void `#060913` · Elevated Surface `#0C1224` (border `#22305A`) · Accent `#5B79F2 → #7C9CFF → #A3B8FF` · Live Mint `#7EF2D4` · Caution Amber `#F5B971` · Veto Coral `#F27474`. Type: Inter / SF Pro headlines, JetBrains Mono for telemetry pills.
> **Reusable clips that actually exist in the repo:**
> - `website/client/public/manus-storage/hollow-agent-demo.mp4`
> - `website/client/public/manus-storage/hollow-model-hub-demo.mp4`
> - `website/client/public/manus-storage/hollow-profile-agent-demo.mp4`
> - `website/client/public/manus-storage/hollow-login-demo.mp4`
> - `docs/marketing/recordings/hollow-agent-browser-live.mp4`, `hollow-agent-studio-live.mp4`, `hollow-ai-agent-capabilities-live.mp4`
> - Stills: `docs/marketing/screenshots/01-fleet-overview.png` … `12-light-mode-workspace.png`, plus `website/client/public/manus-storage/screen-*.webp`
> - Rendered 9:16 asset: `docs/marketing/social/reels/promo-06-refused-launch-gate-9x16.mp4` with cover `promo-06-refused-launch-gate-cover.png` (1080×1920)
> **Cover / end slate:** `docs/marketing/social/reels/promo-06-refused-launch-gate-cover.png` (1080×1920). The old `docs/marketing/social/assets/story-reel-cover-9x16.png` path was removed from the repo — do not reference it.

---

## ⚠️ Fact ledger — every number in these scripts has a code citation

Update this table first if the app changes; every script below depends on it.

| Claim used on screen | Verified value | Proof |
|---|---|---|
| Coherence engine shape | **4 pillars, 10 gates (`G1`–`G10`)** | `crates/validator/src/coherence.rs:1-30` |
| Pillar weights | L1 IP/network `0.30` · L2 transport `0.20` · L3 browser/hardware `0.25` · L4 storage/maturity `0.25` | `coherence.rs:421-480` |
| Score bands | `ready ≥ 75.0` · `caution 50.0–75.0` · `veto < 50.0` | `coherence.rs:16-24` |
| Catalogued validator check IDs | **42** | `docs/validator-checks.md` catalog table |
| Audit-report finding generators | **12**, each `fatal` / `warning` / `info`, each flagging `auto_fixable` | `coherence.rs:241-257` |
| MCP tools | **70** (`#[tool]` handlers in one `#[tool_router]`) | `crates/api/src/mcp/mod.rs` |
| In-app audit buttons | **`Run check`** and **`Auto-fix (N)`** — *not* "Run coherence audit" / "Quick Fix Config" | `FingerprintView.swift:389,377` |
| Launch gate | Opt-in toggle **`Block launch if health is low`** (`requireCoherenceReady`) — off by default | `FingerprintView.swift:469,243` |
| Cookie purge button | **`Purge Stale WAF Tokens`** | `FingerprintView.swift:961` |
| Device presets | **48 featured** (15 macOS · 15 Windows · 3 Linux · 15 Android) + **30 crowd-blending desktop** = 78 unique | `Models.swift:619,1258` |
| Browser milestones in presets | **Chrome/146** and **Edg/146** | `Models.swift:626+` |
| Entropy seed | 64-bit `noiseSeed` → Canvas 2D, Web Audio, ClientRects, MediaDevices | `docs/marketing/FEATURE-LIST.md:29` |
| Trial | **7 days, free, no card, no account** | `TrialManager.swift:37`; `billing.ts:59` |
| Licence model | **One-off licence**, tax-inclusive (`ONE_TIME_UNIT_AMOUNT = 1999`) — *not* monthly | `billing.ts:56-58` |
| Checkout state | `HOLLOW_SALES_ENABLED: "false"`, `HOLLOW_STRIPE_PRICE_ID: ""` | `website/wrangler.jsonc:62-67` |
| Local API | `127.0.0.1:8787` | `website/shared/macCopy.ts:17` |
| Batch fields | `profile_ids`, `workload`, `concurrency`, `enforce_unique_egress_ip`, `stagger_ms` (default `250`), `idempotency_key`, `stop_browser_on_complete`, `closure_tier` | `crates/api/src/batches.rs:44-70` |
| Batch partition states | `queued` · `running` · `done` · `failed` · **`awaiting_human`** · `cancelled` | `batches.rs:72-81` |
| Team Run topologies | `hierarchical_dag` · `parallel_profiles` · `adversarial_debate` · `research_verify` | `crates/api/src/orchestrator.rs:43-49` |
| Team Run iteration budget | default `3`, UI clamp `1–12` | `AgentWorkflowActions.swift:229,245` |
| Memory tiers | episodic → **semantic** + **procedural**; auto "sleep" consolidation at **≥ 8** unconsolidated episodes, plus a ~30-min background pass | `crates/api/src/cognitive.rs:2,624,801-805` |
| Watcher triggers | `file_changed` · `url_threshold` · `standing_goal` · `webhook_event` | `crates/store/src/cognitive.rs:1306-1319` |
| Initiative budget | `daily_cap` default **15** unprompted actions/day, then hard-blocked | `crates/store/src/cognitive.rs:103` |
| Agents studio tabs | **`Activity`** · **`Routines`** · **`Setup`** | `AgentsView.swift:63-65` |
| Routine scope | "Save instructions or recorded browser steps once, then run them on one profile, many profiles, or a schedule." | `AgentsView.swift:534` |
| Session recording | `session_start_recording` / `session_stop_recording` → saved playbook | `AgentsView.swift:1650-1651` |
| Node commands | `hollow-node run` · `pair` · `status` · `doctor` | `crates/api/src/bin/hollow-node.rs:1-14` |
| Node deployment | Compose profiles `lan` · `vps` · `vps-tailscale`; `shm_size: 2gb`; Xvfb `HOLLOW_DISPLAY=auto` | `deploy/docker/docker-compose.yml` |
| Phone pairing | `hollow-node pair --name "My iPhone"` → QR + `hollow://pair` URI with a scoped `hlw_tok_` token | `hollow-node.rs`; `docs/hollow-server-spec.md:80-97` |
| iOS app | Real target, iOS 18.0; "Scan pairing code" / "Paired machines" | `apps/HollowiOS/Hollow.xcodeproj/project.pbxproj:420`; `MachinesView.swift:119,246` |
| Providers | Local **Ollama / LM Studio / vLLM** + cloud **OpenRouter / OpenAI**; optional Browser Use Cloud runner | `Home.tsx:445-448`; `AgentsStudios+Providers.swift:618` |
| Agent budget surface | `GET /agent/budget` — active tasks, max concurrent tasks/sessions, batch concurrency, token counts, `estimatedCostUsd` | `Models.swift:2665-2677`; `http/mod.rs:444` |
| Cookie stats readout | `{n} persistent · {n} session · {n} expired · {n} WAF clearance` | `CookiesView.swift:614` |
| Cookie import button | **`Import Clean (Strip WAF & Expired)`**, only shown when expired/WAF tokens exist | `CookiesView.swift:604-608` |
| Staged cookie encryption | `XChaCha20-Poly1305`, sealed at rest with a `sealed:v1:` prefix; requires a master key | `crates/store/src/cookies.rs:25,63-79` |
| Staged cookies applied on launch | Drained via `apply_staged` after the browser is up | `crates/api/src/launch/mod.rs:1299` |
| WAF vendor tokens recognised | `cf_clearance`, `_abck`, `datadome*`, `_px3` / `_pxvid` / `_pxhd` / `_pxde` | `coherence.rs:405-406` |
| `enforce_unique_egress_ip` | **Opt-in** (defaults `false`); rejects a batch only when it is enabled and two profiles share `expected_ip` | `batches.rs:53-55,199-205` |
| Archive proxy gate | `proxyRequired` set when the archived profile had a proxy; blocks direct launch until a proxy is attached **or direct access is explicitly approved** | `archives.rs:113-129`; `ArchivesView.swift:173` |
| Skill-library prompt block | `SKILL LIBRARY MATCH (reuse proven procedural recipe before reasoning from scratch)` | `crates/api/src/cognitive.rs:88` |
| Team Run entry point | `+ New Team Run…` (iOS: `New Team Run (Multi-Agent)`) | `AgentsView.swift:1154`; iOS `AgentsView.swift:94` |
| Initiative cap message | `Daily proactive initiative cap reached ({n}/{max}); unprompted action blocked.` | `crates/api/src/cognitive.rs:1026` |

### Do not say (retired or unsupported claims)

| Don't say | Why |
|---|---|
| "US$9.99/month" / "planned $9.99/mo" | Retired. `billing.ts:51-55` keeps that price ID *only* to recognise legacy subscribers; checkout never falls back to it. The live model is a one-off licence. |
| "Free developer preview" as a pricing tier | There is no free plan — there is a **7-day card-free trial**, then a licence. |
| "$149/mo for 10 profiles" | Not supportable. The site's own comparison table (`macCopy.ts:66-72`) lists competitors at `US$9/mo for 10 profiles`, `€10/mo for 3`, `US$10/mo for 20`, and `US$29/mo`. Argue *per-profile metering and caps*, not an invented number. |
| "Chrome 157 / 158 blueprints" | Presets ship **Chrome/146** and **Edg/146**. |
| "68 tools" / "63 tools" | **70**. |
| "12 hygiene checks" | **42** catalogued check IDs across **4 pillars / 10 gates**. |
| "Run coherence audit", "Quick Fix Config (6)" | On-screen labels are **`Run check`** and **`Auto-fix (N)`**. |
| "undetectable", "anonymous", "bypass", "ban-proof", "stealth" | Out of scope by design. Frame as a **diagnostic coherence & hygiene auditor**. |

> **Known site/copy conflict, resolve separately:** `website/client/src/pages/Home.tsx:2013` still renders `US$9.99 / month`, and `macCopy.ts:13` still says "US$9.99 a month". Both contradict `billing.ts`. Until that is fixed, video CTAs must send viewers to the **trial**, never to a price.

---

## Script #1 — "Your browser profiles are a folder. Treat them like one." (`40s`)
- **Goal:** Reframe the category — profile isolation is local engineering, not cloud rent. No invented competitor price.
- **0–3s (Hook — On-screen text: `YOUR "ANTI-DETECT BROWSER" IS RENTING YOU A FOLDER`):**
  - *Visual:* Split screen. Left: a cloud pricing page with a per-profile cap circled in Veto Coral `#F27474`. Right: Finder showing one Hollow profile folder on the Mac's own disk.
  - *VO:* "Most anti-detect browsers meter you per profile, then keep the cookies on their servers."
- **3–16s (Reveal — what is actually yours):**
  - *Visual:* `docs/marketing/screenshots/01-fleet-overview.png` → cut to `04-configure-device-engine.png`. Pan across the 48 featured blueprints (15 macOS · 15 Windows · 3 Linux · 15 Android) and the 30 crowd-blending desktop presets. Land on the 64-bit noise seed field and the Proxy lock.
  - *VO:* "Hollow is a native Rust and SwiftUI browser. Every profile gets its own user-data directory, cookie jar, cache and CDP port. 78 device presets, Chrome 146 and Edge 146 crowd blueprints, a 64-bit noise seed driving Canvas, Audio, ClientRects and MediaDevices — and unlimited local profiles."
- **16–30s (The differentiator — prove it, don't claim it):**
  - *Visual:* `Fingerprint` tab → click **`Run check`** → the 4-pillar readout animates `L1 0.30 · L2 0.20 · L3 0.25 · L4 0.25` → a `VETO` band → click **`Auto-fix (N)`** → band flips to `READY`.
  - *VO:* "Before Chrome even opens, Hollow scores the profile across four pillars and ten deterministic gates — 42 catalogued checks on IP hygiene, transport alignment, browser integrity and storage maturity. One click on Auto-fix repairs what is safely repairable."
- **30–40s (CTA):**
  - *Visual:* End slate on `promo-06-refused-launch-gate-cover.png`: `hollowbrowser.com` · `7-day free trial · no card`.
  - *VO:* "Two days free, no card, no account. hollowbrowser.com."
- **Pinned Comment:** `No free plan, no metering — a 7-day card-free trial, then a one-off licence. Unlimited local profiles. → hollowbrowser.com`
- **Compliance note:** never claim a competitor's exact price. If you need a comparison, quote the numbers already published on `hollowbrowser.com` (`macCopy.ts:66-72`) and say "as listed on their pricing pages".

---

## Script #2 — "VETO to READY without hunting 15 tabs" (`42s`)
- **Goal:** Show the audit → repair loop as a verifiable before/after, using real band names.
- **0–3s (Hook — On-screen text: `NEW PROFILE. CAPTCHA ON VISIT ONE.`):**
  - *Visual:* Zoom on the red **VETO** band badge in `docs/marketing/screenshots/05-health-audit-veto.png`.
  - *VO:* "Brand-new profile, and the site already thinks something is wrong. Here's what Hollow prints before Chrome opens."
- **3–18s (The report):**
  - *Visual:* Scroll the Short Audit Report. Highlight Coral `FATAL` pills: `os.platform_ua_mismatch`, `gpu.software_renderer`, `automation.webdriver`, `proxy_required_disabled`. Each pill shows its stable check ID.
  - *VO:* "A Windows User-Agent sitting on a Metal GPU. A software renderer where a discrete card should be. A `navigator.webdriver` still set to true. And a profile that has a proxy attached but the leak lock switched off."
- **18–32s (The repair):**
  - *Visual:* Click **`Auto-fix (N)`**. Banner reads `Quick Fix applied N update(s): score X → Y`. Browser tab updates in place. Band flips `VETO` → `CAUTION` → `READY`.
  - *VO:* "Auto-fix only touches what is safely repairable — it aligns the OS blueprint, normalizes hardware buckets, and re-locks the proxy. Anything it can't fix is listed with the exact check ID so you can fix it yourself."
- **32–42s (CTA):**
  - *Visual:* Slate: `hollowbrowser.com` · `7-day free trial`.
  - *VO:* "Diagnostic clarity, no guesswork. Two days free at hollowbrowser.com."
- **Compliance note:** put the **app's own** live numbers on screen. Record a real `GET /profiles/{id}/coherence` → fix → re-score session and let those figures land verbatim, rather than reusing numbers from older cuts or inventing illustrative ones. The band names (`VETO` / `CAUTION` / `READY`), the four pillar weights and the `ready ≥ 75` threshold are all real and safe to state.

---

## Script #3 — "Give Claude Code 70 real browser tools" (`45s`)
- **Goal:** Developer / AI-builder virality (uses `hollow-agent-demo.mp4`)
- **0–3s (Hook — On-screen text: `YOUR AGENT GETS BLOCKED. BECAUSE IT'S A BOT.`):**
  - *Visual:* Terminal: Claude Code calling `hollow-mcp`, a named Chrome profile launching beside it in Live Mint `#7EF2D4`.
  - *VO:* "If your agent keeps getting blocked, it's because you handed it headless Chromium and called it a browser."
- **3–18s (Demo — `hollow-agent-demo.mp4`):**
  - *Visual:* `hollow-mcp` tool list scrolls (**70 tools**). Then: list profiles → launch → observe DOM refs → extract structured JSON inside a proxied profile.
  - *VO:* "Hollow ships 76 native MCP tools in one stdio server. Claude Code, Cursor or Codex can create a profile, stage cookies offline, lock a SOCKS5h proxy, and drive real headful Chrome over CDP — all on `127.0.0.1:8787`."
- **18–32s (Reliability — proof, not vibes):**
  - *Visual:* `ResultJson` completion proof card + an `awaiting_human` partition card. Cut to `docs/marketing/screenshots/09-autonomous-agent-running.png`.
  - *VO:* "Declarative completion proofs let the agent verify its own work. Human gates let it pause cleanly for 2FA. And a max-step budget stops runaway loops instead of burning your tokens."
- **32–45s (CTA):**
  - *Visual:* Slate: `hollowbrowser.com` · `76 MCP tools · 7-day free trial`.
  - *VO:* "Local, unlimited profiles, two days free. hollowbrowser.com."
- **Compliance note:** the tool count is **70**. Earlier cuts said 68 in the title and 63 in the Reels pack — both are wrong.

---

## Script #4 — "Run a local Ollama model inside an isolated profile" (`40s`)
- **Goal:** Target `r/LocalLLaMA` & privacy-first AI audience (uses `hollow-model-hub-demo.mp4` + `hollow-profile-agent-demo.mp4`)
- **0–3s (Hook — On-screen text: `LOCAL LLM. REAL HEADFUL BROWSER.`):**
  - *Visual:* `hollow-model-hub-demo.mp4`: endpoint selector, one-click connection test returning `HTTP 200 · 42 ms`.
  - *VO:* "A local model is only useful as an agent if it has a real browser attached to it."
- **3–25s (Workflow):**
  - *Visual:* `hollow-profile-agent-demo.mp4`: plain-English task in the profile's Agent tab, `step_started` / `step_recorded` streaming live into the mirrored viewport.
  - *VO:* "Point Hollow at Ollama, LM Studio or vLLM on `127.0.0.1`, or bring OpenRouter and OpenAI keys. A live budget endpoint keeps token counts, estimated cost and concurrency caps in view. Type a plain-English task in any profile's Agent tab and the agent inherits that profile's exact fingerprint, cookie jar and locked proxy."
- **25–40s (CTA):**
  - *Visual:* Slate: `hollowbrowser.com` · `local models run free`.
  - *VO:* "Local models cost nothing per token here. Two days free at hollowbrowser.com."
- **Compliance note:** say "local models run free", not "the app is free". The app is a paid licence after the 7-day trial.

---

## Script #5 — "Clear stale security cookies without logging out" (`35s`)
- **Goal:** High-save tactical tip for multi-profile operators
- **0–3s (Hook — On-screen text: `STOP WIPING ALL YOUR COOKIES`):**
  - *Visual:* Close-up of the storage pillar's WAF finding — vendor tokens `cf_clearance` / `_abck` flagged in `docs/marketing/screenshots/05-health-audit-veto.png`.
  - *VO:* "Changed networks and a site keeps re-checking you? You don't have to wipe your whole cookie jar."
- **3–22s (The surgical fix):**
  - *Visual:* Click **`Purge Stale WAF Tokens`** (`FingerprintView.swift:961`). Toast confirms the purge. Cut to the `Cookies` tab showing `persistent · session · expired · WAF clearance` counts still intact.
  - *VO:* "WAF clearance cookies are bound to the exit IP that earned them. Hollow purges only those — `cf_clearance`, `_abck`, `datadome`, `_px3` — offline or live, and leaves every login session alone."
- **22–35s (CTA):**
  - *Visual:* Slate: `hollowbrowser.com`.
  - *VO:* "Save this for your next proxy swap. Two days free at hollowbrowser.com."

---

## Script #6 — "Stage `cookies.txt` without a single extension" (`38s`)
- **Goal:** Extension-footprint hygiene
- **0–3s (Hook — On-screen text: `DELETE YOUR COOKIE EXTENSIONS`):**
  - *Visual:* Dragging a Netscape `cookies.txt` onto Hollow's `Cookies` tab while the profile badge reads **Stopped**.
  - *VO:* "Installing a Chrome extension just to import cookies puts an extension in the fingerprint before you open a tab."
- **3–26s (Demo):**
  - *Visual:* Staged-and-encrypted confirmation → click **Launch** → cookies appear hydrated in live Chrome. Then show `Import Clean (Strip WAF & Expired)`.
  - *VO:* "Drop Netscape `cookies.txt` or JSON onto a stopped profile. Hollow encrypts it locally with XChaCha20-Poly1305 and hydrates the jar natively over CDP the moment Chrome launches. Zero extensions, zero pre-visit footprint."
- **26–38s (CTA):**
  - *Visual:* Slate: `hollowbrowser.com`.
  - *VO:* "Cleaner profiles, faster onboarding. Two days free at hollowbrowser.com."

---

## Script #7 — "One API call. Ten isolated profiles running in parallel." (`42s`)
- **Goal:** Showcase Fleet Batches (`POST /batches`)
- **0–3s (Hook — On-screen text: `FLEET AUTOMATION IN ONE REQUEST`):**
  - *Visual:* Terminal `POST /batches` → the Agents Hub showing partitions executing across isolated profiles.
  - *VO:* "Running the same workflow across ten profiles isn't hard. Not correlating them is."
- **3–28s (Fields that matter):**
  - *Visual:* JSON editor highlighting `enforce_unique_egress_ip: true`, `stagger_ms: 250`, `concurrency`, `idempotency_key`, `stop_browser_on_complete`, `closure_tier`.
  - *VO:* "Turn on `enforce_unique_egress_ip` and Hollow pre-flights every partition's expected IP — two profiles claiming the same exit address fails the batch before anything launches. It staggers starts 250 milliseconds apart by default, bounds concurrency, keys each partition for idempotency, and streams live partition state — including `awaiting_human` when a task needs you."
- **28–42s (CTA):**
  - *Visual:* Slate: `hollowbrowser.com` · `batch partitioning in the trial`.
  - *VO:* "Built in Rust, cheap to run, two days free at hollowbrowser.com."

---

## Script #8 — "A profile handoff that refuses to leak" (`35s`)
- **Goal:** Portable `.zip` archives + the archive's proxy-dependency gate
- **0–3s (Hook — On-screen text: `ONE MISCLICK = BURNED ACCOUNT`):**
  - *Visual:* Export a profile to `.zip`, inspect the manifest (`proxyRequired: true`), import it on a second machine.
  - *VO:* "The scariest part of handing a client profile to a teammate is them clicking Launch before attaching the proxy."
- **3–25s (The guarantee):**
  - *Visual:* Import blocked with `Proxy required on import (direct launch blocked)`. Then attach a proxy and launch succeeds.
  - *VO:* "When you export a profile that had a proxy, the archive records that dependency. On import, Hollow blocks direct launches until a proxy is attached and verified — or until you explicitly approve direct access. It's a deliberate speed bump, not a hidden default."
- **25–35s (CTA):**
  - *Visual:* Slate: `hollowbrowser.com`.
  - *VO:* "Built for agencies that can't afford silly leaks. Two days free at hollowbrowser.com."

---

## Script #9 — "Three agents. One goal. Zero tabs to babysit." (`44s`)
- **Goal:** Introduce **Multi-Agent Team Runs** — the biggest shipped feature missing from the current library.
- **0–3s (Hook — On-screen text: `ONE PROMPT. A WHOLE TEAM.`):**
  - *Visual:* `Agents` → `Activity` tab. Click `+ New Team Run…`.
  - *VO:* "One agent is a chatbot with hands. A team is a workflow."
- **3–16s (What a Team Run is):**
  - *Visual:* In the Team Run sheet, type a goal. The inferred topology chip cycles `hierarchical_dag` → `parallel_profiles` → `adversarial_debate` → `research_verify`. Set the iteration budget (default `3`, max `12`).
  - *VO:* "Hollow infers the topology from the goal. A research-and-verify job gets a researcher and a verifier. An adversarial job gets a builder and a critic arguing until the proof passes. Every run is bounded by an iteration budget you set."
- **16–32s (The proof):**
  - *Visual:* The Team Run Inspector — plan DAG resolving node-by-node, each node showing a role, a status and its own verification step. Open one node's live viewport.
  - *VO:* "Every node in that plan is a real agent turn against a real browser with its own verification step. You watch the DAG resolve live, and you can open any node's viewport."
- **32–44s (CTA):**
  - *Visual:* Slate: `hollowbrowser.com` · `Team Runs in the free trial`.
  - *VO:* "Team Runs ship in the app today. Two days free at hollowbrowser.com."
- **Compliance note:** the topology inference and the four topology names come from `orchestrator.rs:43-49`. Do not claim a specific number of agents — plan size is derived per goal.

---

## Script #10 — "It remembers the last 8 times it did this" (`43s`)
- **Goal:** Explain the **cognitive memory** stack (episodic → semantic → procedural) without hand-waving.
- **0–3s (Hook — On-screen text: `WHY DOES YOUR AGENT RE-LEARN THE SAME TASK?`):**
  - *Visual:* Two identical runs side by side. Left: the same long step list again. Right: a short list, because the shortcut was remembered.
  - *VO:* "If your agent starts from zero on every run, it isn't an agent. It's a macro."
- **3–18s (The three tiers):**
  - *Visual:* Three-tier animated stack. **Episodic** (one row per run) → **Semantic** (distilled facts) → **Procedural** (a reusable learned skill). Overlay: `auto sleep consolidation at ≥ 8 unconsolidated episodes`.
  - *VO:* "Hollow logs every run as an episode. Once eight unconsolidated episodes pile up, a background sleep pass distils them — facts become semantic memory, and repeated manoeuvre sequences become procedural skills."
- **18–32s (Where it shows up):**
  - *Visual:* Agent prompt assembly revealing a `SKILL LIBRARY MATCH` block injected ahead of the reasoning step.
  - *VO:* "Next time a matching task arrives, the proven procedural recipe is injected into the prompt before the model reasons from scratch. Same profile, same site, the shortcut it already earned."
- **32–43s (CTA):**
  - *Visual:* Slate: `hollowbrowser.com` · `memory stays on your disk`.
  - *VO:* "Memory is stored locally and encrypted. Two days free at hollowbrowser.com."
- **Compliance note:** do not say "learns to beat any site". Say it **reuses proven steps on repeat tasks in the same profile**. Do not imply cloud sync of memories.

---

## Script #11 — "It watches. It only acts 15 times a day." (`42s`)
- **Goal:** Show **Standing Watchers** + **Routines** + the **daily initiative budget** as one idea: proactive, but bounded.
- **0–3s (Hook — On-screen text: `WHAT IF THE BROWSER STARTED THE TASK?`):**
  - *Visual:* Closed laptop at night. Cut to morning: the `Needs Your Approval` section already populated in `Activity`, with `1 Needs You` in the tab label.
  - *VO:* "You shouldn't have to remember to check. You also shouldn't have to wonder what your agent did while you slept."
- **3–18s (Watchers — the four triggers):**
  - *Visual:* `Agents` → `Routines` → `Standing Watchers & Proactive Goals`. Four trigger chips animate in: `file_changed`, `url_threshold`, `standing_goal`, `webhook_event`. Each card shows its condition, hash, cooldown and daily budget.
  - *VO:* "A Standing Watcher fires on one of four conditions — a file changed, a URL crossed a threshold, a standing goal matched, or an inbound webhook. Each carries a hash, a cooldown and a daily budget."
- **18–32s (The budget — the honest part):**
  - *Visual:* The `daily_cap` counter at `15`. It hits `15 / 15`; the next proactive action is blocked with `Daily proactive initiative cap reached`.
  - *VO:* "Here's the part nobody else shows you. Unprompted actions are capped at 15 a day by default. When the cap is hit, Hollow stops and says so — instead of quietly spending your money."
- **32–42s (CTA):**
  - *Visual:* Cut to the `Routines` sheet copy: "Save instructions or recorded browser steps once, then run them on one profile, many profiles, or a schedule." Slate: `hollowbrowser.com`.
  - *VO:* "Proactive, but bounded. Two days free at hollowbrowser.com."

---

## Script #12 — "Your Mac mini is the browser now" (`44s`)
- **Goal:** Introduce **`hollow-node`** headless execution + **iOS pairing** — both shipped, both absent from all current marketing.
- **0–3s (Hook — On-screen text: `HEADLESS MAC MINI. REAL PROFILES.`):**
  - *Visual:* Terminal: `docker compose --profile lan up -d`, then `hollow-node status` printing health, tunnel URL and display mode.
  - *VO:* "Your profiles don't need your laptop open. They need a machine that stays on."
- **3–18s (The node):**
  - *Visual:* `hollow-node status` printing live health, tunnel URL, mailbox status, wake relay, browser binary and display mode. Then `hollow-node doctor` walks its preflight: data dir, master key, browser, `/dev/shm`, user namespaces, tunnel binary, Hollow Cloud, UDP broadcast.
  - *VO:* "`hollow-node` runs the same Rust service headless — a Mac mini, a Linux box, a NAS container or a VPS. Profiles still run headful under Xvfb, so the rendering surface matches your desktop. `doctor` checks the whole stack before you trust it."
- **18–34s (The phone):**
  - *Visual:* `hollow-node pair --name "My iPhone"` → QR code and `hollow://pair` URI. iPhone: **Scan pairing code** → **Paired machines** list with per-machine token and expiry.
  - *VO:* "Then pair your iPhone. One command mints a scoped companion token and prints a QR code. The iOS app scans it and gives you profiles, proxies and pending actions on your phone — each machine with its own token in the Keychain."
- **34–44s (CTA):**
  - *Visual:* Slate: `hollowbrowser.com` · `hollow-node ships in the repo`.
  - *VO:* "Self-hosted, local-first, two days free at hollowbrowser.com."
- **Compliance note:** `hollow-node` is **self-hosted** — it is not a Hollow cloud service. Never imply Hollow operates the node or holds the profile data. Pair tokens are scoped and revocable. iOS target is iOS 18.0.
