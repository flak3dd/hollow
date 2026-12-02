# Hollow Browser for Windows (Native WPF · .NET 10)

Native Windows 10/11 WPF desktop client for Hollow Browser, styled with the **Midnight Atlas** dark theme (with native Windows 11 DWM dark title bar and embedded multi-size `hollow.ico`) and talking exclusively to Hollow's local loopback HTTP/SSE API (`127.0.0.1:8787`).

## Capabilities

- **Connection & Local Daemon Management:** Auto-discovers and manages `hollow-api.exe` alongside `Hollow.Windows.exe` (or `%LOCALAPPDATA%\Hollow\bin`), or attaches to an already-running local service using `api.token` or a scoped `hlw_tok_` bearer token.
- **Workspace & Profiles:** Create, edit, launch, stop, and delete isolated profiles; choose **Standard (Chromium 146)** or **Hollow Engine (Native Fork)**; apply 1-click **Windows 11 Chrome 146 Hardware Blueprints** (RTX 3060 / RTX 4070 / Iris Xe / RX 7800 XT); run inline **10-Gate Coherence Audits**, **1-Click Auto-fix**, and **WAF Cookie Purge**.
- **Proxies & Geo Identities:** HTTP CONNECT / SOCKS5 proxy library with credential controls and geo-identity attachment.
- **Diagnostics & 4-Pillar Coherence Matrix:** Cookie inspection, import/export, WAF cookie purge, live CDP fingerprint probe, and full **4-Pillar, 10-Gate Coherence Matrix** breakdown with 1-click Auto-fix.
- **Agents & Live Automation:** Real-time **SSE `/agent/events`** stream, curated **Task Recipes** (`Checkout Guard`, `Portal Login & 2FA`, `Monthly Invoice Collection`, `Regional Storefront QA`), closure safety policy (`human_gate` / `auto` / `skim`), mid-flight **Live Steer** (`/nudge`), **Pause / Yield**, **`human_gate` Approval & Resume** with optional 2FA/operator note, and **Fleet Batches**.
- **HTTPS Tunnel, iOS Companion Pairing, Scoped Tokens & E2EE Cloud Vault:** Launch a 1-click **HTTPS Tunnel** (`POST /tunnel/start` — Cloudflare Quick Tunnel, Cloudflare Named Tunnel, Tailscale Serve/Funnel, or custom reverse proxy) so Hollow iOS / iPadOS communicates over CA-trusted HTTPS while `/panel` and root `api.token` remain strictly loopback-only; mint least-privilege `hlw_tok_` pairing URIs (`POST /companion/pair`), inspect & revoke active scoped tokens, manage Zero-Knowledge `XChaCha20-Poly1305` Cloud Vault snapshots (push/pull), plus Archive transfer and Panel Appearance controls.

## Building & Packaging

### On Windows (full standalone bundle including Rust `hollow-api.exe` + `hollow-mcp.exe` + `hollow.exe`)
```powershell
.\apps\HollowWindows\scripts\build-windows.ps1 -IncludeRustBinaries
```

### On macOS / Linux (cross-compile self-contained `win-x64` WPF client + tests)
```bash
./apps/HollowWindows/scripts/build-windows.sh
```

Output bundle: `apps/HollowWindows/build/Hollow-Windows-x64-Portable.zip` (self-contained `win-x64` .NET 10 runtime + `Hollow.Windows.exe` + `start-hollow.bat`).

### Automated Windows CI / Release
[`.github/workflows/windows-release.yml`](../../.github/workflows/windows-release.yml) runs on `windows-latest` to compile the Rust backend (`hollow-api.exe`, `hollow-mcp.exe`, `hollow.exe`), execute Rust + `Hollow.Core.Tests`, publish `Hollow.Windows.exe`, and upload the complete `Hollow-Windows-x64-Portable.zip` artifact.
