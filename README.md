# Hollow

Profile-isolated browser automation with per-profile proxying, a local API, and
an environment consistency validator.

Status: **Phases 0–8 complete as documented.** Profiles, persistence,
archives, process supervision, CDP automation, per-profile proxying,
encryption at rest (macOS keychain preferred when unlocked), validator CLI,
threat ADR, cookie jar HTTP/MCP/Swift/e2e, identity and archives API+UI,
agentic automation with multi-agent team runs, and seven front ends over one
service layer: loopback HTTP API, MCP stdio,
HTML control panel, **HollowApp** (`apps/HollowApp`), **HollowWindows**
(`apps/HollowWindows`), **HollowiOS** (`apps/HollowiOS`), and the thin
`hollow` HTTP CLI — plus `hollow-node`, a headless always-on node with a
Docker image. Coherent hardware, WebGL, and seeded noise overrides pair with the
diagnostic consistency validator; adversarial anti-bot bypass guarantees remain
out of scope. Public macOS builds are Developer ID signed but not yet
notarized; there is no App Store / TestFlight path. See
[Roadmap](#roadmap).

## What this is

Each profile gets its own browser instance with its own user-data directory, its
own CDP port, and its own proxy. Profiles share no state.

The design decision that shapes everything else: **identity is its own entity,
attachable per profile.** A geo identity (timezone, coordinates, language) is
expensive to invent coherently and reusable across many profiles. Attaching one
to a profile keeps geo state in one place instead of duplicating it.

## Layout

```
crates/
  core/         domain types: Profile, GeoIdentity, ProxyConfig
  store/        SQLite persistence, forward-only migrations, secret encryption
  profile/      profile lifecycle, on-disk layout, archive format, engine discovery
  supervisor/   process spawn, port allocation, locks, pid liveness
  cdp/          Chrome DevTools Protocol client and automation verbs
  proxy/        local SOCKS5 endpoint, upstream clients, geo resolution
  api/          the shared service layer, the HTTP listener, the panel, the MCP
                server; binaries: hollow-api, hollow-mcp, hollow, hollow-node
  gateway/      live session orchestration (CDP + proxy + supervisor ordering)
  validator/    environment consistency checks + hollow-validator CLI
  spark/        Browser Use Cloud config contract (see docs/adr/2026-09-30-hollow-spark.md)
  e2e/          tests that drive a real Chrome
apps/
  HollowApp/     native macOS shell (SwiftUI) over the same HTTP API
  HollowWindows/ native Windows 10/11 client (WPF, .NET 10) over the same HTTP API
  HollowiOS/     iPhone/iPad companion (SwiftUI); reaches a node over an HTTPS tunnel
packages/
  HollowKit/     Swift package HollowApp builds against: API client, models,
                 security, theme
tools/
  stress/        live agent stress-test harness (stub/scripted model)
```

### HollowApp

`apps/HollowApp` is the first-class native macOS UI. It talks to the same
loopback HTTP API as the control panel and MCP tools. Build and run it with
Swift Package Manager from that directory (`swift build`, `swift test`), or
assemble a double-clickable app:

```bash
just app-test                 # Swift tests
just bundle                   # release Hollow.app (ad-hoc codesign)
just bundle debug             # faster local smoke
open apps/HollowApp/build/Hollow.app
```

A local `just bundle` is **ad-hoc signed** (`codesign -`). The public
`Hollow-macOS.dmg` on hollowbrowser.com is signed with a Developer ID
certificate but is **not notarized** (no stapled ticket), so Gatekeeper still
blocks the first open until you choose Open Anyway. A `just notarize` target
exists; the published DMG has not been through it yet. There is no App Store or TestFlight path.

### HollowWindows, HollowiOS, HollowKit

`apps/HollowWindows` is a native WPF (.NET 10) client for Windows 10/11, with
its own build scripts, safety notes and release CI
([apps/HollowWindows/README.md](apps/HollowWindows/README.md)). `apps/HollowiOS`
is the iPhone/iPad companion: it pairs with a running node or desktop app using
scoped `hlw_tok_` tokens (see [The API](#the-api)) and reaches it over an HTTPS
tunnel while the root `api.token` stays loopback-only.
`packages/HollowKit` is the Swift package HollowApp builds against — API
client, models, security and theme code shared out of the app.

### On-disk layout

```
<data_root>/
  hollow.db
  master.key          0600; persist + headless fallback (bins: keychain→file→env on macOS when unlocked)
  api.token           0600; the HTTP API's bearer token
  appearance.json     the panel's skin; absent means defaults
  browser-theme/      generated Chrome theme extension; see Browser theming
  engines/<version>/  a vendored engine binary, for browser theming
  branded/<profile_uuid>/
    <Profile Name>.app  a per-profile copy of the browser, named for the menu bar
  profiles/<profile_uuid>/
    manifest.json     versioned; the only file we own
    data/             the engine's --user-data-dir, treated as opaque
```

The engine owns everything inside `data/`. Reaching into it is how profile state
gets corrupted.

The branded copy is what makes a window identifiable. macOS takes the menu bar
title - and the Dock, ⌘-Tab and Force Quit names - from the application bundle
rather than from the window, so every profile launched from `Google Chrome.app`
would read as "Chrome". Each profile therefore runs its own copy of the browser,
renamed to the profile, with `CFBundleName` set to match and Hollow's icon
installed. The copy is an APFS clone where the filesystem allows one, built once
and reused until the browser or the icon changes, and it is deleted with the
profile.

## Development

```bash
just            # list tasks
just check      # fmt + clippy + test (the pre-commit gate)
just app-test   # Swift HollowApp tests
just check-app  # check + app-test
just bundle     # ad-hoc Hollow.app (release); `just bundle debug` for smoke
just e2e        # drive a real Chrome
just check-all  # both
just test
just serve-api  # run the HTTP API on loopback :8787
just serve-mcp  # run the MCP stdio server
```

`just check` deliberately does not include the browser tests. They are
`#[ignore]`d because they need a real engine, and they are the slow, flaky tier.
They are also the tier that matters most: the proxy e2e test is what caught
Chrome being unable to reach its own proxy because of a host-resolver rule, a
bug no unit test could see. Run them before believing a proxy change works.

`just` is not installed everywhere. The gates are plain cargo:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p hollow-e2e -- --ignored --test-threads=1
```

## Thin CLI (`hollow`)

A small argv front end over the same loopback HTTP API. It does not embed service
rules: it reads `HOLLOW_DATA_DIR` + `api.token`, and issues bearer requests.

```bash
HOLLOW_DATA_DIR=~/.local/share/hollow cargo run -p hollow-api --bin hollow -- health
HOLLOW_DATA_DIR=~/.local/share/hollow cargo run -p hollow-api --bin hollow -- profiles list
HOLLOW_DATA_DIR=~/.local/share/hollow just hollow profiles launch <id> --themed
```

Subcommands: `health`, `profiles list|launch|stop`, `cookies list`. The API must
already be running (`just serve-api`). Exit status is non-zero on HTTP errors.
## Headless node (`hollow-node`) & Docker

`crates/api/src/bin/hollow-node.rs` is a standalone headless execution node
for always-on deployments — a Mac mini, a Linux mini-PC, a NAS container, a
Windows box or a VPS — implementing `docs/hollow-server-spec.md` §4. It runs
the same service layer as `hollow-api` (loopback HTTP API, control panel, MCP)
plus the always-on extras: the schedule ticker, proactive watchers, an Xvfb
supervisor on Linux (`--display auto`), the HTTPS tunnel, and the
encrypted-mailbox worker. Four subcommands:

- `hollow-node run` — start the node daemon (the default subcommand).
- `hollow-node pair` — mint a scoped `hlw_tok_` companion token against the
  running node and print a scannable QR code and a `hollow://pair` URI.
- `hollow-node status` — live health, tunnel URL, mailbox status, wake relay,
  browser binary and display; `--quiet` exits 0/1 for a Docker `HEALTHCHECK`.
- `hollow-node doctor` — preflight checks: data dir, master key, browser,
  `/dev/shm`, user namespaces, tunnel binary, Hollow Cloud, UDP broadcast.

Unlike `hollow-api` and `hollow-mcp`, which refuse to start without
`HOLLOW_DATA_DIR`, the node falls back when it is unset: `--data-dir` wins,
then `HOLLOW_DATA_DIR`, then per-OS defaults —
`~/Library/Application Support/HollowNode` on macOS, `%APPDATA%\HollowNode` on
Windows, `$XDG_DATA_HOME/hollow-node` or `~/.local/share/hollow-node` on Linux
— with `./hollow-node-data` as the last resort. The Docker image pins
`HOLLOW_DATA_DIR=/data`, so the container always uses the volume.

### Docker packaging

The repo-root `Dockerfile` builds the node as a two-stage image: a
`rust:1.89-bookworm` builder compiles `hollow-node` and `hollow-mcp` in
release mode, and a `debian:bookworm-slim` runtime ships them with Chromium,
the Liberation and Noto Color Emoji fonts, `ca-certificates`, and `tini` as
init. The container runs as a non-root `hollow` user (uid/gid 10001), keeps
all state in the `/data` volume, serves the API on 8787, and declares:

```dockerfile
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD ["hollow-node", "status", "--data-dir", "/data", "--json"]
```

`docker-compose.yml` wraps the same image with `restart: unless-stopped`,
`shm_size: "2gb"` (Chromium renderer crashes without it), a named
`hollow_node_data` volume, `HOLLOW_NODE_NAME` / `HOLLOW_TUNNEL*` /
`HOLLOW_COMPANION_HOSTS` environment, and a loopback-only publish
(`127.0.0.1:8787:8787`) — remote clients are meant to reach the node through
the HTTPS tunnel with scoped `hlw_tok_` tokens, which is what `hollow-node
pair` mints:

```sh
docker build -t hollow-node:latest .
docker compose up -d
docker exec -it hollow-node hollow-node pair --name "Alex's iPhone" --scopes full
```

Pairing prints the QR code + `hollow://pair` URI that HollowiOS scans; the
phone then reaches the node over the tunnel while the root `api.token` stays
loopback-only on the node.

## Engine

Two modes, neither downloaded implicitly:

- **System** (default) — drives an installed Chrome, Chromium, Brave, or Edge.
  Zero download, but drifts as the user updates.
- **Vendored** — a pinned binary under `<data_root>/engines/<version>`. Reproducible,
  costs disk.

## Roadmap

| Phase | Scope | State |
|---|---|---|
| 0 | Workspace, domain types, store, migrations | done |
| 1 | Profile lifecycle, archives, engine discovery, supervisor | done |
| 2 | CDP client, automation verbs | done |
| 3 | Proxy manager, per-profile local ports, geo resolution | done |
| 4 | Encryption at rest; keychain default on macOS when unlocked | done |
| 5 | Local HTTP API, MCP server, HollowApp | done |
| 6 | Environment consistency validator | done (diagnostic); `hollow-validator` CLI |
| 7 | Crash recovery, hardening, threat model | done-as-documented (lite); [threat ADR](docs/adr/2026-09-30-threat-model.md) |
| 8 | Per-profile cookie import, export and pruning | done (HTTP/MCP/Swift/e2e) |

While profiles support coherent hardware, WebGL, locale, and seeded
canvas/audio/ClientRects noise overrides alongside diagnostic validation
(phase 6), adversarial bot-detection bypass guarantees remain out of scope:
the validator reports whether an environment leaks contradictions between its
claimed identity, OS/GPU, geo, or automation state rather than certifying
stealth against proprietary anti-bot systems.

Phases 0–8 are the numbered build-out. Work since then shipped without phase
numbers: agentic automation at team scale (multi-agent team runs with steering,
fleet batches, playbooks, schedules, budgets), the `hollow-node` headless mode
with Docker packaging, the HTTPS tunnel and iOS companion pairing, scoped
`hlw_tok_` tokens, the zero-knowledge Cloud Vault, and the Windows and iOS
clients. On the HTTP surface these are the `/tasks` controls, `/harnesses`,
`/agent/*` schedules and budgets, `/batches`, `/vault/*`, `/cloud-sync/*`,
`/companion/*`, `/tunnel/*` and `/auth/tokens` route families — see
[The API](#the-api).

## Documentation

| Doc | |
|---|---|
| [`docs/USER-GUIDE.md`](docs/USER-GUIDE.md) | using the app |
| [`docs/CUSTOMER-GUIDE.md`](docs/CUSTOMER-GUIDE.md) | customer setup |
| [`docs/hollow-server-spec.md`](docs/hollow-server-spec.md) | the node/server contract |
| [`docs/adr/`](docs/adr/) | threat model and architecture decisions |
| [`docs/agent-task-recipes.md`](docs/agent-task-recipes.md) | ready-made agent tasks |
| [`docs/validator-checks.md`](docs/validator-checks.md) | validator check catalog |
| [`apps/HollowWindows/README.md`](apps/HollowWindows/README.md) | the Windows client |

## The API

Three front ends sit on one service layer (`crates/api/src/service.rs`). None
contains rules of its own: anything one enforces and the other does not is a
rule the other leaks, so validation and error mapping live in the service and the
front ends only parse a request and call one method.

### HTTP

```sh
HOLLOW_DATA_DIR=~/.local/share/hollow cargo run -p hollow-api --bin hollow-api
```

`HOLLOW_API_PORT` overrides the port, which defaults to 8787.

The listener is loopback-only and the bind address is not caller-configurable. The router registers 134 routes over 132 unique paths; the table below is the phase-5 core, and the family table at the end of this section covers everything added since.

| Method | Path | Auth | |
|---|---|---|---|
| `GET` | `/` | host only | the control panel shell (never embeds `api.token`) |
| `POST` | `/panel/bootstrap` | bearer | mint a 30s single-use nonce for `HollowApp` panel unlock |
| `POST` | `/panel/exchange` | host + origin + nonce | exchange a bootstrap nonce for an ephemeral panel session |
| `GET` | `/healthz` | bearer | liveness |
| `GET` `POST` | `/proxies` | bearer | list, create |
| `GET` `PUT` `DELETE` | `/proxies/{id}` | bearer | read, replace, delete |
| `GET` `POST` | `/profiles` | bearer | list, create |
| `GET` `DELETE` | `/profiles/{id}` | bearer | read, delete |
| `PATCH` | `/profiles/{id}` | bearer | replace settings (partial profile update; proxy route locked while running) |
| `GET` | `/profiles/{id}/route` | bearer | inspect live vs configured proxy route and `proxy_required` state |
| `POST` | `/profiles/{id}/launch` | bearer | start a browser for it |
| `POST` | `/profiles/{id}/stop` | bearer | stop that browser |
| `POST` | `/profiles/{id}/fingerprint` | bearer | probe a running browser |
| `GET` | `/profiles/{id}/cookies` | bearer | list cookies in a running profile |
| `POST` | `/profiles/{id}/cookies/import` | bearer | import a Netscape/JSON cookie file (staged if stopped) |
| `POST` | `/profiles/{id}/cookies/delete` | bearer | delete one cookie by name+domain |
| `DELETE` | `/profiles/{id}/cookies` | bearer | clear the jar |
| `GET` | `/profiles/{id}/cookies/export` | bearer | export `?format=netscape\|json` |
| `GET` `POST` | `/identities` | bearer | list, create geo identities |
| `GET` `PUT` `DELETE` | `/identities/{id}` | bearer | read, replace, delete |
| `POST` | `/profiles/{id}/export` | bearer | export profile archive zip |
| `POST` | `/archives/inspect` | bearer | read archive manifest |
| `POST` | `/archives/import` | bearer | import archive as new profile |
| `GET` `PUT` | `/appearance` | bearer | read, set the panel skin |
| `POST` | `/profiles/{id}/task` | bearer | start an agent task |
| `GET` | `/tasks` | bearer | list every task |
| `GET` | `/tasks/{id}` | bearer | read one task's steps and result |
| `POST` | `/tasks/{id}/cancel` | bearer | cancel a task |
| `GET` `PUT` | `/agent/config` | bearer | read, set the agent's model provider |


Cookie jar routes require a **running** profile (same 409-when-stopped contract as
fingerprint) — except import, which a stopped profile accepts and applies at its
next launch. Up to five imports are parked per profile, oldest evicted first, and
a file is capped at 32 MiB in both front ends: the HTTP route buffers with the
cookie cap rather than the framework's default, so the cap the docs promise is
the cap a client meets. HollowApp shows the Cookies UI on a live profile (list /
delete / clear / export) and imports whether or not the profile is running. A
staged import says it was staged instead of presenting an empty jar as the
answer, and the launch that drains it re-reads the jar, so the cookies appear as
soon as they exist rather than after a manual reload.

`DELETE /profiles/{id}` stops the profile's browser and its proxy endpoint
before it removes the row, and reports a 500 rather than deleting if the browser
cannot be stopped. A browser that outlives its row is unreachable: nothing left
in the store names it, so nothing can ever stop it again, while its local proxy
endpoint keeps its port and its open connection to the upstream. The clients did
stop-then-delete on their own, but a crash in between left the orphan, and a
bare `curl` never did it at all — so the ordering lives on the server, where
every caller gets it.

Every API request needs `Authorization: Bearer <token>`, where the token is a
random 64 hex characters in `<data_root>/api.token`, mode `0600` (or an
ephemeral in-memory panel session minted via `/panel/bootstrap` →
`/panel/exchange`). `GET /` serves only the unauthenticated HTML shell and
never embeds `api.token`; see [Control panel authentication](#control-panel-authentication).

### Route families since phase 5

The table above is the phase-5 core. The router has grown a lot since; grouped
by family (134 `.route(` registrations over 132 unique paths in total, all
bearer-authenticated like the rows above):

| Family | Routes |
|---|---|
| Vault secrets | `GET POST /vault/secrets` · `GET PUT DELETE /vault/secrets/{id}` |
| Scoped tokens | `GET POST /auth/tokens` · `DELETE /auth/tokens/{id}` — `hlw_tok_` companion tokens for iOS/tunnel clients |
| HTTPS tunnel | `GET /tunnel/status` · `POST /tunnel/start` · `POST /tunnel/stop` |
| Companion | `POST /companion/pair` · `GET /companion/snapshot` · `POST /companion/queue/drain` |
| Cloud Vault sync | `GET PUT /cloud-sync/config` · `POST /cloud-sync/generate-key` · `POST /cloud-sync/push` · `POST /cloud-sync/pull` · `GET /cloud-sync/leases` · `DELETE /cloud-sync/leases/{profile_id}` |
| Encrypted mailbox | `POST /cloud-sync/mailbox/enqueue` · `POST /cloud-sync/mailbox/drain` · `GET /cloud-sync/mailbox/receipts/{action_id}` |
| Gateway sessions | `POST /profiles/{id}/sessions` · `GET /sessions` · `GET DELETE /sessions/{sid}` · `POST /sessions/{sid}/observe` · `POST /sessions/{sid}/act` · `GET /sessions/{sid}/tabs` · `POST /sessions/{sid}/network/watch` · `GET /sessions/{sid}/network/entries` · `POST /sessions/{sid}/record/start` · `POST /sessions/{sid}/record/stop` · `GET /sessions/{sid}/journal` · `POST /sessions/{sid}/rotate-lease` |
| Playbooks | `GET POST /playbooks` · `GET PUT DELETE /playbooks/{id}` · `POST /playbooks/{id}/promote-heals` · `POST /playbooks/{id}/propose-heal` · `DELETE /playbooks/{id}/heals` · `POST /profiles/{id}/playbooks/record` · `POST /profiles/{id}/playbooks/{pid}/run` |
| Task controls | all `POST`: `/tasks/{id}/pause` · `/resume` · `/approve` · `/auto-approve` · `/message` · `/nudge` · `/extend` · `/max-steps` · `/takeover` · `/handback` · `/yield` · `/skip` · `/continue` |
| Task streams | `GET POST /tasks/{id}/events` · `GET POST /agent/events` · `GET /tasks/{id}/prompt` · `GET /tasks/{id}/artifacts/{name}` |
| Mirrored runs | `POST /agent/overlay-run` · `GET /profiles/{id}/agent-mirror` |
| Agent telemetry | `GET /agent/activity` · `GET /agent/budget` · `GET /agent/config/health` · `GET /agent/models` · `GET /agent/providers/detect` |
| Schedules | `GET POST /agent/schedules` · `GET DELETE /agent/schedules/{id}` · `POST PUT /agent/schedules/{id}/active` · `GET /agent/schedules/{id}/runs` |
| Fleet batches | `GET POST /batches` · `GET /batches/{id}` · `GET /batches/{id}/events` · `POST /batches/{id}/cancel` |
| Agent harnesses | `POST /harnesses/install` · `GET /harnesses/status` · `GET /harnesses/grok/auth` · `POST /harnesses/grok/login` · `POST /harnesses/grok/logout` |
| Autofill | `GET POST /autofill/presets` · `GET PUT DELETE /autofill/presets/{id}` · `GET /autofill/approvals` · `GET /autofill/receipts` · `POST /autofill/approvals/request` · `POST /autofill/approvals/{id}/approve` · `POST /autofill/approvals/{id}/reject` |
| Node | `GET PUT /node/info` · `POST /node/wake` |
| MCP introspection | `GET /mcp/tools` · `GET /mcp/clients` |
| Diagnostics | `POST /diagnostics/coherence/evaluate` · `POST /diagnostics/proxy/probe` · `POST /proxies/test` · `POST /proxies/{id}/test` · `GET /proxies/probes` · `POST /cookies/inspect` |
| Profile extensions | `GET POST /profiles/{id}/coherence` · `POST /profiles/{id}/coherence/fix` · `GET /profiles/{id}/coherence/history` · `POST /profiles/{id}/cookies/purge-waf` · `POST /profiles/{id}/lifecycle` · `POST /profiles/{id}/open-window` · `POST /profiles/{id}/sidepanel-presence` · `GET DELETE /profiles/{id}/trust` · `GET /profiles/{id}/tabs` · `GET /profiles/{id}/viewport/frame` · `POST /profiles/{id}/tasks` |

Two naming notes, because both are easy to misname: there are no `/teams`
routes — multi-agent coordination lives in the harness coordinator
(`crates/api/src/harness/`) and reaches HTTP as the task controls, mirrored
runs, schedules and batches above — and the vault surface is exactly
`/vault/secrets` plus `/cloud-sync/*`.

### Control panel

`http://127.0.0.1:8787/` is a single self-contained page for creating and
deleting profiles and proxies and for changing the panel's own appearance. It
ships no assets, needs no build step, and talks to the API above.

Appearance is four closed enums — `theme`, `accent`, `radius`, `density` — held
in `<data_root>/appearance.json` and shared with the MCP front end. There is
nothing free-form: a skin is a set of constants resolved server-side, so there
is no path by which a stored value becomes a style, a selector, or a script.
Writing a skin needs the token; the panel can only ask.

The panel themes Hollow's own UI, and the same skin is applied to the browser's
own UI as well. Nothing is written into a profile's `data/`, and
`Profile.color` remains an independent list tint for the browser window.

### Browser theming

The same `theme` and `accent` that colour the panel also colour the browser
itself. Hollow writes them as a generated Chrome theme extension to
`<data_root>/browser-theme/` and passes that directory to `--load-extension`, so
a profile picks up the skin at launch with no page CSS and no CDP injection.
Nothing in a profile's `data/` is touched.

This works by recolouring, not reshaping. Chrome's theming system is a fixed
table of colour slots, not CSS: `frame`, `toolbar`, tab text, the omnibox, and
the new-tab page can all be set, and in Chromium's
`NotOverwritableByUserThemeProperties` the active tab background, tab strokes
and the window control buttons cannot. So of the four appearance fields:

| field     | panel | browser |
| --------- | ----- | ------- |
| `theme`   | yes   | yes     |
| `accent`  | yes   | yes     |
| `radius`  | yes   | **no**  |
| `density` | yes   | **no**  |

`radius` and `density` are dropped for the browser because no manifest can
express them. Chrome-branded builds also ignore `--load-extension` entirely as
of Chrome 137, and the `--disable-features=DisableLoadExtensionCommandLineSwitch`
workaround was removed in 142 — the flag is honoured by unbranded builds such as
Chrome for Testing, Chromium and Brave. A themed browser therefore has to be
one of those, pinned under `<data_root>/engines/<version>/`; a themed panel
works with any engine.

Install one with:

```sh
HOLLOW_DATA_DIR=~/.local/share/hollow just fetch-engine
# same script: ./scripts/fetch-engine.sh
# HollowApp themed launch needs this pin under the app's data root too.
```

It resolves the current stable Chrome for Testing, unpacks it under
`engines/<version>/`, and writes the version to `engines/current`. Pass a version
to pin a specific one, or `--force` to reinstall. There is no default data
directory here, deliberately: `hollow-api` and `hollow-mcp` both refuse to start
without `HOLLOW_DATA_DIR`, and a default in only one of the three places would
report a successful pin into a directory the app never reads.

A themed launch with nothing pinned fails with `no_vendored_engine` rather than
starting an unthemed browser, since the two look identical until you notice.

The generated directory is rewritten only when the resolved colours change, and
`--load-extension` is read at startup, so a skin change takes effect on the
next launch. Delete `<data_root>/browser-theme/` to uninstall.

### Launching a profile

```
POST /profiles/{id}/launch   {"themed": true}   → { profile_id, engine, debug_port, themed }
POST /profiles/{id}/stop                        → 204
```

`themed` is optional and defaults to `false`, which uses the system browser. Both
routes need the token like every other, and both report what actually happened:
`themed` in the response says whether the extension was passed, and a failure
comes back as a specific cause (`no_vendored_engine`, `already_running`,
`no_port`, …) rather than a generic error, because those need different fixes.

A launch starts the profile's proxy before the browser, and the endpoint lives
exactly as long as the process does: stopping the profile stops the proxy, and a
browser that exits on its own is forgotten on the next launch so the profile can
be started again.

A CDP override is per-target, so the identity a profile claims has to follow
targets, not only the page that existed at attach. A launch with overrides
installed also starts a browser-level watcher that applies the same user agent,
platform, client hints, locale and timezone to every page and iframe the
browser opens later — Ctrl+T, a `target="_blank"` link, a `window.open` —
holding each new target at startup until its overrides have landed. Client
hints (`userAgentMetadata`) are derived from the override string itself: the
`Sec-CH-UA-*` headers, `navigator.userAgentData`, `platformVersion` and the
Android `model` all repeat what the user agent claims rather than what the
host is, so the two cannot contradict each other. The watcher lives exactly as
long as the browser it supervises.

### Proxy geo → language & timezone

Profiles can opt in (per-profile, **off by default**) to
`settings.auto_adjust_from_proxy_geo`. When enabled:

- **Save** and **Launch** set `timezone` and `accept_languages` from the
  attached proxy's `expected_country` (ISO 3166-1 alpha-2), using a small
  built-in table (`hollow_core::locale_for_country`).
- An attached **GeoIdentity** still wins at launch for timezone, locale, and
  geolocation (same precedence as free-form settings vs identity).
- **When geo is unknown** — no proxy, no `expected_country`, or a country not
  in the table — Hollow leaves free-form timezone/languages unchanged. It does
  not invent a locale. Set Expected country on the proxy (HollowApp → Proxies)
  for both egress checks and this auto-adjust.

### Per-profile homepage

Each profile can set `settings.homepage` (http(s) / `about:` / `chrome:`).
When set, launch:

- passes `--homepage=<url>`,
- merges `homepage` + `session.startup_urls` into the profile’s
  `Default/Preferences` before spawn, and
- opens the URL as the first window (positional launch URL).

New profiles default to `about:blank`, so launching a new profile contacts no
third-party site. Set a URL (for example a fingerprint-check page) if you want
one opened on launch, or clear the field for Chrome’s new-tab page. Older settings blobs that omit `homepage` keep
`None` on upgrade (no surprise redirect). HollowApp → Profile → Browser (and
Create Profile) expose the field.

### Fingerprinting a running profile

```
POST /profiles/{id}/fingerprint   → { findings[], worst_severity, fatal_count, warning_count,
                                     info_count, verified, snapshot }
```

This attaches to the profile's own running browser over CDP, evaluates one
read-only probe, and reports which of its signals contradict each other. It is
`POST` and not `GET` because it is not a read of the server's state: the probe
runs in the page, and a retried `GET` would re-run it.

Three consequences worth stating plainly:

- The profile must be running. Stopped is a `409`, not an empty report — an
  empty report and a profile that was never checked must not look alike.
- It probes *this profile's browser*, not the machine Hollow runs on. That is
  what makes the answer worth having.
- It reports. It does not patch, spoof, or hide anything, and the probe
  navigates nowhere. See [Fingerprint spoofing is out of
  scope](#engine).

`verified` is the honest part of the response: it says the probe actually
reached a browser. The control panel shows "not checked yet" until a report
exists, and discards a report when the profile stops, so a stale green is not
possible.

`crates/validator` provides both the library (`collect` + `check`) used by the
HTTP fingerprint route and a standalone CLI:

```sh
cargo run -p hollow-validator -- --port <cdp> --expect expectation.json
```

Attach to a running profile's debug port, print the `Report` JSON on stdout, and
exit `0` if coherent (no findings) else `1`. Expectation JSON fields:
`host_os`, `headless_expected`, `software_gpu_expected`. Stable check ids and
severities are catalogued in [`docs/validator-checks.md`](docs/validator-checks.md).
Phase 6 remains diagnostic only — the CLI reports; it does not patch or spoof.

### MCP

```sh
HOLLOW_DATA_DIR=~/.local/share/hollow cargo run -p hollow-api --bin hollow-mcp
```

**76 MCP tools** — that is the number `hollow-mcp` exposes to Claude Desktop,
Cursor, Codex or any MCP client. It is counted from the `#[tool]` registrations
in the operator server (`crates/api/src/mcp/mod.rs`) and pinned by
`mcp::tests` (`assert_eq!(cat.len(), 76)`). They cover profiles, proxies,
identities, appearance, launch/stop, fingerprinting, cookies and archives,
tasks and agent config, coherence audit/fix/history, WAF-cookie purge,
lifecycle, vault secrets, gateway sessions (observe, act, tabs, network,
recording, downloads), playbooks (including `compile_task_playbook` and heal
review), fleet batches, per-profile agent notes, and the metadata-only card
ledger (`list_card_transactions`, `record_card_transaction`,
`reset_card_cooldown`). The tool surface is introspectable over HTTP at
`GET /mcp/tools`.

The worker server (`mcp/worker.rs`) is not a second catalogue to add on top:
it is a restricted 14-tool view (10 of them shared with the operator server)
for an unattended worker: `open_session`, `get_session`, `session_observe`,
`session_act`, `session_tabs`, `session_watch_network`,
`session_read_network`, `session_downloads`, `list_vault_secrets`,
`request_autofill`, `request_human`, `replay_trace`, `propose_playbook_heal`
and `profile_coherence_audit`. It is
served with `hollow-mcp --mode=worker --profile-id … --session-id …
--lease-id …`, scoped to the one profile, session and lease it was started
for.

### Agentic automation

Day-to-day local agent runs live on **Profile → Agent**. The sidebar **Agents**
hub is for endpoints, Browser Use Cloud, recipes, and task history. The HTTP
routes and MCP tools can also drive a profile's browser with an LLM: a task
in words is executed one action at a time — observe, decide, act, repeat —
until it finishes or its step
budget runs out. The profile's browser is started if it is not already
running, so "run this task on that profile" is one call whether the profile
is stopped or not. Every step is recorded with the model's decision and its
outcome, and the step list is the whole truth of what the model did.

The agent needs an OpenAI-compatible chat-completions endpoint (any
provider, any model, local or hosted). Its configuration lives in
`<data_root>/agent.json` with mode `0600`. You can save several named local
endpoints (name, base URL, model, optional API key) and pick which one is
active for local agent tasks; the Agents hub manages the catalogue. The
`HOLLOW_AGENT_*` environment variables still override the active endpoint for
scripted runs without editing the file. Keys are stored and never read back:
the config view reports only whether one is present, the same shape the proxy
store uses for its passwords.

```sh
# Start the HTTP API, which auto-loads the agent configuration.
hollow-api

# Or use MCP: the same tools over stdio.
hollow-mcp
```

The Profile → Agent view speaks the same routes: pick a profile, type a task,
and watch the model's decisions appear step by step.

**No page-world agent bridge.** Untrusted pages and iframes never receive a
page-world CDP binding (`__hollowRun`) or injected agent prompt DOM: agent tasks
can only be started from authenticated callers (`HollowApp`, HTTP `POST /profiles/{id}/task`,
or MCP `run_task`), preventing visited sites from triggering browser tasks or
reading prompts from the page DOM.

**Task lifetime:** agent runs are owned by the `hollow-api` process (in-memory
registry + background `tokio` task). They continue until the user Cancels/Stops,
the model finishes or fails, or `hollow-api` itself exits. Closing Profile →
Agent, switching sidebar tabs, or minimizing HollowApp does **not** cancel a
run; the UI reattaches by listing `/tasks` and polling again. Tasks do **not**
survive an API/app quit (no daemon persistence). A task parked at the human
gate by `pause` resumes with `POST /tasks/{id}/resume` or
MCP `resume_task`, operator note attached; a quit mid-run is a stop, not a
resume.

While a run is live it is steerable rather than a black box:
`message`, `nudge`, `extend` and `max-steps` shape it, `approve` /
`auto-approve` answer its gate, and `takeover`, `handback`, `yield`, `skip`
and `continue` move control between operator and model. Steps stream over
SSE on `GET /tasks/{id}/events`, the full prompt is readable at
`GET /tasks/{id}/prompt`, and artifacts download from
`GET /tasks/{id}/artifacts/{name}`.

## Security notes

- Proxy passwords are never returned by list or summary endpoints, and `Debug`
  impls are redacted so credentials cannot reach a log line via derived
  formatting.
- The panel's skin is a set of constants, not user CSS. There is no stored value
  that becomes a selector, a style, or a script; the four appearance fields are
  closed enums and an unknown field is refused rather than ignored.
- The generated browser theme is likewise constants only, and the path passed to
  `--load-extension` is Hollow's own rather than user-settable. That flag is a
  code-execution primitive — Chrome runs whatever `manifest.json` it finds at
  the path — so a profile-supplied extension directory is never passed to it.
- Archives are **untrusted input**. The format is unsigned; a checksum detects
  truncation, not a malicious author. Path traversal on unpack is refused.
- Imported profiles get a fresh id. Reusing one would collide on the database
  row and the lock.

### Credentials at rest

Proxy passwords are sealed with XChaCha20-Poly1305 before they reach SQLite.
`a_password_never_reaches_disk_in_the_clear` reads every byte of the database
and its WAL looking for the password, and fails if it finds any.

XChaCha rather than AES-GCM for one specific reason: the store is opened and
closed repeatedly over a profile's life, so any nonce scheme that depends on a
counter persisting across process restarts is one restart away from a
(key, nonce) repeat, and under a single key that leaks plaintext XOR. A 192-bit
random nonce does not have that failure mode, so nonces are simply generated
and not stored.

Sealed values are bound to their row by associated data. A password cannot be
lifted out of one proxy and pasted into another, which is a more likely attack
than breaking the cipher.

**The key is the weak point, not the cipher.** A database is only as protected
as the key that opens it, so the key's location is a deliberate choice and not a
detail:

| Source | For | Cost |
|---|---|---|
| macOS keychain (`KeychainKeySource`) | **default first** in `hollow-api` / `hollow-mcp` / `hollow-node` on macOS when the login keychain is unlocked; **seeded on first-run** alongside `master.key` | needs an unlocked login keychain; skipped when unavailable (headless / SSH); seed failure falls back to file-only |
| `0600` key file | persist target for first-run generation; headless / portable fallback after keychain | weaker against anyone who can already read the data directory |
| `HOLLOW_MASTER_KEY` | CI, scripted installs; consulted last | read-only; a shell profile outlives the process |

There is no hidden fallback between them. Generating a *second* key because the
preferred source was unavailable would strand every existing row as
undecryptable, and the failure would surface much later as "my proxies stopped
working".

Losing the key loses every stored password. It is not recoverable, and the
error says so rather than pretending otherwise. There is no re-derivation path
because the passwords are not derived from anything we hold.

### The local API is the interesting target

The API launches and navigates real browsers, so anything that can reach it can
drive a browser that may be logged into someone's accounts. The server is on
loopback, so the attacker is not a stranger on the network — it is **a web page
in the user's own browser**, and it gets two independent defences:

* **A bearer token** in a `0600` file. The page cannot read it. It is never put
  in argv (visible in `ps`) and never in the environment (inherited by every
  child process), because both leak the secret to anything that can list
  processes or read `/proc`.
* **A `Host` check** against the two loopback spellings the server can actually
  be reached by. A page at `evil.com` can arrange for `evil.com` to resolve to
  `127.0.0.1` (DNS rebinding) and then send a *simple* cross-origin `POST` that
  triggers no preflight. That request arrives carrying `Host: evil.com` and is
  rejected before the token is considered.

Neither is sufficient alone: the token is what actually stops the attack, and the
`Host` check turns a cross-origin attempt into a 403 in the log rather than a
silent success. Duplicate `Host` or `Authorization` headers are refused outright
rather than resolved, since which copy wins is a guess about how whatever sits
in front of the server will parse the same bytes.

A missing or wrong token is a `401` with `WWW-Authenticate: Bearer`, and both
get the identical body, so a prober can't tell "no token" from "nearly right".
A bad `Host`, duplicated headers or a scoped token without the capability are a
`403`, because no token fixes them. The reason is logged, not returned: naming
which check failed hands a prober a map of what to try next.

### Error responses

Every error body has the same shape: `{"error": "<sentence to show>", "code":
"<stable machine code>"}`, for example `{"error": "No AI model is set up yet.
…", "code": "model_not_configured"}`. Launch errors also repeat the sentence as
`message` for older clients. An unreachable or broken upstream proxy at launch
is a `502`; starting an agent task with no model set up is a `409` and no
browser is opened. `PATCH /profiles/{id}` is a partial update (every key is
optional, unknown keys are refused by name), and identity time zones must be
IANA names such as `Australia/Melbourne`; the stored UTC offset is derived from
the zone, daylight saving included.

**What this does not defend:** malware already running as this user can read the
token file. Nothing here stops that, and claiming otherwise would be worse than
saying it. The token defends against other local processes and against the
browser, not against code that already has the user's privileges.

### Control panel authentication

`GET /` serves only the static panel shell behind the loopback `Host` check and
never embeds `api.token` in any HTTP response:

- **Manual unlock**: paste `<data_root>/api.token` into the unlock form on
  `http://127.0.0.1:8787/`, storing it in tab-scoped `sessionStorage`.
- **Native unlock (`HollowApp`)**: `HollowApp` calls `POST /panel/bootstrap`
  (authenticated with `api.token`) to mint a 30-second single-use nonce and
  opens `http://127.0.0.1:<port>/#bootstrap=<nonce>`. The URL fragment is not
  sent over HTTP on `GET /`, is cleared immediately with `history.replaceState`,
  and is exchanged once via `POST /panel/exchange` (requiring loopback `Host`,
  same-origin `Origin`, and `X-Hollow-Bootstrap: 1`) for an ephemeral in-memory
  session token distinct from `api.token`.
- The panel shell is served with `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`,
  `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer`, and a strict
  `Content-Security-Policy` (`connect-src 'self'`, `frame-ancestors 'none'`).

### Credentials cannot cross the API boundary

Not "are filtered out" — there is nowhere for them to go. `ProxyView`, the only
read type the HTTP handlers and MCP tools return, has no password field and no
catch-all for unknown fields. A future endpoint that serialised a stored config
directly would not compile, let alone ship.

Credentials are still *written*, because a proxy cannot be configured without
them. They are taken as input, sealed, and dropped. `update_proxy` is a
**replacement**: omit `username`/`password` and the stored credentials are
cleared, because patch semantics would leave a proxy silently authenticating
with a password the caller believed they had removed.

The MCP stdio server gets none of the token machinery, deliberately. A client
launches it as a child process, so the process boundary is the trust boundary —
there is nothing to authenticate. The one thing it keeps is the redaction
guarantee above, and the tests on both sides assert it independently.

### Fail-closed, deliberately

A proxy that cannot reach its upstream **fails the request**. It never falls
back to a direct connection. A browser that quietly goes direct looks identical
to one that is proxied, so every leak that feature would permit would be silent
— and the failure would be discovered by whoever is watching the traffic, not
by us. `a_refused_destination_fails_rather_than_going_direct` pins this.

For the same reason the local endpoint refuses to proxy to a loopback,
link-local, unspecified, multicast or broadcast destination, and to any name
ending in `.localhost`. A compromised or misconfigured upstream must not be able
to walk the browser back onto the host network through the thing that is supposed
to be isolating it — and a page that can reach `127.0.0.1` through the proxy has
already been walked back onto it. The check runs *before* the upstream is asked,
so the refusal costs no round trip and cannot be mistaken for a dead upstream:
the client gets `REP_NOT_ALLOWED` and the upstream never sees a `CONNECT`.
`a_loopback_destination_is_refused_before_the_upstream_is_asked` and
`every_spelling_of_loopback_is_refused` pin it, including the IPv4-mapped
spelling and the case where a public address must still get through.

The classification is of the address as the *client stated it*. A hostname the
upstream resolves to loopback is not caught, because the upstream does the
resolution — that is the point of remote DNS below.

A refusal is logged at `info` with the destination and the reason, because it is
the one proxy failure with no other visible trace: the browser shows a generic
connection error, and the log pane in HollowApp (which runs the server at
`info`) is the only place an operator can see which address a page asked for. The
matching "profile proxy is live" line names the loopback port, so the endpoint a
refusal came from can be identified when several profiles are up.

### DNS

A proxied profile is launched with `MAP * ~NOTFOUND`, so Chrome resolves
nothing itself and every hostname is carried in the SOCKS5 CONNECT for the proxy
to resolve. Without this the host's resolver still sees every hostname visited,
which hands the browsing history to the local network while the traffic itself
is proxied — a leak that looks correct from the outside.

The loopback exemptions in that rule are load-bearing, not hygiene. Chrome
resolves the proxy server's own address through the same resolver, so exempting
only the name `localhost` also blocks the literal `127.0.0.1` the local endpoint
is bound to. The symptom is `ERR_PROXY_CONNECTION_FAILED` on every request, with
the proxy itself healthy. This was found by the browser e2e test, not by
reading the code.

### UDP

A SOCKS5 proxy carries TCP. This endpoint answers `CONNECT` and has no UDP
`ASSOCIATE`, so anything Chrome sends over UDP either fails or leaves from the
host's address — and WebRTC *succeeds* at it: ICE gathers host candidates over
UDP and hands them to the page, so a page can learn the real IP from a profile
whose every HTTP request is correctly proxied. That is a leak that looks right
from the outside, which is the kind this project keeps finding.

A proxied launch therefore carries
`--force-webrtc-ip-handling-policy=disable_non_proxied_udp` and `--disable-quic`.
Neither is a reserved argument: a user who wants WebRTC puts the same flag in
`extra_args`, which is appended after these and wins, because Chrome reads the
last occurrence — `a_user_can_take_the_webrtc_restriction_back` pins that
ordering. An unproxied profile keeps both, since its traffic is the host's
traffic and there is nothing to leak.
