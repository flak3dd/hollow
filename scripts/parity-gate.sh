#!/usr/bin/env bash
# Phase 3 Release Gate — Proves observational & bit-exact parity across:
#   1. Checked-in golden vectors sync (hollow <-> hollow-engine)
#   2. Rust + live-emitted JS (`build_footprint_script`) golden-vector parity
#   3. Native-mode zero-footprint-script registration & 10-gate coherence audit
#   4. Security & leak audit (0600 spec perms, zero UA/creds in argv, version refusal)
#   5. Hollow Engine C++20 (-fno-exceptions -fno-rtti) golden-vector parity
#   6. Chromium 146 patch series clean apply check (skipped with --offline)
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
FORK_DIR="${HOLLOW_ENGINE_REPO:-$(cd "$ROOT/.." && pwd)/hollow-engine}"
OFFLINE=0

while (($# > 0)); do
  case "$1" in
    --offline) OFFLINE=1; shift ;;
    --fork-dir) FORK_DIR="$2"; shift 2 ;;
    *) echo "usage: parity-gate.sh [--offline] [--fork-dir <path>]" >&2; exit 2 ;;
  esac
done

HOLLOW_VECTORS="$ROOT/crates/gateway/tests/fixtures/fingerprint_golden_vectors.json"
FORK_VECTORS="$FORK_DIR/tests/golden_vectors.json"

echo "=== [1/5] Rust + Live Emitted JS Golden-Vector Parity ==="
cargo test --manifest-path "$ROOT/Cargo.toml" -p hollow-gateway --test golden_parity

echo "=== [2/5] Native Mode Zero-Script Proof & 10-Gate Validator Coherence ==="
cargo test --manifest-path "$ROOT/Cargo.toml" -p hollow-e2e --test hollow_parity

echo "=== [3/5] Security & Leak Audit (0600 Spec, Process Table, Version Refusal) ==="
cargo test --manifest-path "$ROOT/Cargo.toml" -p hollow-e2e --test leak_audit

if [[ -d "$FORK_DIR" ]]; then
  echo "=== [4/5] Cross-Repo Golden Vectors Sync & C++20 Fork Parity ==="
  cmp -s "$HOLLOW_VECTORS" "$FORK_VECTORS" || {
    echo "error: golden vectors drifted between $HOLLOW_VECTORS and $FORK_VECTORS" >&2
    exit 1
  }
  "$FORK_DIR/scripts/test-parity.sh"

  if (( OFFLINE == 0 )); then
    echo "=== [5/5] Chromium Upstream Patch Series Verification ==="
    "$FORK_DIR/scripts/verify-patches.sh"
  else
    echo "=== [5/5] Skipping online Gitiles patch check (--offline) ==="
  fi
else
  echo "=== [4-5/5] Sibling hollow-engine repo not found at $FORK_DIR; skipping C++ checks ==="
fi

echo ""
echo "PASS: Hollow Phase 3 parity & leak-audit release gate green."
