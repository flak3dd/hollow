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

echo "==> Building hollow-api & hollow-mcp ($CONFIG)"
if [[ "$CONFIG" == "release" ]]; then
	cargo build -p hollow-api --bin hollow-api --bin hollow-mcp --release
	API_BIN="$ROOT/target/release/hollow-api"
	MCP_BIN="$ROOT/target/release/hollow-mcp"
else
	cargo build -p hollow-api --bin hollow-api --bin hollow-mcp
	API_BIN="$ROOT/target/debug/hollow-api"
	MCP_BIN="$ROOT/target/debug/hollow-mcp"
fi

[[ -x "$API_BIN" ]] || { echo "error: $API_BIN was not built" >&2; exit 1; }
[[ -x "$MCP_BIN" ]] || { echo "error: $MCP_BIN was not built" >&2; exit 1; }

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
# Dock / Finder icon (CFBundleIconFile = AppIcon)
if [[ -f "$APP_DIR/Resources/AppIcon.icns" ]]; then
    cp "$APP_DIR/Resources/AppIcon.icns" "$OUT/Contents/Resources/AppIcon.icns"
fi
install -m 0755 "$API_BIN" "$OUT/Contents/Resources/hollow-api"
install -m 0755 "$MCP_BIN" "$OUT/Contents/Resources/hollow-mcp"
printf 'APPL????' > "$OUT/Contents/PkgInfo"

# Entitlements are read from the source tree and deliberately *not* copied into
# Contents/: codesign walks the bundle and treats a stray plist sitting there as
# a nested code object it cannot sign ("In subcomponent: ...entitlements"), which
# aborts the whole chain — leaving the launcher with its SwiftPM signature and no
# bundle seal at all.
ENT_SRC="$APP_DIR/Resources/HollowApp.entitlements"

# Ad-hoc signature with a stable identifier (dev.hollow.app). Not Developer
# ID — each rebuild still gets a new CDHash, so Automation may re-prompt after
# you rebuild. Prefer `just install-app` and open /Applications/Hollow.app for
# day-to-day use so grants attach to a stable path.
echo "==> Signing (ad-hoc, identifier=dev.hollow.app)"
SIGN_ERR="$(mktemp -t hollow-sign)"
trap 'rm -f "$SIGN_ERR"' EXIT

# Launcher and bundle share the app entitlements; the helper gets a plain
# ad-hoc signature. Entitlements are applied by a branch rather than an empty
# array expansion: macOS ships bash 3.2, where `"${ARR[@]}"` on an empty array
# under `set -u` is itself an error.
sign_launcher() {
	if [[ -f "$ENT_SRC" ]]; then
		codesign --force --sign - --identifier "dev.hollow.app" \
			--entitlements "$ENT_SRC" --timestamp=none "$1"
	else
		codesign --force --sign - --identifier "dev.hollow.app" \
			--timestamp=none "$1"
	fi
}

if codesign --force --sign - --identifier "dev.hollow.app.api" --timestamp=none \
	"$OUT/Contents/Resources/hollow-api" 2>>"$SIGN_ERR" \
	&& codesign --force --sign - --identifier "dev.hollow.app.mcp" --timestamp=none \
	"$OUT/Contents/Resources/hollow-mcp" 2>>"$SIGN_ERR" \
	&& sign_launcher "$OUT/Contents/MacOS/Hollow" 2>>"$SIGN_ERR" \
	&& sign_launcher "$OUT" 2>>"$SIGN_ERR"; then
	# The bundle seal (Contents/_CodeSignature/CodeResources) is what Finder,
	# Gatekeeper and TCC read. Verify it rather than trusting the exit codes:
	# a bundle signed before its resources were in place is silently incomplete.
	if codesign --verify --strict "$OUT" 2>>"$SIGN_ERR"; then
		echo "    sealed (Contents/_CodeSignature/CodeResources)"
	else
		echo "    warning: the bundle seal did not verify:" >&2
		sed 's/^/      /' "$SIGN_ERR" >&2
	fi
else
	echo "    warning: codesign failed; the app will still run locally:" >&2
	sed 's/^/      /' "$SIGN_ERR" >&2
fi

echo
echo "Built $OUT"
echo "Run it with: open \"$OUT\""
echo "Tip: just install-app copies to /Applications so permission grants stick better."
