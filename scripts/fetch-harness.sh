#!/usr/bin/env bash
# Fetch and pin an official xAI Grok Build (`grok`) binary into Hollow's
# harnesses directory with a verified `hollow-harness.json` manifest.
#
# Usage:
#   HOLLOW_DATA_DIR=~/Library/Application\ Support/Hollow ./scripts/fetch-harness.sh
#   HOLLOW_DATA_DIR=... ./scripts/fetch-harness.sh 1.0.100
#   HOLLOW_DATA_DIR=... ./scripts/fetch-harness.sh /path/to/local/grok --version 1.0.100
#   HOLLOW_DATA_DIR=... ./scripts/fetch-harness.sh --force
#
# Installs into <data dir>/harnesses/grok-build-<version>/grok alongside
# hollow-harness.json and points <data dir>/harnesses/current at it.

set -euo pipefail

BASE_URL_PRIMARY="${HOLLOW_GROK_DOWNLOAD_BASE:-https://x.ai/cli}"
BASE_URL_FALLBACK="https://storage.googleapis.com/grok-build-public-artifacts/cli"
CHANNEL="${HOLLOW_GROK_CHANNEL:-stable}"
EXPECTED_ACP_SCHEMA=1

DATA_DIR="${HOLLOW_DATA_DIR:-}"
TARGET_ARG=""
EXPLICIT_VERSION=""
FORCE=0

die() {
	printf 'error: %s\n' "$1" >&2
	exit 1
}

while (($# > 0)); do
	case "$1" in
	--force)
		FORCE=1
		shift
		;;
	--version)
		(($# >= 2)) || die "--version requires an argument"
		EXPLICIT_VERSION="$2"
		shift 2
		;;
	*)
		if [[ -z "$TARGET_ARG" ]]; then
			TARGET_ARG="$1"
		else
			die "unexpected argument: $1"
		fi
		shift
		;;
	esac
done

[[ -n "$DATA_DIR" ]] ||
	die "HOLLOW_DATA_DIR must point at the Hollow data directory"

need() {
	command -v "$1" >/dev/null 2>&1 || die "$1 is required but not on PATH"
}

need curl
need python3

detect_platform() {
	local os arch
	case "$(uname -s)" in
	Darwin) os="macos" ;;
	Linux) os="linux" ;;
	*) die "unsupported OS $(uname -s)" ;;
	esac
	case "$(uname -m)" in
	arm64 | aarch64 | ARM64) arch="aarch64" ;;
	x86_64 | amd64 | AMD64) arch="x86_64" ;;
	*) die "unsupported architecture $(uname -m)" ;;
	esac
	if [[ "$os" == "macos" && "$arch" == "x86_64" ]]; then
		local sysctl_bin
		sysctl_bin="$(command -v sysctl || echo /usr/sbin/sysctl)"
		if [[ "$("$sysctl_bin" -n hw.optional.arm64 2>/dev/null || true)" == "1" ]]; then
			arch="aarch64"
		fi
	fi
	printf '%s-%s' "$os" "$arch"
}

sha256_file() {
	local file="$1"
	if command -v shasum >/dev/null 2>&1; then
		shasum -a 256 "$file" | awk '{print $1}'
	elif command -v sha256sum >/dev/null 2>&1; then
		sha256sum "$file" | awk '{print $1}'
	else
		python3 - "$file" <<'PY'
import hashlib, sys
h = hashlib.sha256()
with open(sys.argv[1], "rb") as f:
    for chunk in iter(lambda: f.read(65536), b""):
        h.update(chunk)
print(h.hexdigest())
PY
	fi
}

fetch_binary_from_base() {
	local base="$1" out="$2" work_tmp="$3"
	if command -v zstd >/dev/null 2>&1; then
		if curl -fsSL --proto '=https' -o "$work_tmp.zst" "${base}.zst" 2>/dev/null; then
			if zstd -q -dc "$work_tmp.zst" >"$out" 2>/dev/null && [[ -s "$out" ]]; then
				rm -f "$work_tmp.zst"
				return 0
			fi
		fi
		rm -f "$work_tmp.zst" "$out"
	fi
	if command -v gzip >/dev/null 2>&1; then
		if curl -fsSL --proto '=https' -o "$work_tmp.gz" "${base}.gz" 2>/dev/null; then
			if gzip -dc "$work_tmp.gz" >"$out" 2>/dev/null && [[ -s "$out" ]]; then
				rm -f "$work_tmp.gz"
				return 0
			fi
		fi
		rm -f "$work_tmp.gz" "$out"
	fi
	curl -fSL --proto '=https' -o "$out" "$base" && [[ -s "$out" ]]
}

PLATFORM="$(detect_platform)"
HARNESSES_DIR="$DATA_DIR/harnesses"
LOCAL_FILE=""
DOWNLOAD_URL=""
VERSION="$EXPLICIT_VERSION"

