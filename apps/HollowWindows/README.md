# Hollow for Windows — development client

This is a new native WPF desktop client in development, modeled on the redesigned macOS app and intended to use Hollow's local HTTP API. It is **not a complete or production-ready Windows product**. The existing Rust service contains Unix/macOS-specific code and has not been ported, built or verified on Windows. No compatible Windows service, browser engine, installer, access-key system or subscription enforcement is bundled. A successful local connection does not prove browser operations are supported or secure.

## What is in this client

The source includes a development shell, explicit local-service connection, and preliminary interfaces for:

- Workspace and profile listing, selection, creation, editing, launch and stop; deletion is disabled.
- Proxy and geo-identity libraries, including credential-entry controls.
- Cookie inspection and fingerprint diagnostics; cookie import, export, deletion and clearing are disabled.
- Agent task status and cancellation requests; task submission and provider changes are disabled.
- Archive inspection and appearance viewing; archive import/export and appearance writes are disabled.

The disabled actions are intentional safety gates, not completed features; see [SAFETY_AND_PORTING.md](SAFETY_AND_PORTING.md). Other actions also remain experimental. These interfaces are not proof that the workflows work on Windows. They depend on a separately supplied compatible service. Some macOS functionality is not implemented here, including hosted Browser Use, endpoint creation and editing, agent presets, recipes, saved prompts, MCP setup, credential import, multiple site logins, proxy quick-paste, geo presets and the complete fingerprint-check catalog. Treat this list as known gaps, not an exhaustive parity assessment. Profile drafts are retained only in memory while the app remains open.

## Build and tests

Install the .NET 10 SDK. From this folder on Windows:

```powershell
dotnet build .\src\Hollow.Windows\Hollow.Windows.csproj
dotnet run --project .\tests\Hollow.Core.Tests\Hollow.Core.Tests.csproj
```

On a non-Windows development machine, the WPF project can be cross-compiled with the Windows desktop targeting pack, but cannot be run or visually tested there. On 22 November 2026, the development project cross-compiled on macOS with .NET SDK 10.0.401: **0 warnings and 0 errors**. Eleven package-free transport tests passed: they exercise fake HTTP responses, response size and timeout checks, health validation, and an isolated loopback redirect test using a dummy token. They do not test the WPF screens, start the Hollow service, launch a browser or use a real account. Results are not a Windows build or runtime verification.

The first .NET SDK probe installed an ASP.NET Core development HTTPS certificate on the Mac; no certificate trust command was run. Subsequent build and test commands disabled automatic certificate generation.

## Connection and safety

Explicitly choose a trusted Hollow data directory and local API port. The client reads `api.token` from that directory and connects only to `127.0.0.1`; it does not send the token in a URL, follow redirects or use a configured proxy. The user must run a compatible service separately. A loopback connection and bearer token do not protect against a hostile process running as the same user, port impersonation, insecure file permissions or other backend issues. Do not use real accounts, cookies, credentials or sensitive profile data until Windows file protections, the backend security boundary and lifecycle have been reviewed and tested.

## Work needed before release

1. Port the Rust service to Windows, including browser discovery, cross-process locking, process ownership and shutdown, Windows path/archive handling, and protected secret storage. Avoid replacing security checks with no-op stubs.
2. Implement and compare remaining macOS features and UI workflows, including the known gaps above.
3. Run the app and service on Windows with isolated fixtures and test every profile, proxy, cookie, fingerprint, agent and archive workflow. Test accessibility, keyboard use, resizing, failure recovery, data protection and real-browser behavior on Windows.
4. Provide and verify the Windows browser/service bundle, clean-machine installer, signing and update strategy.
5. Implement and test subscription billing, access-key issuance and delivery, entitlement enforcement, cancellation and key rotation before enabling sales.

The promotional website is separate; its checkout remains disabled. Do not interpret any interface as a guarantee of anonymity, detection evasion or macOS feature parity.
