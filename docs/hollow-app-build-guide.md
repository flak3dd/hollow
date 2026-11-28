# Hollow.app — Detailed Build Guide

**Audience:** someone building and running the native macOS shell on an Apple Silicon or Intel Mac.  
**Product:** Hollow — profile-isolated browser automation (`hollow-browser/hollow`).  
**Distribution stance:** **local / ad-hoc only**. No App Store, TestFlight, or notarization in this guide.

Last updated: 2026-09-30 (AEST).

---

## 1. What you are building

HollowApp is a **SwiftUI macOS 14+** executable that:

1. Spawns **`hollow-api`** (Rust) as a child process.
2. Talks to it over **loopback HTTP** with a bearer token.
3. Provides the primary GUI for profiles, proxies, cookies, fingerprint, agents, appearance, and logs.

A double-clickable bundle looks like:

```text
Hollow.app/
  Contents/
    Info.plist
    PkgInfo
    MacOS/
      Hollow              ← SwiftUI launcher (named Hollow, not HollowApp)
    Resources/
      hollow-api          ← Rust HTTP/MCP service binary
```

The entitlements file (`apps/HollowApp/Resources/HollowApp.entitlements`) is
**read** at signing time and deliberately not copied into the bundle — see §11.

**Why `hollow-api` lives in `Contents/Resources`:** putting a second executable under `Contents/MacOS` confuses Gatekeeper about which binary is the app. `ServerController` resolves the API as a bundle resource (and also from checkout / `HOLLOW_API_BIN` when running via `swift run`).

---

## 2. Prerequisites

| Tool | Version / notes |
|---|---|
| **macOS** | 14 Sonoma or newer (Package.swift platform floor) |
| **Xcode / CLT** | Xcode 16+ recommended; Swift **6.0** toolchain |
| **Rust** | Stable (repo pins `rust-toolchain.toml` → `stable` + `rustfmt`/`clippy`). Homebrew `rustc`/`cargo` 1.89+ is fine (the workspace `rust-version` floor; current dependencies need 1.89). |
| **just** | Optional but recommended: `brew install just` |
| **Chrome / Chromium / Brave / Edge** | System browser for live runs; or a vendored engine via `fetch-engine` |
| **Git** | Clone / build from repo root |

Check:

```bash
sw_vers
xcodebuild -version
swift --version
rustc --version && cargo --version
just --version   # optional
ls "/Applications/Google Chrome.app"  # or another supported engine
```

---

## 3. Get the source

```bash
cd /path/to/parent
git clone <your-hollow-remote> hollow   # or use existing checkout
cd hollow
```

Repo root must contain `Cargo.toml`, `apps/HollowApp/`, `justfile`, and `scripts/`.

Default local path used in this project: `/Users/adminuser/hollow`.

---

## 4. One-command app build (recommended)

From the **repo root**:

```bash
# Release Hollow.app (optimised Rust + Swift) + ad-hoc codesign
just bundle

# Faster local smoke (debug Rust + Swift)
just bundle debug

# Open it
open apps/HollowApp/build/Hollow.app
```

Equivalent without `just`:

```bash
./apps/HollowApp/Scripts/bundle.sh          # release (default)
./apps/HollowApp/Scripts/bundle.sh debug
open apps/HollowApp/build/Hollow.app
```

Output path (always):

```text
apps/HollowApp/build/Hollow.app
```

That directory is **gitignored**. Rebuild after Rust or Swift changes.

---

## 5. What `bundle.sh` does (step by step)

Script: `apps/HollowApp/Scripts/bundle.sh`

| Step | Action |
|---|---|
| 1 | Resolve repo root (`Scripts/` → `HollowApp/` → `apps/` → root) |
| 2 | `cargo build -p hollow-api --bin hollow-api` (`--release` or debug) |
| 3 | `cd apps/HollowApp && swift build -c release\|debug` |
| 4 | Locate Swift product `HollowApp` via `swift build --show-bin-path` |
| 5 | Wipe and recreate `build/Hollow.app/Contents/{MacOS,Resources}` |
| 6 | Copy Swift binary → `Contents/MacOS/Hollow` |
| 7 | Copy `Resources/Info.plist` → `Contents/Info.plist` |
| 8 | Install `hollow-api` → `Contents/Resources/hollow-api` (mode `0755`) |
| 9 | Write `PkgInfo` (`APPL????`) |
| 10 | Read `Resources/HollowApp.entitlements` for step 11 (not copied into the bundle) |
| 11 | `codesign --force --sign -` (ad-hoc) in three steps — helper, launcher, bundle seal — then `codesign --verify --strict`. A failure prints the reason and still exits 0 with a warning |

