#!/usr/bin/env bash
# Fetch a Chrome for Testing build into Hollow's engine directory.
#
# Why this exists: Chrome-branded builds ignore `--load-extension`, so a themed
# launch cannot use a system Chrome. It needs a vendored engine, and there is no
# Rust HTTP or zip client in the workspace to fetch one with. This runs once, as
# a setup step, and shells out to the tools that are already on the machine
# rather than adding a download and archive stack to the shipping binary.
#
# Usage:
#   scripts/fetch-engine.sh                       # latest stable, into $HOLLOW_DATA_DIR
#   scripts/fetch-engine.sh --from-local          # clone /Applications/Google Chrome for Testing.app if installed
#   scripts/fetch-engine.sh 154.0.8037.57         # a specific version
#   HOLLOW_DATA_DIR=/tmp/hollow scripts/fetch-engine.sh
#
# Writes <data dir>/engines/<version>/ and points <data dir>/engines/current at
# it. Re-running for the same version is a no-op unless --force is given.

set -euo pipefail

METADATA_URL="https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions-with-downloads.json"
DOWNLOAD_BASE="https://storage.googleapis.com/chrome-for-testing-public"

# Hollow reads its root from this, and so does the binary. There is deliberately
# no default here: `hollow-api` and `hollow-mcp` both refuse to start without
# HOLLOW_DATA_DIR, and a default in only one of the three places would let this
# script report a successful pin into a directory the app never looks in. The
# result would be a themed launch answering "no vendored engine" with nothing to
# connect the two facts.
DATA_DIR="${HOLLOW_DATA_DIR:-}"
VERSION="${1:-}"
FORCE=0
FROM_LOCAL=0
if [[ "$VERSION" == "--from-local" ]]; then
	FROM_LOCAL=1
	VERSION=""
fi
[[ "${2:-}" == "--force" ]] && FORCE=1

die() {
	printf 'error: %s\n' "$1" >&2
	exit 1
}

[[ -n "$DATA_DIR" ]] ||
	die "HOLLOW_DATA_DIR must point at the Hollow data directory, the same one the binaries are given"

need() {
	command -v "$1" >/dev/null 2>&1 || die "$1 is required but not on PATH"
}

need curl
need unzip
need python3

if (( FROM_LOCAL == 1 )); then
	for candidate in "/Applications/Google Chrome for Testing.app" "$HOME/Applications/Google Chrome for Testing.app"; do
		if [[ -x "$candidate/Contents/MacOS/Google Chrome for Testing" ]]; then
			local_ver="$("$candidate/Contents/MacOS/Google Chrome for Testing" --version | awk '{print $NF}')"
			[[ -n "$local_ver" ]] || die "could not read version from $candidate"
			ENGINES_DIR="$DATA_DIR/engines"
			TARGET="$ENGINES_DIR/$local_ver"
			rm -rf "$TARGET"
			mkdir -p "$TARGET"
			cp -cR "$candidate" "$TARGET/" 2>/dev/null || cp -R "$candidate" "$TARGET/"
			printf '%s\n' "$local_ver" >"$ENGINES_DIR/current.tmp"
			mv "$ENGINES_DIR/current.tmp" "$ENGINES_DIR/current"
			printf 'cloned %s -> %s and pinned %s\n' "$candidate" "$TARGET" "$local_ver"
			exit 0
		fi
	done
	die "Google Chrome for Testing.app not found in /Applications; run without --from-local to download"
fi

platform_dir() {
	local os arch
	case "$(uname -s)" in
	Darwin) os="mac" ;;
	Linux) os="linux" ;;
	*) die "unsupported OS $(uname -s); fetch the build by hand into $ENGINES_DIR" ;;
	esac
	case "$(uname -m)" in
	arm64 | aarch64) arch="${os}-arm64" ;;
	x86_64 | amd64) arch="${os}-x64" ;;
	*) die "unsupported architecture $(uname -m)" ;;
	esac
	printf '%s' "$arch"
}

