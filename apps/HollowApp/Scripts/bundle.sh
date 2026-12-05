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
CARGO_OFFLINE=()
if [[ -d "$ROOT/vendor" ]]; then
	CARGO_OFFLINE=(--offline)
fi
# HOLLOW_MACOS_UNIVERSAL=1 builds both Apple arches and lipos the three Rust
# binaries. It needs the aarch64-apple-darwin and x86_64-apple-darwin targets.
# The Swift app is still built for the host unless you also pass both --arch
# flags below. Site copy stays Apple-silicon-only until a universal build is
# smoke-tested.
UNIVERSAL_TARGETS=(aarch64-apple-darwin x86_64-apple-darwin)
if [[ "$CONFIG" == "release" ]]; then
	CARGO_PROFILE=(--release)
	BIN_DIR="release"
else
	CARGO_PROFILE=()
	BIN_DIR="debug"
fi
if [[ "${HOLLOW_MACOS_UNIVERSAL:-0}" == "1" ]]; then
	for target in "${UNIVERSAL_TARGETS[@]}"; do
		cargo build "${CARGO_OFFLINE[@]}" -p hollow-api --bin hollow-api --bin hollow-mcp --bin hollow-node "${CARGO_PROFILE[@]}" --target "$target"
	done
	mkdir -p "$ROOT/target/universal"
	for bin in hollow-api hollow-mcp hollow-node; do
		lipo -create \
			"$ROOT/target/aarch64-apple-darwin/$BIN_DIR/$bin" \
			"$ROOT/target/x86_64-apple-darwin/$BIN_DIR/$bin" \
			-output "$ROOT/target/universal/$bin"
	done
	API_BIN="$ROOT/target/universal/hollow-api"
	MCP_BIN="$ROOT/target/universal/hollow-mcp"
	NODE_BIN="$ROOT/target/universal/hollow-node"
elif [[ "$CONFIG" == "release" ]]; then
	cargo build "${CARGO_OFFLINE[@]}" -p hollow-api --bin hollow-api --bin hollow-mcp --bin hollow-node --release
	API_BIN="$ROOT/target/release/hollow-api"
	MCP_BIN="$ROOT/target/release/hollow-mcp"
	NODE_BIN="$ROOT/target/release/hollow-node"
else
	cargo build "${CARGO_OFFLINE[@]}" -p hollow-api --bin hollow-api --bin hollow-mcp --bin hollow-node
	API_BIN="$ROOT/target/debug/hollow-api"
	MCP_BIN="$ROOT/target/debug/hollow-mcp"
	NODE_BIN="$ROOT/target/debug/hollow-node"
fi

[[ -x "$API_BIN" ]] || { echo "error: $API_BIN was not built" >&2; exit 1; }
[[ -x "$MCP_BIN" ]] || { echo "error: $MCP_BIN was not built" >&2; exit 1; }
[[ -x "$NODE_BIN" ]] || { echo "error: $NODE_BIN was not built" >&2; exit 1; }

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
install -m 0755 "$NODE_BIN" "$OUT/Contents/Resources/hollow-node"

# Bundle verified Grok Build (`grok` + `hollow-harness.json`) into Contents/Resources
# when available (or fetch on demand unless HOLLOW_SKIP_GROK_BUNDLE=1).
DEFAULT_DATA_DIR="${HOLLOW_DATA_DIR:-$HOME/Library/Application Support/Hollow}"
GROK_SRC="${HOLLOW_GROK_BIN:-}"
GROK_MANIFEST_SRC=""
if [[ -z "$GROK_SRC" && -f "$DEFAULT_DATA_DIR/harnesses/current" ]]; then
	pinned_unit="$(tr -d '\r\n' < "$DEFAULT_DATA_DIR/harnesses/current")"
	if [[ -n "$pinned_unit" && -x "$DEFAULT_DATA_DIR/harnesses/$pinned_unit/grok" ]]; then
		GROK_SRC="$DEFAULT_DATA_DIR/harnesses/$pinned_unit/grok"
		GROK_MANIFEST_SRC="$DEFAULT_DATA_DIR/harnesses/$pinned_unit/hollow-harness.json"
	fi
fi
if [[ -z "$GROK_SRC" && "${HOLLOW_SKIP_GROK_BUNDLE:-0}" != "1" && -x "$ROOT/scripts/fetch-harness.sh" ]]; then
	echo "==> Fetching pinned Grok Build harness for app bundle"
	if HOLLOW_DATA_DIR="$DEFAULT_DATA_DIR" "$ROOT/scripts/fetch-harness.sh"; then
		pinned_unit="$(tr -d '\r\n' < "$DEFAULT_DATA_DIR/harnesses/current")"
		GROK_SRC="$DEFAULT_DATA_DIR/harnesses/$pinned_unit/grok"
		GROK_MANIFEST_SRC="$DEFAULT_DATA_DIR/harnesses/$pinned_unit/hollow-harness.json"
	fi