Success message ends with:

```text
Built .../apps/HollowApp/build/Hollow.app
Run it with: open "..."
```

The icon, `Resources/AppIcon.icns`, is generated from `Resources/AppIcon.svg` — the seven-hexagon Hollow mark (one centre hexagon, six around it, in the app's accent blue on the dark rounded plate; the same cluster as the in-app `circle.hexagongrid.fill` status-band symbol). Edit the SVG, then regenerate with:

```bash
just icon          # = apps/HollowApp/Scripts/make-icon.sh
```

(needs `rsvg-convert` from Homebrew `librsvg`, plus macOS's `iconutil`). The `.icns` is build output — never hand-edit it. `bundle.sh` picks the regenerated file up on the next `just bundle`; branded per-profile browser copies rebuild too, because their reuse stamp records the icon's modification time. The pre-2026-11 "eyes" artwork is kept alongside as `AppIcon-legacy-eyes.icns` / `hollow-icon-legacy-eyes.png`.

---

## 6. Development without bundling

Useful when iterating on UI only:

```bash
# Terminal A — API from cargo (optional; the app can spawn its own)
cargo run -p hollow-api --bin hollow-api

# Terminal B — Swift UI (looks up hollow-api in checkout / env)
cd apps/HollowApp
swift run
```

Or open the package in Xcode:

```bash
open apps/HollowApp/Package.swift
```

Run the `HollowApp` scheme. Prefer `bundle.sh` before handing the app to someone else on the same machine.

### Environment overrides (API binary / data)

| Variable | Role |
|---|---|
| `HOLLOW_API_BIN` | Absolute path to `hollow-api` if not using bundle/checkout discovery |
| `HOLLOW_DATA_DIR` | Data root (DB, `master.key`, `api.token`, profiles, engines). App default is Application Support `Hollow/` |
| `HOLLOW_AGENT_BASE_URL` | OpenAI-compatible chat base (e.g. `http://100.67.13.78:9999/v1`) |
| `HOLLOW_AGENT_MODEL` | Model id (e.g. `qwen-abliterated`) |
| `HOLLOW_AGENT_API_KEY` | Optional; empty OK for local unauth vLLM |

---

## 7. Quality gates before you trust a build

```bash
# Rust: fmt + clippy -D warnings + unit tests
just check
# or:
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Swift tests (Harmonica + WireContract, etc.)
just app-test
# or:
cd apps/HollowApp && swift test

# Combined
just check-app

# Live Chrome e2e (slow; needs display + Chrome)
just e2e
# or:
cargo test -p hollow-e2e -- --ignored --test-threads=1
```

CI (`.github/workflows/ci.yml`) runs Rust check + release build and a parallel **Swift** job on `macos-14`. It does **not** run ignored e2e or upload a notarized app.

---

## 8. Optional: vendored Chrome (themed / reproducible engine)

System Chrome drifts. For pinned / themed launches:

```bash
export HOLLOW_DATA_DIR="${HOLLOW_DATA_DIR:-$HOME/Library/Application Support/Hollow}"
just fetch-engine                 # latest Chrome for Testing into data dir
just fetch-engine 154.0.8037.57   # pin a version
```

Script: `scripts/fetch-engine.sh`. Requires `HOLLOW_DATA_DIR` (binaries refuse a silent default). Engines land under `$HOLLOW_DATA_DIR/engines/<version>/`.

---

## 9. First launch checklist

1. `open apps/HollowApp/build/Hollow.app`
2. If Gatekeeper complains about an unidentified developer: **System Settings → Privacy & Security → Open Anyway**, or right-click → Open (ad-hoc signature reduces but does not eliminate prompts).
3. App should start **hollow-api**, create Application Support data (`hollow.db`, `api.token`, optionally `master.key`), and show Server **ONLINE**.
4. Create a profile → Launch → confirm a Chrome window with that profile’s user-data dir.
5. Day-to-day local agent runs live on **Profile → Agent**. The sidebar **Agents** hub is for endpoints, Browser Use Cloud, recipes, and task history; configure `base_url` / `model` there for a local OpenAI-compatible server.

---

## 10. Release vs debug builds

| | `just bundle` / `bundle.sh` | `just bundle debug` |
|---|---|---|
| Rust | `target/release/hollow-api` | `target/debug/hollow-api` |
| Swift | `swift build -c release` | `swift build -c debug` |
| Speed | Slow compile, faster runtime | Fast compile |
| Use | Daily driver / hand-off | Iteration / smoke |

Workspace release profile (Cargo.toml): `opt-level = 3`, thin LTO, strip debuginfo, `panic = abort`.

---

## 11. Codesign and entitlements

- Bundle script uses **ad-hoc** identity: `codesign --sign -`.
- Entitlements file (when present): `apps/HollowApp/Resources/HollowApp.entitlements`.
- **Do not copy the entitlements file into `Contents/`.** `codesign` walks the
  bundle looking for nested code, sees the stray plist, and aborts with
  `code object is not signed at all / In subcomponent: …HollowApp.entitlements`.
  Because the whole chain is `&&`-joined, that also skipped the launcher
  signature and the bundle seal (`Contents/_CodeSignature/CodeResources`), so the
  app came out with only SwiftPM's own ad-hoc signature and `spctl` reported
  *"code has no resources but signature indicates they must be present."* The
  entitlements are read from the source path instead; a copy inside the bundle
  is never needed at runtime.
- Signing is three steps — nested `hollow-api`, launcher, then the bundle — and
  the script verifies the seal with `codesign --verify --strict` afterwards.
- **App Sandbox is off** on purpose so the shell can spawn `hollow-api` and reach the data directory (see threat ADR).
- This is **not** Developer ID, not notarized, not App Store. Do not ship outside your own machines without a separate signing plan.

---

## 12. Troubleshooting

| Symptom | Likely cause | Fix |
|---|---|---|
| `bundle.sh` fails on cargo | Missing Rust toolchain | `rustup` / Homebrew rust; `rustc --version` |
| Swift build fails | Old Xcode / wrong Swift | Install Xcode 16+; `xcode-select -s /Applications/Xcode.app` |
| App opens then Server stays OFFLINE | `hollow-api` missing or crash | Check Logs tab; rebuild bundle; run `cargo run -p hollow-api` manually |
| Every button is greyed out / does nothing | The API server is not running, and every control is gated on `serverState.isRunning` | Server tab → **Start** (retryable after a failed start since the `.failed`-guard fix); the Log tab says why the last start failed |
| Status says online but every click errors | The server died after it was ready; the app reports the exit and drops its client, so press **Start** again and check the Log tab for the exit status |
| “App is damaged” | Quarantine + unsigned | Ad-hoc resign via `bundle.sh`; clear quarantine: `xattr -dr com.apple.quarantine apps/HollowApp/build/Hollow.app` |
| Chrome never launches | No engine found | Install Chrome or `just fetch-engine` with `HOLLOW_DATA_DIR` set |
| `Could not launch that profile themed: no_vendored_engine` | `$HOLLOW_DATA_DIR/engines/current` is missing, and a themed launch refuses rather than silently ignoring the skin | `HOLLOW_DATA_DIR=~/Library/Application\ Support/Hollow just fetch-engine`, then press Start again; an *unthemed* launch still works on a system Chrome |
| `Could not launch that profile: proxy … 407 Proxy Authentication Required` | The profile's proxy is up but wants credentials, and its record has none (`has_credentials: false`) | Add username/password in the Proxies tab (`PUT /proxies/{id}`), or clear the profile's proxy to browse direct |
| Agent tasks fail model call | Wrong base URL / model | Point at OpenAI-compat `/v1`; confirm `…/chat/completions` |
| Port already in use | Stale hollow-api | Quit Hollow.app; `pkill -f hollow-api` carefully |
| e2e flakes | Parallel Chrome | Always `--test-threads=1` |

Manual resign (if you only changed resources):

```bash
codesign --force --sign - --timestamp=none apps/HollowApp/build/Hollow.app
```

---

## 13. Clean rebuild

```bash
cd /Users/adminuser/hollow   # or your root
cargo clean
rm -rf apps/HollowApp/.build apps/HollowApp/build
just bundle debug            # or release
open apps/HollowApp/build/Hollow.app
```

---

## 14. Related docs in-repo

| Doc | Purpose |
|---|---|
| `README.md` | Product overview, API, security, roadmap |
| `docs/adr/2026-09-30-threat-model.md` | Threat / trust boundaries |
| `docs/validator-checks.md` | Fingerprint check catalog |
| `docs/superpowers/plans/2026-09-30-hollow-completion.md` | Backend completion plan |
| `docs/superpowers/plans/2026-09-30-hollowapp-ui-ux.md` | UI/UX enhancement plan |
| `apps/HollowApp/Scripts/bundle.sh` | Canonical assembler |
| `justfile` | `check`, `e2e`, `bundle`, `app-test`, `fetch-engine` |

---

## 15. Minimal “I just want the app” recipe

```bash
brew install just            # once
cd /Users/adminuser/hollow
just check-app               # optional confidence
just bundle                  # release Hollow.app
open apps/HollowApp/build/Hollow.app
```

That is the supported local path: **Rust API + Swift shell → ad-hoc `.app` → Open.**
