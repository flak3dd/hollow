# ADR: Phase 7 threat model (lite)

- **Status:** Accepted
- **Date:** 2026-09-30
- **Context:** Finish Hollow as a usable local macOS product without changing the
  intentional security model. This ADR records threats, mitigations, and
  deliberate non-goals so README security notes and recovery behaviour stay
  honest. It documents existing behaviour; it does not introduce a new sandbox,
  distribution identity, or spoofing stack.

## Decision

Keep the current trust boundaries. Document them here. Extend recovery tests
for stale locks and dead-browser reclaim; do not dismantle loopback+token,
fail-closed proxy/DNS, or sealed credentials.

## Threats and mitigations

| Threat / surface | Mitigation (as shipped) | Residual risk |
|---|---|---|
| **Loopback HTTP API** — a local web page drives browsers via the API | Bind is loopback-only and not caller-configurable. Bearer token in `api.token` (`0600`); never argv/env. `Host` check for loopback spellings; duplicate `Host` / `Authorization` refused. No CORS headers on mutating routes. | Malware already running as the user can read the token file. |
| **Control panel `GET /`** — serves HTML that embeds the token | Unauthenticated on purpose for the keyboard user. Readable only same-origin: no CORS; DNS rebinding blocked by `Host`. Token in exactly one response; document is a constant given the skin; fail-closed JS string rendering. | Same-user local malware; user who copies the token out of the panel. |
| **MCP stdio** — tools with the same power as HTTP, no bearer | Process boundary is the trust boundary: a client launches `hollow-mcp` as a child. Same redaction guarantees as HTTP (`ProxyView` has no password). Do not expose stdio MCP on multi-user hosts. | Any process that can spawn or talk to that child inherits full API power. |
| **Sealed proxy credentials** | Passwords sealed with XChaCha20-Poly1305 before SQLite; bound to row via AAD. List/summary and `Debug` never return plaintext. `update_proxy` replaces credentials (omit clears). | Whoever holds the master key can decrypt; key loss is permanent. |
| **Fail-closed proxy / DNS** | Upstream failure never falls back to direct. Local endpoint refuses loopback/link-local destinations. Proxied Chrome launched with host-resolver rules so host DNS does not see browsed names (loopback exemptions are load-bearing). | Misconfiguration that disables proxying or resolver rules leaks identity/DNS. |
| **Unsigned archives** | Format is unsigned; checksum detects truncation, not a malicious author. Path traversal on unpack refused. Import assigns a **new** profile id. | A crafted archive from an untrusted source can still carry hostile profile data inside the engine `data/` tree once imported — treat archives as untrusted input. |
| **Cookie jar** | Cookie HTTP/MCP ops require a **running** profile and attach only to that profile’s CDP port. Never cross profiles. Import skips bad lines and caps `MAX_COOKIES_PER_IMPORT`. Cookie values are secrets on loopback under the same Host/token gate. | Same as API: token holder can read/write the live jar of a running profile. |
| **Master key: keychain vs file** | Bins resolve keychain (macOS, unlocked login) → `0600` `master.key` → `HOLLOW_MASTER_KEY`. No second generated key that would strand rows. | Unlocked keychain or readable data dir exposes sealed proxy passwords. Headless/CI uses file/env by design. |
| **`agent.json` / `browser-use-config.json`** | Agent OpenAI-compatible key lives under data root as `agent.json` mode `0600` (or `HOLLOW_AGENT_*` for scripts); config view reports presence only. HollowApp stores Browser Use Cloud settings at `<data_root>/browser-use-config.json` (API key material). Separate surfaces from the HTTP bearer and the master key. | Files under the data root are readable by same-user malware; Browser Use config is app-local JSON — protect the data directory. Prefer env for CI; do not commit these files. |
| **App sandbox off** | `HollowApp.entitlements` sets `com.apple.security.app-sandbox` to **false** intentionally so the app can spawn `hollow-api` / Chrome and use the shared data directory. | The app is not App-Sandbox-isolated from the user’s files; rely on OS user boundaries and the API token model. |
| **Ad-hoc codesign** | `Scripts/bundle.sh` signs with `codesign -` only. Local/ad-hoc; Gatekeeper may still warn. No App Store, TestFlight, Developer ID, or notarization in this cycle. | Not Gatekeeper-clean distribution; do not claim otherwise. |
| **Fingerprint spoofing** | **Out of scope.** Phase 6 validator is diagnostic only (reports leaks; does not patch or hide). | Bot-detection evasion is a different product/threat model. |

## Crash recovery (documented behaviour)

Recovery is “good enough” for local use; no orphan-profile GC product beyond what already exists.

1. **Stale profile lock** — A crash can leave a `profile_locks` row whose pid is gone. Next launch treats the lock as `Stale`, clears it, and proceeds (`SessionManager::assert_launchable`). Covered by e2e `a_lock_left_by_a_dead_process_is_cleared_on_launch`.
2. **Stop then relaunch** — `stop` clears the lock and releases the debug port so the same profile can start again. Covered by `a_profile_can_be_relaunched_after_being_stopped` and the killed-browser e2e below.
3. **Dead browser / reap** — `Launcher::launch` / `debug_port` call `reap()` so an exited Chrome does not permanently claim `AlreadyRunning` in the API launcher map (unit-tested in `launch.rs`). Gateway path: after an external SIGKILL, `stop` reaps the still-held `Child` (the pid may be a zombie until then), releases the debug port, and clears the lock; relaunch succeeds. Covered by e2e `a_killed_browser_releases_its_port_and_can_be_relaunched`.
4. **Idle TTL** — `SessionManager::reap_idle` stops sessions past their per-session TTL.

Not claimed: automatic heal if the in-memory session map still holds a live session while Chrome is dead without a `stop` (caller must stop or restart the API process). Process-wide restart clears in-memory state; on-disk stale locks are cleared on the next launch as above.

## Consequences

- README Phase 7 is **done-as-documented (lite)** — this ADR + recovery e2e, not a redesigned security stack.
- Future changes that weaken a row in the table (non-loopback bind, token in env/argv, CORS for the API, sandbox-on that breaks child spawn, “spoofing helpers”) need a new ADR and an explicit product decision.
- Spark / Browser Use Cloud positioning remains a separate decision (`2026-09-30-hollow-spark` when landed); secret surfaces above still apply.

## References

- README [Security notes](../../README.md#security-notes)
- Design security table: `docs/superpowers/specs/2026-09-30-hollow-completion-design.md`
- Recovery e2e: `crates/e2e/tests/sessions.rs`
- Launcher reap: `crates/api/src/launch.rs` (`reap`, `debug_port`, `launch`)
