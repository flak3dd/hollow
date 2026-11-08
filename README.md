# Hollow

Profile-isolated browser automation with per-profile proxying, a local API, and
an environment consistency validator.

Status: **Phases 0–8 complete as documented.** Profiles, persistence,
archives, process supervision, CDP automation, per-profile proxying,
encryption at rest (macOS keychain preferred when unlocked), validator CLI,
threat ADR, cookie jar HTTP/MCP/Swift/e2e, identity/persona/archives API+UI,
and five front ends over one service layer: loopback HTTP API, MCP stdio, HTML
control panel, **HollowApp** (`apps/HollowApp`), and the thin `hollow` HTTP
CLI. Fingerprint **spoofing** remains out of scope. No App Store / TestFlight /
notarization product path. See [Roadmap](#roadmap).

## What this is

Each profile gets its own browser instance with its own user-data directory, its
own CDP port, and its own proxy. Profiles share no state.

The design decision that shapes everything else: **identity and persona are
separate entities.** A geo identity (timezone, coordinates, language) is
expensive to invent coherently and reusable across many personas. Personas are
the cheap, variable part. Splitting them is what lets one identity back many
profiles without duplicating geo state.

## Layout

```
crates/
  core/         domain types: Profile, GeoIdentity, Persona, ProxyConfig
  store/        SQLite persistence, forward-only migrations, secret encryption
  profile/      profile lifecycle, on-disk layout, archive format, engine discovery
  supervisor/   process spawn, port allocation, locks, pid liveness
  cdp/          Chrome DevTools Protocol client and automation verbs
  proxy/        local SOCKS5 endpoint, upstream clients, geo resolution
  api/          the shared service layer, the HTTP listener, the panel, the MCP server
  gateway/      live session orchestration (CDP + proxy + supervisor ordering)
  validator/    environment consistency checks + hollow-validator CLI
  spark/        Browser Use Cloud config contract (see docs/adr/2026-09-30-hollow-spark.md)
  e2e/          tests that drive a real Chrome
apps/
  HollowApp/    native macOS shell (SwiftUI) over the same HTTP API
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

The bundle is **local/ad-hoc only** (`codesign -`). Gatekeeper may still warn
on first open. There is no App Store, TestFlight, or notarization product path.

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

Fingerprint **spoofing** is out of scope. The validator (phase 6) is
diagnostic: it reports whether an environment leaks its real OS, GPU, geo, or
automation state. Making a browser *lie* well enough to defeat bot detection is
a separate project with a different threat model, and this one does not attempt
it.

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

The listener is loopback-only and the bind address is not caller-configurable.

| Method | Path | Auth | |
|---|---|---|---|
| `GET` | `/` | host only | the control panel |
| `GET` | `/healthz` | bearer | liveness |
| `GET` `POST` | `/proxies` | bearer | list, create |
| `GET` `PUT` `DELETE` | `/proxies/{id}` | bearer | read, replace, delete |
| `GET` `POST` | `/profiles` | bearer | list, create |
| `GET` `DELETE` | `/profiles/{id}` | bearer | read, delete |
| `PATCH` | `/profiles/{id}` | bearer | replace settings (partial profile update) |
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
| `GET` `POST` | `/personas` | bearer | list, create personas |
| `GET` `PUT` `DELETE` | `/personas/{id}` | bearer | read, replace, delete |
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

Every request needs `Authorization: Bearer <token>`, where the token is a random
64 hex characters in `<data_root>/api.token`, mode `0600`. `GET /` is the one
exception and is covered by [The panel is unauthenticated on
purpose](#the-panel-is-unauthenticated-on-purpose).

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

New profiles default to `https://amiunique.org/` (fingerprint check). Clear the
field for Chrome’s new-tab page. Older settings blobs that omit `homepage` keep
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

Thirty-nine tools: `list_proxies`, `get_proxy`, `create_proxy`, `update_proxy`,
`delete_proxy`, `list_identities`, `get_identity`, `create_identity`,
`update_identity`, `delete_identity`, `list_personas`, `get_persona`,
`create_persona`, `update_persona`, `delete_persona`, `list_profiles`,
`get_profile`, `create_profile`, `update_profile`, `delete_profile`,
`get_appearance`, `set_appearance`, `launch_profile`, `stop_profile`,
`fingerprint_profile`, `list_cookies`, `import_cookies`, `delete_cookie`,
`clear_cookies`, `export_cookies`, `export_profile`, `inspect_archive`,
`import_archive`, `run_task`, `list_tasks`, `get_task`, `cancel_task`,
`get_agent_config`, `set_agent_config`.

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

**In the browser itself.** Every page a Hollow-launched profile shows has a
small Hollow bar in the bottom-right corner: one text field and a **Run**
button. What you type there becomes a task on *that* profile, starting from the
page you were looking at, and the answer - started, or the reason it was
refused - appears in the bar. Collapse it with the `–` button when it is in the
way.

It is injected by the same browser-level watcher that applies a profile's
overrides, so it is on every tab, including ones opened later, and it is
registered before a new page's first script runs (see
`crates/gateway/src/overlay.js`). Two consequences worth knowing:

