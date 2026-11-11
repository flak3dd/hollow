# Hollow E2E Analysis & Security QA Report

Date: 2026-11-06. Scope: full stack — Rust service layer (11 crates), SQLite
store, SwiftUI HollowApp, CDP-driven real-Chrome instances. Worktree state at
time of report: `origin/main == local main == 75dd921`; an in-flight
uncommitted wave (15 files) was present and untouched by this analysis.

## Verdict

| Gate | Result |
|---|---|
| `cargo test --workspace` (unit) | **840 passed / 0 failed** (32 binaries, EXIT=0) |
| `swift test` (HollowApp) | **62 passed / 0 failed** (4 suites, EXIT=0) |
| `cargo test -p hollow-e2e -- --ignored --test-threads=1` (real Chrome) | **54 passed / 0 failed** (browser 38 + 1 in isolation, cookies 2, overlay 2, proxy 3, sessions 9) |
| Engine pin | Chrome for Testing **157.0.8103.38** at `engines/current` |

The one e2e failure observed in batch (`types_into_an_input`, a leading-space
typing race) **passes in isolation** — the timing-flake class the justfile
documents for this tier, not a regression.

## Phase 1 — Architectural mapping (verified)

- **Five frontends over one service layer**: loopback HTTP API
  (`crates/api/src/http.rs`), MCP stdio (`bin/hollow-mcp.rs`, no token,
  process-boundary trust), HTML control panel (`panel.rs`/`panel.html`),
  SwiftUI HollowApp (`apps/HollowApp`), `hollow` CLI (`bin/hollow.rs`).
- **Disk layout**: `<data_root>/hollow.db`, `master.key` (0600),
  `api.token` (0600), `appearance.json`, `profiles/<uuid>/data`,
  `browser-theme/` — all confirmed against `README.md` and code.
- **Engine**: themed launches require the vendored engine because branded
  Chrome 137+ ignores `--load-extension` (`browser_theme.rs`); unthemed
  launches fall back to system Chrome. Pin verified on this machine.

## Phase 2 — Security & isolation (validated, with evidence)

- **API defenses**: strict Host allowlist (exactly `127.0.0.1:8787` and
  `localhost:8787`; deliberately not a pattern), verified by unit tests
  including `rejects_a_rebound_host_even_with_a_valid_token` and
  `rejects_a_host_that_merely_mentions_loopback` (`127.0.0.1.evil.com`,
  `0.0.0.0`, `[::1]`, wrong ports all rejected). Duplicate
  `Host`/`Authorization` refused (`AuthError::Ambiguous`). Token check is
  constant-time and length-normalized. **No CORS headers anywhere** —
  `http.rs` notes this is the other half of why the panel token is safe.
- **Token handling**: `api.token` is 0600, never argv/env, fixed 64-hex,
  redacted from `Debug` (`the_auth_never_prints_its_token`), and present
  only in the constant `GET /` panel document
  (`a_stored_value_never_reaches_the_panel_document`,
  `a_path_near_the_panel_does_not_serve_the_document`). **No token leak
  found on any other route — no CVE to flag.**
- **Credential sealing**: passwords sealed XChaCha20-Poly1305 before SQLite,
  AAD bound to row (moving a sealed blob between rows fails to open);
  `ProxyView`/list/summary/debug have **no password field at all** — a
  compile-time boundary (`a_proxy_created_over_http_never_returns_its_password`,
  `no_proxy_route_returns_a_credential`). Swift side: `hasCredentials: Bool`
  plus a write-only draft password, pinned by `WireContractTests`.
- **Key fallback order**: macOS Keychain → file → env (`default_key_sources`),
  1s keychain deadline, and **no silent fallback** — an unavailable preferred
  source is an error naming the source, because silently generating a second
  key would strand every existing row. Headless override via `NO_KEYCHAIN` /
  `HOLLOW_MASTER_KEY`.
