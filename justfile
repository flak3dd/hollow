# Hollow - development tasks
# Run `just` with no arguments to list everything.

default:
    @just --list

# Compile the workspace.
build:
    cargo build --workspace

# Build optimised. Slow; use for release artefacts.
release:
    cargo build --workspace --release

# Run the test suite.
test:
    cargo test --workspace

# Drive a real Chrome. Kept out of `test` because these are `#[ignore]`d:
# they need a real engine, and they are the slow, flaky-prone tier.
#
# `--test-threads=1` is not optional. Each test launches its own Chrome, and
# back-to-back launches have been observed to starve a still-starting instance
# and fail a test that passes in isolation.
e2e:
    cargo test -p hollow-e2e -- --ignored --test-threads=1

# Format, lint, and test. The pre-commit gate.
check:
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace

# The pre-commit gate plus the real-browser tier.
check-all: check e2e

# Phase 3 release gate: golden vectors (Rust + live JS + C++20 fork), native-mode
# zero-script proof, 10-gate coherence parity, leak audit, and patch verification.
parity-gate *args:
    ./scripts/parity-gate.sh {{args}}

# Apply formatting and autofixes.
fix:
    cargo fmt --all
    cargo clippy --workspace --all-targets --fix --allow-dirty

# Fast type check, no codegen.
typecheck:
    cargo check --workspace --all-targets

# Build docs.
doc:
    cargo doc --workspace --no-deps

# Fetch a Chrome for Testing build into HOLLOW_DATA_DIR and pin it.
#
# Needs the variable for the reason the script gives: the binaries refuse to
# start without it, so a default here would install somewhere they never look.
# Pass a version to pin one, e.g. `just fetch-engine 154.0.8037.57`.
fetch-engine version="":
    HOLLOW_DATA_DIR="$HOLLOW_DATA_DIR" ./scripts/fetch-engine.sh {{version}}

# Fetch a Hollow engine fork build (version tag or archive URL) into HOLLOW_DATA_DIR and pin it.
# Example: `just fetch-hollow-engine 146.0.7680.31-hollow.1`
fetch-hollow-engine target="":
    HOLLOW_DATA_DIR="$HOLLOW_DATA_DIR" ./scripts/fetch-engine.sh --hollow {{target}}

# Fetch and pin an official xAI Grok Build (`grok`) binary into HOLLOW_DATA_DIR/harnesses.
# Example: `just fetch-grok-build` or `just fetch-grok-build 1.0.100`
fetch-grok-build target="":
    HOLLOW_DATA_DIR="$HOLLOW_DATA_DIR" ./scripts/fetch-harness.sh {{target}}

# Delete build artefacts.
clean:
    cargo clean

# Serve the HTTP API on loopback. Needs HOLLOW_DATA_DIR.
#
# The control panel is at the printed URL's root. It needs no token pasted into
# it - see `panel.rs` for why - but every API call still needs one.
serve-api:
    cargo run -p hollow-api --bin hollow-api

# Serve the MCP tools over stdio. Needs HOLLOW_DATA_DIR.
serve-mcp:
    cargo run -p hollow-api --bin hollow-mcp

# Thin hollow CLI passthrough (API must already be running).
# Example: `just hollow profiles list`
hollow *args:
    cargo run -p hollow-api --bin hollow -- {{args}}

# Show dependency tree for a crate, e.g. `just tree hollow-core`.
tree crate="":
    cargo tree -p {{crate}}

# Swift unit/integration tests for HollowApp.
app-test:
    cd apps/HollowApp && swift test

# Regenerate the app icon (Resources/AppIcon.icns) from its SVG source.
icon:
    ./apps/HollowApp/Scripts/make-icon.sh

# Assemble a double-clickable Hollow.app (ad-hoc codesign). Default: release.
# Pass `debug` for a faster local smoke: `just bundle debug`.
bundle config="release":
    ./apps/HollowApp/Scripts/bundle.sh {{config}}

# Build, Developer-ID sign, notarize, staple, and package Hollow-macOS.{zip,dmg}.
notarize:
    ./apps/HollowApp/Scripts/notarize.sh

# Rust pre-commit gate plus Swift app tests.
check-app: check app-test

# Copy the latest bundled Hollow.app into /Applications (stable path for TCC).
install-app: bundle
	#!/usr/bin/env bash
	set -euo pipefail
	src="apps/HollowApp/build/Hollow.app"
	dst="/Applications/Hollow.app"
	rm -rf "$dst"
	cp -R "$src" "$dst"
	xattr -dr com.apple.quarantine "$dst" 2>/dev/null || true
	echo "Installed $dst — open from Applications; rebuilds of the repo build/ copy will not use that grant until you reinstall."

# Regenerate the Dynamic Build media kit (SVG masters -> static PNGs).
media-render:
    python3 docs/marketing/brand/sources/gen.py

# Rebuild the Reel 7 "Dynamic Build" teaser MP4 from the freshly rendered kit.
media-teaser: media-render
    ./docs/marketing/brand/sources/build_teaser.sh