# The archive name and the executable inside it differ: macOS ships a
# `chrome-mac-arm64` directory containing an app bundle, everything else ships
# `chrome-linux64`. Both are left as they arrive, because `Engine::vendored`
# already knows how to find an executable in either layout.
if [[ -z "$VERSION" ]]; then
	printf 'resolving the latest stable Chrome for Testing...\n'
	metadata="$(curl --fail --silent --show-error --location "$METADATA_URL")" ||
		die "could not read $METADATA_URL"
	VERSION="$(printf '%s' "$metadata" | python3 -c '
import json, sys
channels = json.load(sys.stdin)["channels"]
for name in ("Stable", "Beta", "Dev"):
    if name in channels:
        print(channels[name]["version"])
        break
else:
    sys.exit("no Stable, Beta, or Dev channel in the metadata")
')" || die "could not determine a version to install"
	printf 'latest stable is %s\n' "$VERSION"
fi

PLATFORM="$(platform_dir)"
ENGINES_DIR="$DATA_DIR/engines"
TARGET="$ENGINES_DIR/$VERSION"

if [[ -d "$TARGET" ]] && (( FORCE == 0 )); then
	printf '%s is already installed; pass --force to fetch it again\n' "$TARGET"
else
	url="$DOWNLOAD_BASE/$VERSION/$PLATFORM/chrome-$PLATFORM.zip"
	work="$(mktemp -d)"
	# shellcheck disable=SC2064 # the directory must outlive this trap's expansion
	trap "rm -rf '$work'" EXIT

	printf 'downloading %s\n' "$url"
	curl --fail --silent --show-error --location --progress-bar -o "$work/chrome.zip" "$url" ||
		die "download failed: $url"

	# The build is served as mac-mirrored or with an unexpected top-level
	# directory from time to time, so the layout is discovered rather than
	# assumed. Anything without a recognisable executable is refused outright
	# rather than half-installed and pinned.
	unzip -q "$work/chrome.zip" -d "$work/out" || die "could not unpack the archive"

	unit=""
	if app="$(find "$work/out" -maxdepth 6 -type d -name '*.app' -print -quit 2>/dev/null)"; then
		# macOS: it is the bundle that has to be copied. `Engine::vendored`
		# looks for a `*.app` and descends into it, so copying `Contents` on
		# its own would produce a layout nothing recognises.
		[[ -n "$app" ]] && unit="$app"
	elif [[ -d "$work/out" ]]; then
		# Everything else: a plain executable inside the platform directory,
		# and that directory is the unit.
		unit="$work/out/$(ls "$work/out" | head -1)"
	fi
	[[ -n "$unit" && -d "$unit" ]] || die "unexpected archive layout; nothing to install"

	binary="$(find "$unit" -type f -perm -u+x \
		\( -name 'Google Chrome for Testing' -o -name 'chrome' \) -print -quit 2>/dev/null)"
	[[ -n "$binary" ]] || die "no executable found under $unit; expected $PLATFORM"

	rm -rf "$TARGET"
	mkdir -p "$TARGET"
	# Copy the unit itself, not its contents. On macOS that is the `.app`
	# bundle, and copying the inside of one would leave `Contents/` sitting at
	# the top of the version directory where no engine lookup would find it.
	# Everywhere else the unit is the platform directory, which is what the
	# archive unpacks as.
	#
	# The whole unit, not the executable: the resources beside it - the locales,
	# the framework, the crash handler - are what make it a browser.
	cp -R "$unit" "$TARGET/"
	printf 'installed %s\n' "$TARGET"
	printf 'engine at %s\n' "$(find "$TARGET" -type f -perm -u+x \
		\( -name 'Google Chrome for Testing' -o -name 'chrome' \) -print -quit 2>/dev/null)"
fi

# The pin is what a launch reads. Written last and atomically so an interrupted
# run cannot leave a version named that is not there.
printf '%s\n' "$VERSION" >"$ENGINES_DIR/current.tmp"
mv "$ENGINES_DIR/current.tmp" "$ENGINES_DIR/current"

printf 'pinned %s\n' "$VERSION"
printf 'a themed launch will now use it\n'