- The page never talks to the API. The bar calls a CDP **binding** that the
  browser put on `window`, and the watcher forwards the text to the task
  registry in-process. No bearer token is in a page's JavaScript for a hostile
  site to read, and there is no CORS surface to leave open.
- A page can call that binding itself. The task text is capped, a second live
  task on one profile is refused, and the registry's answer is drawn with
  `textContent` - so the worst a page gets is a task it asked for.

Browsers launched by `hollow-mcp` have no bar: that process has no task
registry of its own to hand a task to, and the launcher says so rather than
installing a Run button that goes nowhere.

**Task lifetime:** agent runs are owned by the `hollow-api` process (in-memory
registry + background `tokio` task). They continue until the user Cancels/Stops,
the model finishes or fails, or `hollow-api` itself exits. Closing Profile →
Agent, switching sidebar tabs, or minimizing HollowApp does **not** cancel a
run; the UI reattaches by listing `/tasks` and polling again. Tasks do **not**
survive an API/app quit (no daemon persistence / no mid-run resume).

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
| macOS keychain (`KeychainKeySource`) | **default first** in `hollow-api` / `hollow-mcp` on macOS when the login keychain is unlocked; **seeded on first-run** alongside `master.key` | needs an unlocked login keychain; skipped when unavailable (headless / SSH); seed failure falls back to file-only |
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

Rejections return the bare body `forbidden` and log the reason. Naming which
check failed hands a prober a map of what to try next.

**What this does not defend:** malware already running as this user can read the
token file. Nothing here stops that, and claiming otherwise would be worse than
saying it. The token defends against other local processes and against the
browser, not against code that already has the user's privileges.

### The panel is unauthenticated on purpose

`GET /` is the one route that runs on the `Host` check alone, and it serves a
document containing the token. That sounds like handing the credential to
`evil.com` and deserves the reasoning.

It does not, because the `Host` check is not a formality and the response is not
readable cross-origin. A page on another origin can *send* a request here, but
it cannot read the response: there are no CORS headers, so the browser will not
hand a cross-origin document the body. DNS rebinding is what the `Host` check
stops, and a rebound request arrives carrying `Host: evil.com` and is rejected
before the document is rendered. The remaining reader is a user at the keyboard
on their own machine, which is the case this is for.

The costs are accepted deliberately, and the tests hold the line:

- The token appears in **exactly one** response. If a second one ever carried
  it, the single-origin argument stops being single-origin.
- The panel answers `GET` only, and only `/`. There is no fallback route, so
  `/index.html` and friends are 404s that do not serve the document.
- The document is a **byte-for-byte constant** given the skin. A stored value —
  a profile name, a proxy host — never reaches it. Stored text is only ever
  written with `textContent`; the document is rejected at startup if it
  contains an HTML sink.
- It is served `no-store`, `nosniff`, `DENY`, and `no-referrer`, so it is not
  cached, sniffed into another type, framed, or leaking the URL anywhere.

Rendering fails closed. The token is interpolated into a JS string literal, and
the handler refuses to render rather than serve a document that terminates the
literal early — a broken page served as `200` is a page someone will sit and
stare at.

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