- **DNS & SOCKS5**: `--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE
  localhost, EXCLUDE 127.0.0.1, EXCLUDE ::1` applied only when proxied
  (`engine.rs:298`); real-Chrome e2e
  `the_hostname_reaches_the_proxy_unresolved` proves the hostname arrives at
  the SOCKS5 upstream *unresolved* — a local DNS leak fails the test instead
  of rendering anyway.
- **WebRTC**: `--force-webrtc-ip-handling-policy=disable_non_proxied_udp` is
  a default launch flag (`engine.rs:201`); unit tests pin its presence, and
  the escape hatch (`=default` via `extra_args`) is a recorded, deliberate
  setting rather than an accident.
- **Fail-closed proxy**: real-Chrome e2e
  `a_refused_destination_fails_rather_than_going_direct` passed — an
  unreachable destination never falls back to direct routing.
  Loopback/link-local/unspecified/multicast/broadcast destinations are
  refused with `REP_NOT_ALLOWED` **before** the upstream is dialed
  (`a_loopback_destination_is_refused_before_the_upstream_is_asked`,
  `every_spelling_of_loopback_is_refused`,
  `a_link_local_destination_is_refused`). Upstream credentials live only in
  the local endpoint, never in Chrome's command line.
- **Reserved flags**: `RESERVED_ARGS` denies `--user-data-dir`,
  `--remote-debugging-port/address`, `--proxy-server`,
  `--host-resolver-rules`, `--load-extension`, `--disable-extensions`,
  `--homepage` through `extra_args` (400 naming the flag), with caps on
  argument count, bytes, and extension count.

## Phase 3 — Profile & CDP lifecycle (real Chrome)

`sessions.rs` (9 passed) covers the state machine: launch/attach/drive,
second launch refused while running, relaunch after stop, stop-unknown
reported, dead-process lock cleared on launch, killed browser releases its
port, `stop_all` clears every session, post-launch overrides (UA, timezone
via the gateway watcher) reach the page, and
`user_agent_overrides_follow_new_tabs` keeps overrides coherent in new tabs.
Cookie e2e proves jar operations attach only to the running profile's CDP
port (`two_profiles_do_not_share_cookies`; staged import applies on next
launch). Stopped-profile conflicts are unit-pinned as 409
(`a_fingerprint_request_for_a_stopped_profile_is_a_conflict`).

**CDP overlay / agent bar**: overlay e2e passed — a task typed into the bar
reaches the registry and a launched profile carries the bar that starts a
task over the window CDP binding. `overlay.rs` documents why no token is
placed in the page world, so the bar structurally cannot make direct
authenticated HTTP calls from page JavaScript.

## Phase 4 — UI & client integration

- **HollowApp**: 62 Swift tests green, including wire-contract tests against
  real server JSON (snake_case conversion, SameSite passthrough, and the
  407/SOCKS5 unlock banners from the `22540e1` proxy-auth wave).
- **Cookies gating**: import allowed while stopped (server stages it;
  `staged` banner in `CookiesView.swift`); list/export/clear gated on
  `isRunning`, matching server behavior.
- **Theming**: `AppearanceStore::set` regenerates the theme extension at
  `<data_root>/browser-theme/`; `launch.rs` passes it via `--load-extension`
  (theme first, custom extensions after), and a themed launch without the
  vendored engine refuses (`no_vendored_engine`) rather than silently
  dropping the skin. Manifest determinism, contrast, and hostile-name safety
  are unit-pinned in `browser_theme.rs`.

## Gap matrix (residual risks, not defects)

| Area | Status | Note |
|---|---|---|
| Token scope | ✅ pinned | Only `GET /` carries it; unit-tested near-miss paths |
| WebRTC ICE leak | ⚠️ flag-level | Policy flag unit-pinned; no e2e harvests live ICE candidates |
| Keychain fallback | ⚠️ env-dependent | `tmp_file_key_check` is `#[ignore]`d; needs a keychain-capable run to exercise |
| Typing e2e | ⚠️ flaky | `types_into_an_input` races on first keystroke; passes isolated |

