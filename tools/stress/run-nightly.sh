#!/usr/bin/env bash
# Run the nightly stub tier (phases 1-4) and diff against the stored baseline.
# Stub model only: this never calls a real or paid model.
#
#   tools/stress/run-nightly.sh                  # build, run nightly, diff
#   SKIP_BUILD=1 tools/stress/run-nightly.sh     # reuse an existing release build
#   TIER=phase2 tools/stress/run-nightly.sh      # one phase
#   tools/stress/run-nightly.sh --write-baseline tools/stress/baseline/nightly.json
#
# Exit code: 0 clean, 1 regression vs baseline or canary leak, 2/3 setup error.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
export HOLLOW_NO_KEYCHAIN=1
unset HOLLOW_MASTER_KEY
: "${CARGO_TARGET_DIR:=/tmp/hollow-stress-target}"
export CARGO_TARGET_DIR
if [[ "${SKIP_BUILD:-0}" != "1" ]]; then
  (cd "$repo" && cargo build --release -p hollow-api --bin hollow-api --bin hollow-mcp)
fi
exec python3 "$here/harness.py" \
  --tier "${TIER:-nightly}" \
  --label "${LABEL:-nightly}" \
  --soak-secs "${SOAK_SECS:-120}" \
  --baseline "${BASELINE:-$here/baseline/nightly.json}" \
  "$@"
