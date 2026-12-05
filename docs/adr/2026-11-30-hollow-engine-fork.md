# ADR: Hollow engine fork for engine-level fingerprinting

**Date:** 2026-11-30
**Status:** Accepted & Shipped on macOS arm64 (Phases 0–4 complete; Chromium `146.0.7680.31-hollow.1` built, packaged, and E2E-verified)

## Context

Hollow applies a profile's fingerprint today through three layers:

1. Command-line flags at launch (`hollow-profile` `engine.rs`).
2. CDP `Emulation`/`Network` domains applied per target by the gateway's
   tab watcher (`hollow-gateway` `overrides.rs`).
3. A document-start script injected into every page, iframe, and worker,
   carrying the seeded Canvas 2D / Web Audio / ClientRects / MediaDevices
   noise and the navigator hardware fields.

Layers 2 and 3 are applied **after** the browser process starts, per target,
with a watcher that races every new target using `waitForDebuggerOnStart`.
The injected script is cloaked (`Function.prototype.toString`) but it exists
in the page's JS heap: it is the layer a fingerprinting page can, in
principle, detect. Engine-level approaches (Donut's Wayfern) set these
values inside Chromium itself, before any page script runs, with no
injection and no per-target race.

## Decision

Hollow will own a thin Chromium fork ("Hollow engine") whose only job is to
read the profile's frozen fingerprint contract at startup and apply it
natively. Donut's Wayfern is treated as a benchmark, not a dependency: it
is a direct competitor's engine and its licensing is not permissive.

The wire contract is `hollow_core::FingerprintSpec`, versioned
(`FINGERPRINT_SPEC_VERSION`), serialized as `fingerprint.json` beside the
profile manifest (mode 0600, atomic write) and passed to the engine as
`--hollow-fingerprint=<path>`. The path - not the user agent - is what goes
on the command line, per the process-table visibility note in `overrides.rs`.

## Invariants

1. **Hash stability.** A given `noise_seed` produces identical Canvas 2D /
   Web Audio / ClientRects hashes under injection and under the engine.
   Agent memories, playbooks, and validator baselines key on those hashes.
   The fork ports the seeded PRNG verbatim; golden-vector parity is a
   release gate.
2. **Version refusal.** A spec whose `v` a build does not know is an error,
   never a best-effort parse (`FingerprintSpec::from_json`).
3. **No behavior change on stock engines.** `Vendored`/`System` profiles
   keep the injected path until the fork is default; the fork is opt-in per
   profile first.
4. **The validator stays the arbiter.** The 10-gate coherence audit passes
   identically in both modes; the gateway additionally verifies the engine
   applied the spec (readback of UA hints, WebGL renderer, one seeded
   canvas sample) and fails the launch if it did not.
5. **Minimal patch surface.** Every Chromium patch is a permanent rebase
   liability; the patch set stays as small as the contract allows.

## Phases

- **Phase 0 (this ADR):** `FingerprintSpec` contract, atomic 0600 writer in
  `ProfileManager`, golden JSON tests. Shipped with zero behavior change.
- **Phase 1:** `EngineKind::Hollow` discovery via an engine manifest marker,
  `--hollow-fingerprint` in `launch_args`, engine-aware `OverrideMode`
  (`Injected` / `Native`) in the gateway, `verify_native()` readback,
  per-profile engine choice in the store and API.
- **Phase 2:** the Chromium patch set: spec load, UA + Client Hints
  (porting `derive_user_agent_metadata` verbatim), navigator hardware,
  WebGL via `gpu::GPUInfo`, the seeded-noise PRNG, locale/timezone/
  geolocation. macOS arm64 first.
- **Phase 3:** parity and verification: golden vectors, `engine=hollow` e2e,
  validator green with the gateway idle.
- **Phase 4:** rollout - opt-in, soak one Chromium release cycle, flip the
  default for new profiles, keep `Vendored` forever as fallback.

## Consequences

- The fork adds ongoing rebase cost per Chromium release (est. 2-5 days
  each), gated by the golden-vector suite.
- `overrides.rs` remains until Phase 4 completes, carrying both modes.
- The spec file is written at launch time so it always reflects the
  *effective* settings (including proxy geo hints), not the stored ones.

---

## Addendum (2026-11-30): Phase 3 Parity & Leak Audit Findings

### 1. Golden-Vector Byte Parity (Invariant 1)

Canonical golden vectors are checked into both repositories and verified to be
byte-identical on every run of `just parity-gate` (`scripts/parity-gate.sh`):

- `crates/gateway/tests/fixtures/fingerprint_golden_vectors.json` (Hollow)
- `../hollow-engine/tests/golden_vectors.json` (Hollow Engine fork)

Three independent implementations are verified byte-for-byte against the same
fixture:

1. **Rust reference & config derivation** (`crates/gateway/tests/golden_parity.rs`):
   `derive_platform`, `derive_user_agent_metadata`, GREASE brand lists, locale
   normalization, `FingerprintSpec::from_overrides`/`from_json`, and pure-Rust
   PRNG checks across 7 64-bit seeds (including `0`, `128`, `0x9E3779B9`,
   hi/lo XOR-zero folding `0x1122334411223344`, `0x123456789ABCDEF0`,
   `u64::MAX`, and `42`).
2. **Actual emitted document-start JS** (`build_footprint_script` executed in
   V8 via Node.js DOM shim inside `golden_parity.rs`): confirms SHA-256 and
   FNV-1a parity for full 64x32 Canvas 2D RGBA buffers, sub-region
   `getImageData(8, 4, 24, 16)` with right-column neighbor continuity, 512-sample
   IEEE-754 `Float32Array` Web Audio channels, `DOMRect` sub-pixel deltas, and
   `MediaDevices` spoofing.
3. **C++20 fork library** (`../hollow-engine/components/hollow_fingerprint`
   compiled under `-fno-exceptions -fno-rtti -Wall -Wextra -Werror -Wpedantic`):
   confirms bit-identical SHA-256 and FNV-1a outputs across all 7 seeds, 7
   UA/GREASE vectors (including `HeadlessChrome` & iOS exclusion), and 3
   `Accept-Language` vectors.

### 2. Observational & Validator Equivalence (Invariant 4)

- `crates/e2e/tests/hollow_parity.rs` proves via a recording CDP mock target
  that `OverrideMode::Native` issues **zero** `Page.addScriptToEvaluateOnNewDocument`
  registrations and **zero** `Network.setUserAgentOverride` / `Emulation.*`
  identity commands, while passing `verify_native`, `hollow_validator::collect`
  + `check`, and the unchanged 10-gate `evaluate_coherence` audit (`CoherenceBand::Ready`,
  10/10 `GateStatus::Pass`, identical score and per-gate verdicts to `Vendored`).
- `crates/e2e/tests/browser.rs` adds two real-browser `engine=hollow` E2E tests
  (`hollow_engine_conformance_via_validator_with_gateway_idle` and
  `hollow_engine_vs_vendored_injected_canvas_audio_rects_byte_parity`), gated by
  `HOLLOW_E2E_REQUIRE_HOLLOW=1` on fork release builds.

### 3. Security & Leak Audit Results

Verified automatically by `crates/e2e/tests/leak_audit.rs` on every `cargo test`
and `just parity-gate`:

| Surface | Finding / Guarantee | Status |
| --- | --- | --- |
| **On-disk spec permissions** | `ProfileManager::write_fingerprint_spec` performs atomic `tmp + rename` with explicit Unix mode `0600` on creation and overwrite; zero `.tmp` residue left behind. | **PASS** |
| **Process table (`ps` argv)** | `Engine::launch_args` never emits `--user-agent`, `--lang`, timezone, geolocation coordinates, WebGL strings, noise seed, or upstream proxy credentials for any `EngineKind`. `--hollow-fingerprint=<path>` is emitted exclusively for `EngineKind::Hollow`. | **PASS** |
| **Extra-args bypass guard** | `BrowserSettings::validate` and `settings_args` reject `--hollow-fingerprint`, `-hollow-fingerprint`, and uppercase variants via `RESERVED_ARGS`. | **PASS** |
| **Schema version refusal** | Both Rust (`FingerprintSpec::from_json`, `Engine::vendored` manifest check) and C++ (`ParseFingerprintSpecJson`, `ChromeMainDelegate::BasicStartupComplete`) fail closed on missing or non-`1` `v` / `spec_schema`. | **PASS** |
| **Missing fork handling** | `Engine::discover_hollow` and `Launcher` return `NoHollowEngine` (`501`) rather than silently launching unmasked on a stock engine. | **PASS** |
| **Child-process propagation** | Patch 1 opens `fingerprint.json` `O_RDONLY \| O_CLOEXEC` in the browser process and shares the read-only POSIX file descriptor (`kHollowFingerprintDescriptor` via `CreateDefaultPosixFilesToMap` + `pread` at offset `0`) to renderer, GPU, and utility helper processes so macOS Seatbelt children initialize `hollow_fingerprint` with zero filesystem syscalls. | **PASS** |

---

## Addendum (2026-12-05): Phase 4 Binary Soak, Seatbelt FD Propagation & Rollout

### 1. macOS arm64 Fork Binary (`146.0.7680.31-hollow.1`) & Patch Series (`0001..0009`)

The full 9-patch Chromium `146.0.7680.31` series in `../hollow-engine/patches/` is compiled, ad-hoc signed, packaged (`dist/146.0.7680.31-hollow.1/hollow-engine-mac-arm64.zip`), and installed under `<dataRoot>/engines/146.0.7680.31-hollow.1`:

- **`0001-spec-load.patch`:** Browser-process `O_RDONLY | O_CLOEXEC` open + strict `v == 1` validation + POSIX `kHollowFingerprintDescriptor` inheritance (`pread` from offset `0`) across macOS Seatbelt helper processes (`chrome_exe_main_mac.cc` initializes Seatbelt before `BasicStartupComplete`).
- **`0002-ua-and-client-hints.patch`:** Native `User-Agent`, `Sec-CH-UA*` Client Hints (`DeriveUserAgentMetadata` with GREASE brands and `HeadlessChrome` exclusion), and profile `Accept-Language`.
- **`0003-navigator-hardware.patch`:** Native `NavigatorBase::platform` (covering Reduced-UA desktop, iframes, and workers) + `NavigatorID::platform`, `hardwareConcurrency`, `deviceMemory`, `maxTouchPoints`, `Screen` geometry/colorDepth, `devicePixelRatio`, and `NetworkInformation` (`4g` / RTT).
- **`0004-locale-timezone-geolocation.patch`:** Native `navigator.languages`, ICU `TimeZoneController`, and `GeolocationProviderImpl`.
- **`0005-webgl-gpu-info.patch`:** Native `gpu::GPUInfo`, `WEBGL_debug_renderer_info` (`UNMASKED_VENDOR_WEBGL` / `UNMASKED_RENDERER_WEBGL`), `MAX_TEXTURE_SIZE`, and WebGPU `GPUAdapterInfo`.
- **`0006-seeded-noise-prng.patch` & `0008-canvas-blob-noise.patch`:** Seeded bit-exact noise across `getImageData`, `toDataURL`, `HTMLCanvasElement::toBlob`, `OffscreenCanvas::convertToBlob`, Web Audio `AudioBuffer`, `DOMRect` (`Element` / `Range`), and `MediaDevices::enumerateDevices`.
- **`0007-gn-build-graph-fix.patch`:** Wires `//components/hollow_fingerprint` into `//chrome:dependencies`.
- **`0009-fd-seatbelt-and-coherence.patch`:** Default network-context `accept_language` fallback, CSS `MediaValues::CalculateDeviceWidth/Height` alignment, `LocalFrame::DevicePixelRatio` parity, and `FontCache` cross-OS sentinel font isolation (`IsBlockedHostOsFont`).

### 2. Phase 4 Engine Selection Policy

`ProfileEngine` supports three explicit modes across `hollow-core`, `hollow-profile`, `hollow-api`, and `HollowApp`:

- **`Vendored` (`"vendored"`, default):** Automatically prefers an installed `Hollow` engine under `<dataRoot>/engines/` (`OverrideMode::Native`, zero injected scripts) and falls back seamlessly to stock Chrome for Testing / system Chrome (`OverrideMode::Injected`) when Hollow Engine is not installed.
- **`Hollow` (`"hollow"`):** Strict native lock — fails closed (`501 NoHollowEngine`) rather than launching on a stock engine if the fork is absent.
- **`Stock` (`"stock"`):** Explicit stock Chrome for Testing / system browser fallback (`Engine::discover_stock`, `OverrideMode::Injected`) even when Hollow Engine is installed.

### 3. Real-Browser Binary Soak (`HOLLOW_E2E_REQUIRE_HOLLOW=1`)

All three real-browser E2E suites in `crates/e2e/tests/browser.rs` pass against the compiled `Hollow Chromium.app` binary:

1. `hollow_engine_conformance_via_validator_with_gateway_idle` — passes `hollow_gateway::verify_native`, all 38 `hollow_validator` checks (`0` findings), and 10/10 coherence gates (`CoherenceBand::Ready`) with the gateway completely idle.
2. `hollow_engine_vs_vendored_injected_canvas_audio_rects_byte_parity` — confirms byte-for-byte identical hashes across `getImageData`, `toDataURL`, `toBlob`, `OffscreenCanvas.convertToBlob`, Web Audio `AudioBuffer`, `DOMRect`, and `navigator.mediaDevices` between native `Hollow Chromium.app` and injected `Vendored` Chrome.
3. `hollow_engine_rejects_corrupt_and_wrong_version_spec_at_startup` — confirms immediate non-zero exit with zero bound DevTools ports on corrupt JSON or unsupported `v` (`999`).
