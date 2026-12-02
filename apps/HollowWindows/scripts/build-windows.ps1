param(
    [switch]$IncludeRustBinaries
)

$ErrorActionPreference = "Stop"
$env:DOTNET_GENERATE_ASPNET_CERTIFICATE = "false"

$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$RepoRoot = (Resolve-Path (Join-Path $Root "..\..")).Path

Write-Host "==> Running Hollow.Core.Tests"
dotnet run --project (Join-Path $Root "tests\Hollow.Core.Tests\Hollow.Core.Tests.csproj")

if ($IncludeRustBinaries) {
    Write-Host "==> Building Rust Windows binaries (hollow-api.exe, hollow-mcp.exe, hollow.exe)"
    Push-Location $RepoRoot
    try {
        cargo build --release -p hollow-api --bins
    } finally {
        Pop-Location
    }
}

$PublishDir = Join-Path $Root "publish\win-x64"
if (Test-Path $PublishDir) { Remove-Item -Recurse -Force $PublishDir }

Write-Host "==> Publishing Hollow.Windows (win-x64 self-contained Release)"
dotnet publish (Join-Path $Root "src\Hollow.Windows\Hollow.Windows.csproj") `
    -c Release `
    -r win-x64 `
    --self-contained true `
    -o $PublishDir

$BundleDir = Join-Path $Root "build\win-x64-portable"
$ZipPath = Join-Path $Root "build\Hollow-Windows-x64-Portable.zip"
if (Test-Path $BundleDir) { Remove-Item -Recurse -Force $BundleDir }
if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
New-Item -ItemType Directory -Path (Join-Path $BundleDir "bin") | Out-Null

Copy-Item -Recurse -Force (Join-Path $PublishDir "*") (Join-Path $BundleDir "bin")

foreach ($bin in @("hollow-api.exe", "hollow-mcp.exe", "hollow.exe")) {
    $src = Join-Path $RepoRoot "target\release\$bin"
    if (Test-Path $src) {
        Copy-Item -Force $src (Join-Path $BundleDir "bin\$bin")
        Write-Host "    Bundled $bin"
    }
}

@"
@echo off
rem Hollow Browser for Windows - portable launcher
setlocal
set ROOT=%~dp0

start "" "%ROOT%bin\Hollow.Windows.exe"
exit /b 0
"@ | Set-Content -Encoding ASCII (Join-Path $BundleDir "start-hollow.bat")

Copy-Item -Force (Join-Path $Root "README.md") (Join-Path $BundleDir "README.md")

Compress-Archive -Path $BundleDir -DestinationPath $ZipPath -Force
Get-Item $ZipPath | Select-Object FullName, Length
