# Windows safety and porting notes

Review date: 22 November 2026. This is a source review, not a Windows runtime test or a security certification. The WPF client is a development prototype and is not suitable for sensitive or production data. The relevant Rust service files are in the main Hollow repository; the standalone Windows source bundle does not include the service.

## Safety gates in this client

The following buttons are deliberately disabled pending service fixes: profile deletion; cookie import, export, deletion and clearing; agent task submission and provider changes; archive import and export; and appearance writes. The underlying service and other clients are **not** changed by these UI gates and may still expose these operations. Remaining actions, including launch, stop, profile and library editing, task cancellation requests and diagnostic reads, are experimental, not verified safe. A stop request is followed by a running-state check, but this still does not prove process ownership or guarantee that the state remains unchanged.

## Porting blockers

- `crates/profile/src/engine.rs` uses Unix-specific permission APIs and macOS browser discovery. Windows needs browser discovery, executable and packaging handling.
- `crates/supervisor/src/lock.rs` and `crates/supervisor/src/spawn.rs` depend on Unix locking, file descriptors and signals. Windows needs real cross-process leases, verified ownership, safe shutdown and crash recovery—not no-op replacements.
- Token and key files need a reviewed Windows DACL and secure secret-storage lifecycle. Review browser profiles, staged cookies, exports and the database as well. Loopback plus a bearer token cannot identify a malicious listener on the chosen port.
- Archive handling needs Windows-specific path validation, including drive-relative paths, alternate streams, reserved names and reparse-point/filesystem behavior. A source branch handling a drive-relative path can currently panic.

## Service correctness and security issues identified

These are static findings; race and failure cases were not reproduced against a running service. Address them in the service and verify them with tests before removing the corresponding UI gates.

1. **Profile deletion and process leases.** The HTTP deletion path deletes the profile database row but does not reliably remove its browser data directory. A stop request can return success for a browser owned by another service instance, and deletion can remove the row while that browser remains active. Require a safe cross-process stop and verified data deletion, report failures, and preserve the record when shutdown or deletion cannot be completed.
2. **Concurrent edits.** Profile settings, proxy/identity entries and appearance settings can be replaced by a stale draft. A profile timestamp preflight does not prevent another client changing settings before the subsequent update. Add server-enforced revisions or conditional writes checked atomically with the update. Preserve drafts and expose conflicts. The client also cannot currently reopen an unsaved profile draft through the list after another client deletes that profile.
3. **Agent tasks and credentials.** A provider can change after the user reviews it but before task start; bind submission to a server-enforced configuration revision. A cancellation can be reported before the worker stops, allowing concurrent reuse, and an in-flight step may change task state again. Do not release the profile until the worker has actually stopped. The service can retain password-bearing fill actions in readable task history; redact secrets in recording, history and API responses. A malformed or unreadable agent configuration can fall back to defaults and be overwritten by a configuration save; fail closed and preserve the original file instead.
4. **Cookie safety and diagnostics.** The staged-import queue can evict the oldest batch at capacity without telling the user. Make capacity and eviction explicit and atomic. A reused debug port is not a reliable session identity: use a unique session ID and enforce it atomically on destructive operations. Use restrictive Windows ACLs for temporary and final exports. The fingerprint collector can return a partial probe while reporting it as verified; report per-pass completeness. The current read-only cookie and fingerprint views can still show stale or incomplete results.
5. **Archive safety.** Export can silently skip unreadable or disappearing files, and a launch can race a stopped-profile export. Fail incomplete exports and hold an appropriate lease throughout. Inspection and import operate on a mutable path, rather than the same immutable bytes; stage privately and bind the import to the inspected content. Imported extension paths can resolve to executable local extensions; clear or quarantine them for explicit review. Protect archive data and temporary files with appropriate Windows ACLs.
6. **Appearance persistence.** The service can change its in-memory appearance before persistence fails; a later load can look saved even when disk still has older settings. Make persistence failure explicit and retryable, and use atomic conflict-aware updates.
7. **Identity and network behavior.** Verify IANA time zones in the service and report override-application failures; the client checks locally but cannot guarantee the browser will accept a zone. The saved numeric UTC offset is metadata; browser behavior derives from the timezone. Test SOCKS remote-DNS transitions, proxy credential replacement and locale consistency on Windows. A proxy or fingerprint setting does not guarantee privacy or anonymity.

## Validation before enabling actions

Build and run the actual Windows service and WPF client on supported Windows versions using isolated fixtures. Add automated service tests for the failure and concurrency cases above, then perform end-to-end browser, proxy, cookie, archive and agent tests. Verify accessibility, keyboard navigation, resizing, recovery after service failure, security boundaries, installation, signing and updates. Do not infer macOS feature parity from the current screen list or cross-compilation.

Subscription checkout, access-key issuance and delivery, recurring entitlements and cancellation policy are separate unfinished work. The website checkout remains disabled.