fi
BUNDLED_GROK=0
if [[ -n "$GROK_SRC" && -x "$GROK_SRC" ]]; then
	install -m 0755 "$GROK_SRC" "$OUT/Contents/Resources/grok"
	if [[ -n "$GROK_MANIFEST_SRC" && -f "$GROK_MANIFEST_SRC" ]]; then
		cp "$GROK_MANIFEST_SRC" "$OUT/Contents/Resources/hollow-harness.json"
	fi
	BUNDLED_GROK=1
	echo "    bundled Grok Build harness ($GROK_SRC)"
fi
printf 'APPL????' > "$OUT/Contents/PkgInfo"

# Entitlements are read from the source tree and deliberately *not* copied into
# Contents/: codesign walks the bundle and treats a stray plist sitting there as
# a nested code object it cannot sign ("In subcomponent: ...entitlements"), which
# aborts the whole chain — leaving the launcher with its SwiftPM signature and no
# bundle seal at all.
ENT_SRC="$APP_DIR/Resources/HollowApp.entitlements"

# Signing identity defaults to ad-hoc (`-`). Pass HOLLOW_CODESIGN_IDENTITY
# (e.g. "Developer ID Application: ...") for hardened runtime distribution signing.
SIGN_IDENTITY="${HOLLOW_CODESIGN_IDENTITY:--}"
echo "==> Signing (identity=${SIGN_IDENTITY}, identifier=dev.hollow.app)"
SIGN_ERR="$(mktemp -t hollow-sign)"
trap 'rm -f "$SIGN_ERR"' EXIT

sign_helper() {
	local id="$1"
	local target="$2"
	if [[ "$SIGN_IDENTITY" == "-" ]]; then
		codesign --force --sign - --identifier "$id" --timestamp=none "$target"
	else
		codesign --force --sign "$SIGN_IDENTITY" --identifier "$id" --options runtime --timestamp "$target"
	fi
}

sign_launcher() {
	if [[ "$SIGN_IDENTITY" == "-" ]]; then
		if [[ -f "$ENT_SRC" ]]; then
			codesign --force --sign - --identifier "dev.hollow.app" \
				--entitlements "$ENT_SRC" --timestamp=none "$1"
		else
			codesign --force --sign - --identifier "dev.hollow.app" \
				--timestamp=none "$1"
		fi
	else
		if [[ -f "$ENT_SRC" ]]; then
			codesign --force --sign "$SIGN_IDENTITY" --identifier "dev.hollow.app" \
				--entitlements "$ENT_SRC" --options runtime --timestamp "$1"
		else
			codesign --force --sign "$SIGN_IDENTITY" --identifier "dev.hollow.app" \
				--options runtime --timestamp "$1"
		fi
	fi
}

sign_bundled_grok() {
	if (( BUNDLED_GROK == 1 )); then
		sign_helper "dev.hollow.app.grok" "$OUT/Contents/Resources/grok"
		if [[ -f "$OUT/Contents/Resources/hollow-harness.json" ]]; then
			local grok_sha
			grok_sha="$(shasum -a 256 "$OUT/Contents/Resources/grok" | awk '{print $1}')"
			python3 - "$OUT/Contents/Resources/hollow-harness.json" "$grok_sha" <<'PY'
import json, sys
p, sha = sys.argv[1], sys.argv[2]
with open(p, "r", encoding="utf-8") as f:
    d = json.load(f)
d["sha256"] = sha
with open(p, "w", encoding="utf-8") as f:
    json.dump(d, f, indent=2)
    f.write("\n")
PY
		fi
	fi
}

if ! (sign_helper "dev.hollow.app.api" "$OUT/Contents/Resources/hollow-api" 2>>"$SIGN_ERR" \
	&& sign_helper "dev.hollow.app.mcp" "$OUT/Contents/Resources/hollow-mcp" 2>>"$SIGN_ERR" \
	&& sign_helper "dev.hollow.app.node" "$OUT/Contents/Resources/hollow-node" 2>>"$SIGN_ERR" \
	&& sign_bundled_grok 2>>"$SIGN_ERR" \
	&& sign_launcher "$OUT/Contents/MacOS/Hollow" 2>>"$SIGN_ERR" \
	&& sign_launcher "$OUT" 2>>"$SIGN_ERR"); then
	echo "error: codesign failed for identity '${SIGN_IDENTITY}':" >&2
	sed 's/^/  /' "$SIGN_ERR" >&2
	exit 1
fi

# The bundle seal (Contents/_CodeSignature/CodeResources) is what Finder,
# Gatekeeper and TCC read. Fail closed if verification does not pass.
if ! codesign --verify --deep --strict "$OUT" 2>>"$SIGN_ERR"; then
	echo "error: bundle signature verification failed:" >&2
	sed 's/^/  /' "$SIGN_ERR" >&2
	exit 1
fi
echo "    sealed and verified (Contents/_CodeSignature/CodeResources)"

echo
echo "Built $OUT"
echo "Run it with: open \"$OUT\""
echo "Tip: just install-app copies to /Applications so permission grants stick better."
