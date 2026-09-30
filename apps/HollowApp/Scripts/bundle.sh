#!/usr/bin/env bash
#
# Assembles a double-clickable Hollow.app.
#
# The Rust binary is copied into Contents/Resources rather than Contents/MacOS
# on purpose: Contents/MacOS is where the launcher's own executable lives, and a
# second executable there confuses Gatekeeper about which binary is the app.
# ServerController looks the file up as a bundle resource, so it works from a
# bundle and from a plain `swift run` alike.
#
# Usage: Scripts/bundle.sh [debug|release]   (default: release)

set -euo pipefail

CONFIG="${1:-release}"
# Scripts/ -> HollowApp/ -> apps/ -> repo root
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
APP_DIR="$ROOT/apps/HollowApp"
OUT="$APP_DIR/build/Hollow.app"

cd "$ROOT"

echo "==> Building hollow-api ($CONFIG)"
if [[ "$CONFIG" == "release" ]]; then
	cargo build -p hollow-api --bin hollow-api --release
	API_BIN="$ROOT/target/release/hollow-api"
else
	cargo build -p hollow-api --bin hollow-api
	API_BIN="$ROOT/target/debug/hollow-api"
fi

[[ -x "$API_BIN" ]] || { echo "error: $API_BIN was not built" >&2; exit 1; }

echo "==> Building HollowApp ($CONFIG)"
cd "$APP_DIR"
swift build -c "$CONFIG"
APP_BIN="$(swift build -c "$CONFIG" --show-bin-path)/HollowApp"
[[ -x "$APP_BIN" ]] || { echo "error: $APP_BIN was not built" >&2; exit 1; }

echo "==> Assembling $OUT"
rm -rf "$OUT"
mkdir -p "$OUT/Contents/MacOS" "$OUT/Contents/Resources"

cp "$APP_BIN" "$OUT/Contents/MacOS/Hollow"
cp "$APP_DIR/Resources/Info.plist" "$OUT/Contents/Info.plist"
install -m 0755 "$API_BIN" "$OUT/Contents/Resources/hollow-api"
printf 'APPL????' > "$OUT/Contents/PkgInfo"

# Copy entitlements if they exist
if [[ -f "$APP_DIR/Resources/HollowApp.entitlements" ]]; then
    cp "$APP_DIR/Resources/HollowApp.entitlements" "$OUT/Contents/HollowApp.entitlements"
fi

# An ad-hoc signature. Not a distribution identity, but it stops the "damaged"
# prompt that an unsigned bundle gets on first launch after a build.
echo "==> Signing (ad-hoc)"
if [[ -f "$OUT/Contents/HollowApp.entitlements" ]]; then
    codesign --force --sign - --entitlements "$OUT/Contents/HollowApp.entitlements" --timestamp=none "$OUT" >/dev/null 2>&1 \
        || echo "    (codesign unavailable; the app will still run locally)"
else
    codesign --force --sign - --timestamp=none "$OUT" >/dev/null 2>&1 \
        || echo "    (codesign unavailable; the app will still run locally)"
fi

echo
echo "Built $OUT"
echo "Run it with: open \"$OUT\""
