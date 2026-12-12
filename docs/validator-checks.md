# Validator check catalog

Stable check identifiers emitted by `hollow_validator::check`, plus
`cleanip.ip_assessment` from the health-check lookup. Callers (HTTP
fingerprint, the health check, `hollow-validator` CLI) should key on
`Finding.check`, not on summary prose — summaries may be reworded without a
breaking change; ids are frozen.

Severities:

| Severity | Meaning |
|----------|---------|
| `fatal` | A single value that identifies the browser as automated (or a hard contradiction). |
| `warning` | Inconclusive alone; meaningful alongside others. |
| `info` | Oddity worth recording, not a detection signal. |

Some checks raise different severities depending on the [`Expectation`]
(`headless_expected`, `software_gpu_expected`) or on the observed value
(`navigator.webdriver` true vs undefined). Those are noted below.

## Catalog

| Check id | Typical severity | What it detects |
|----------|------------------|-----------------|
| `automation.globals` | fatal | Window globals left by automation frameworks (`cdc_`, Playwright, Selenium, …). |
| `automation.webdriver` | fatal / warning | `navigator.webdriver` is `true` (fatal) or undefined rather than `false` (warning). |
| `automation.webdriver_attribute` | fatal | The document element carries a `webdriver` attribute. |
| `automation.iframe_cdc` | fatal | A fresh same-origin iframe exposes `cdc_`-prefixed instrumentation properties. |
| `os.headless_user_agent` | fatal / info | User agent contains `Headless`. Fatal unless `headless_expected`. |
| `os.headless_ua_brands` | fatal | `userAgentData` brands include Headless. |
| `os.platform_ua_mismatch` | fatal | `navigator.platform` and the user agent name different operating systems. |
| `os.client_hints_ua_mismatch` | fatal | `navigator.userAgentData.platform` and the user agent disagree on OS. |
| `os.unexpected_platform` | warning | Browser OS token does not match `Expectation.host_os`. |
| `gpu.software_renderer` | fatal / info | WebGL reports a software renderer. Fatal unless `software_gpu_expected`. |
| `gpu.no_debug_renderer_info` | warning | `WEBGL_debug_renderer_info` is unavailable. |
| `gpu.no_renderer` | warning | No WebGL renderer string was obtainable. |
| `os.no_plugins` | warning | `navigator.plugins` is undefined. |
| `os.empty_plugins` | warning | `navigator.plugins` is empty. |
| `os.no_chrome_object` | warning | `window.chrome` is missing. |
| `os.permission_inconsistency` | warning | `Notification.permission` and `permissions.query` disagree. |
| `os.hardware_concurrency_zero` | warning | `navigator.hardwareConcurrency` is 0. |
| `os.hardware_concurrency_absurd` | info | `navigator.hardwareConcurrency` is implausibly high. |
| `os.device_memory` | warning | `navigator.deviceMemory` is not positive. |
| `os.no_screen` | warning | No screen dimensions were readable. |
| `os.zero_screen` | warning | Reported screen size is zero in at least one dimension. |
| `os.avail_wider_than_screen` | info | `screen.availWidth` exceeds `screen.width`. |
| `os.no_languages` | warning | `navigator.languages` is undefined. |
| `os.empty_languages` | warning | `navigator.languages` is empty. |
| `os.app_version_mismatch` | warning | `navigator.appVersion` is not derived from the user agent as Chrome does. |
| `os.touch_points_mismatch` | warning | Mobile user agent reports `navigator.maxTouchPoints == 0`. |
| `gpu.os_renderer_mismatch` | fatal | WebGL unmasked renderer contradicts the OS claimed by the user agent. |
| `automation.tostring_tamper` | fatal | `Function.prototype.toString` exposes own symbols or leaks wrapper source across a same-origin iframe. |
| `browser.kernel_lag` | fatal / warning | Claimed Chrome milestone in User-Agent diverges from installed engine binary (`>4` warning, `>8` fatal). |
| `browser.missing_google_chrome_brand` | warning | Desktop Chrome UA omits `"Google Chrome"` in `navigator.userAgentData.brands` (unpatched CfT signal). |
| `entropy.font_os_mismatch` | fatal | Detected OS-sentinel fonts contradict the OS claimed by the user agent. |
| `entropy.webgpu_leak` | fatal | `navigator.gpu` WebGPU adapter `vendor`/`architecture` contradicts claimed OS or WebGL vendor. |
| `gpu.param_model_mismatch` | warning | WebGL `MAX_TEXTURE_SIZE` is implausibly small for the claimed GPU model. |
| `entropy.connection_contradiction` | warning | `navigator.connection.rtt` is outside realistic network bounds. |
| `os.dpr_mismatch` | warning | CSS `matchMedia('(device-width)')` disagrees with `screen.width` or `devicePixelRatio` is invalid. |
| `os.pdf_viewer_disabled` | warning | `navigator.pdfViewerEnabled` is `false` despite non-empty desktop PDF plugins. |
| `media.h264_missing` | warning | Proprietary H.264 playback (`avc1.42E01E`) is unsupported. |
| `network.webrtc_host_leak` | fatal | WebRTC ICE exposed a raw non-mDNS host IP while `Expectation.proxied` is true. |
| `locale.quality_weight_leak` | fatal | `navigator.languages` contains raw HTTP `;q=` quality weights. |
| `cleanip.ip_assessment` | warning / fatal | cleanip.io purity grade for the profile's exit IP. A and A+ pass (no finding). B and C warn. D and F fail. A missing key, rate limit, or transport error is unknown and emits no finding. The lookup runs through the profile proxy (`HOLLOW_CLEANIP_API_KEY`); without a key the health check links `https://cleanip.io/<exit-ip>`. |

Most rows are emitted by `hollow_validator::check`. `cleanip.ip_assessment` is emitted by the health-check lookup in `crates/validator/src/cleanip.rs`, because it needs the exit IP rather than a page probe. The id is still a stable `Finding.check`.

Source of truth: `crates/validator/src/lib.rs` (`check` and its helpers) and `crates/validator/src/cleanip.rs`.

## CLI

```sh
hollow-validator --port <cdp> --expect expectation.json
```

Prints the full `Report` JSON (findings + snapshot) on stdout. Exit `0` when
`Report::is_clean()` (coherent); exit `1` when there are findings or when
attach / collect / argument parsing fails.
