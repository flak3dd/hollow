# Validator check catalog

Stable check identifiers emitted by `hollow_validator::check`. Callers (HTTP
fingerprint, MCP, `hollow-validator` CLI) should key on `Finding.check`, not on
summary prose — summaries may be reworded without a breaking change; ids are
frozen.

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

Source of truth: `crates/validator/src/lib.rs` (`check` and its helpers).

## CLI

```sh
hollow-validator --port <cdp> --expect expectation.json
```

Prints the full `Report` JSON (findings + snapshot) on stdout. Exit `0` when
`Report::is_clean()` (coherent); exit `1` when there are findings or when
attach / collect / argument parsing fails.
