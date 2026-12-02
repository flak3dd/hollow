#!/usr/bin/env bash
# Cross-compile Hollow for Windows (native WPF .NET 10, win-x64 self-contained)
# and assemble apps/HollowWindows/build/Hollow-Windows-x64-Portable.zip.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export DOTNET_GENERATE_ASPNET_CERTIFICATE=false

echo "==> Running Hollow.Core.Tests"
dotnet run --project "$ROOT/tests/Hollow.Core.Tests/Hollow.Core.Tests.csproj"

echo "==> Publishing Hollow.Windows (win-x64 self-contained Release)"
PUBLISH_DIR="$ROOT/publish/win-x64"
rm -rf "$PUBLISH_DIR"
dotnet publish "$ROOT/src/Hollow.Windows/Hollow.Windows.csproj" \
  -c Release \
  -r win-x64 \
  --self-contained true \
  -p:PublishReadyToRun=false \
  -o "$PUBLISH_DIR"

echo "==> Assembling portable bundle"
BUNDLE_DIR="$ROOT/build/win-x64-portable"
ZIP_OUT="$ROOT/build/Hollow-Windows-x64-Portable.zip"
rm -rf "$BUNDLE_DIR" "$ZIP_OUT"
mkdir -p "$BUNDLE_DIR/bin"
cp -R "$PUBLISH_DIR/"* "$BUNDLE_DIR/bin/"

# Copy Windows Rust binaries if already present alongside release output
for bin in hollow-api.exe hollow-mcp.exe hollow.exe; do
  if [[ -f "$ROOT/../../target/release/$bin" ]]; then
    cp "$ROOT/../../target/release/$bin" "$BUNDLE_DIR/bin/$bin"
  elif [[ -f "$ROOT/../../target/x86_64-pc-windows-msvc/release/$bin" ]]; then
    cp "$ROOT/../../target/x86_64-pc-windows-msvc/release/$bin" "$BUNDLE_DIR/bin/$bin"
  fi
done

cat <<'EOF' > "$BUNDLE_DIR/start-hollow.bat"
@echo off
rem Hollow Browser for Windows - portable launcher
setlocal
set ROOT=%~dp0

if "%~1"=="/?" goto help
if "%~1"=="-h" goto help

start "" "%ROOT%bin\Hollow.Windows.exe"
exit /b 0

:help
echo Usage: start-hollow.bat
echo.
echo Starts Hollow Browser for Windows (native .NET 10 WPF client).
echo If hollow-api.exe is bundled in bin\ (or %LOCALAPPDATA%\Hollow\bin),
echo click "Start local service & connect" inside Hollow to manage it automatically.
exit /b 0
EOF

cp "$ROOT/README.md" "$BUNDLE_DIR/README.md"

(cd "$ROOT/build" && zip -qr "Hollow-Windows-x64-Portable.zip" "win-x64-portable")
ls -lh "$ZIP_OUT" "$BUNDLE_DIR/bin/Hollow.Windows.exe"