if [[ -n "$TARGET_ARG" ]]; then
	if [[ -f "$TARGET_ARG" ]]; then
		LOCAL_FILE="$TARGET_ARG"
	elif [[ "$TARGET_ARG" == https://* || "$TARGET_ARG" == file://* ]]; then
		DOWNLOAD_URL="$TARGET_ARG"
	else
		VERSION="$TARGET_ARG"
	fi
fi

BASE_URL="$BASE_URL_PRIMARY"
if [[ -z "$LOCAL_FILE" && -z "$DOWNLOAD_URL" && -z "$VERSION" ]]; then
	probe="$(curl -fsSL --proto '=https' "${BASE_URL_PRIMARY}/${CHANNEL}" 2>/dev/null || true)"
	if [[ -z "$probe" ]]; then
		BASE_URL="$BASE_URL_FALLBACK"
		probe="$(curl -fsSL --proto '=https' "${BASE_URL_FALLBACK}/${CHANNEL}" 2>/dev/null || true)"
	fi
	VERSION="$(printf '%s' "$probe" | tr -d '\r' | head -n1 | tr -d '[:space:]')"
	[[ -n "$VERSION" ]] || die "failed to resolve ${CHANNEL} version from ${BASE_URL_PRIMARY} and ${BASE_URL_FALLBACK}"
fi

if [[ -n "$VERSION" && ! "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[A-Za-z0-9._]+)?$ ]]; then
	die "invalid version format: $VERSION"
fi

if [[ -n "$VERSION" ]]; then
	UNIT_NAME="grok-build-${VERSION}"
	if [[ -x "$HARNESSES_DIR/$UNIT_NAME/grok" && -f "$HARNESSES_DIR/$UNIT_NAME/hollow-harness.json" ]] && ((FORCE == 0)); then
		printf '%s is already installed; pass --force to fetch it again\n' "$HARNESSES_DIR/$UNIT_NAME"
		printf '%s\n' "$UNIT_NAME" >"$HARNESSES_DIR/current.tmp"
		mv "$HARNESSES_DIR/current.tmp" "$HARNESSES_DIR/current"
		exit 0
	fi
fi

WORK="$(mktemp -d)"
# shellcheck disable=SC2064
trap "rm -rf '$WORK'" EXIT
BIN_TMP="$WORK/grok"

if [[ -n "$LOCAL_FILE" ]]; then
	cp "$LOCAL_FILE" "$BIN_TMP"
elif [[ -n "$DOWNLOAD_URL" ]]; then
	printf 'downloading %s\n' "$DOWNLOAD_URL"
	curl -fSL -o "$BIN_TMP" "$DOWNLOAD_URL"
else
	printf 'downloading Grok Build %s (%s)\n' "$VERSION" "$PLATFORM"
	if ! fetch_binary_from_base "${BASE_URL}/grok-${VERSION}-${PLATFORM}" "$BIN_TMP" "$WORK/dl"; then
		if [[ "$BASE_URL" != "$BASE_URL_FALLBACK" ]]; then
			fetch_binary_from_base "${BASE_URL_FALLBACK}/grok-${VERSION}-${PLATFORM}" "$BIN_TMP" "$WORK/dl" ||
				die "failed to download grok-${VERSION}-${PLATFORM}"
		else
			die "failed to download grok-${VERSION}-${PLATFORM}"
		fi
	fi
fi

chmod 0755 "$BIN_TMP"

# Reject script shims (such as unrelated Node CLIs named `grok`) — require a
# compiled Mach-O or ELF executable that answers `--version`.
python3 - "$BIN_TMP" <<'PY'
import sys
with open(sys.argv[1], "rb") as f:
    magic = f.read(4)
macho_magics = {
    b"\xcf\xfa\xed\xfe",
    b"\xfe\xed\xfa\xcf",
    b"\xca\xfe\xba\xbe",
    b"\xbe\xba\xfe\xca",
}
if magic != b"\x7fELF" and magic not in macho_magics:
    sys.exit(f"refusing non-native binary (magic={magic!r}); expected Mach-O or ELF grok-build executable")
PY

VER_OUT="$("$BIN_TMP" --version </dev/null 2>&1 || true)"
[[ -n "$VER_OUT" ]] || die "downloaded grok binary failed --version check"

if [[ -z "$VERSION" ]]; then
	VERSION="$(printf '%s' "$VER_OUT" | grep -Eo '[0-9]+\.[0-9]+\.[0-9]+(-[A-Za-z0-9._]+)?' | head -n1 || true)"
	[[ -n "$VERSION" ]] || die "could not parse version from '$VER_OUT'; pass --version X.Y.Z"
fi

if [[ "$(uname -s)" == "Darwin" ]] && command -v codesign >/dev/null 2>&1; then
	codesign --force --sign - --identifier "dev.hollow.harness.grok" --timestamp=none "$BIN_TMP"
fi

SHA256="$(sha256_file "$BIN_TMP")"
UNIT_NAME="grok-build-${VERSION}"
DEST_DIR="$HARNESSES_DIR/$UNIT_NAME"

rm -rf "$DEST_DIR"
mkdir -p "$DEST_DIR"
install -m 0755 "$BIN_TMP" "$DEST_DIR/grok"

python3 - "$DEST_DIR/hollow-harness.json" "$VERSION" "$EXPECTED_ACP_SCHEMA" "$SHA256" <<'PY'
import json, sys
out_path, version, schema, sha256 = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4]
doc = {
    "harness": "grok-build",
    "version": version,
    "acp_schema": schema,
    "supports_custom_endpoint": True,
    "sha256": sha256,
}
with open(out_path, "w", encoding="utf-8") as f:
    json.dump(doc, f, indent=2)
    f.write("\n")
PY

mkdir -p "$HARNESSES_DIR"
printf '%s\n' "$UNIT_NAME" >"$HARNESSES_DIR/current.tmp"
mv "$HARNESSES_DIR/current.tmp" "$HARNESSES_DIR/current"
printf 'installed and pinned %s (%s) -> %s\n' "$UNIT_NAME" "$SHA256" "$DEST_DIR"
