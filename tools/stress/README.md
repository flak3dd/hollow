# Hollow stress suite

A live stress harness for the Hollow agent loop. It starts its own scratch
`hollow-api`, a scripted stub model, a local fixture server and a slow proxy,
then drives a catalogue of 65 runs (64 cases plus `S01x`) against practice
sites and local fixtures. Every run is labelled `scripted`: the stub decides
each step, so a pass shows the product's plumbing works (gates, proofs,
journal, MCP, batches, caps, faults, secret scrubbing), not that a real model
would pick the same steps.

## Running it

```sh
# 1. Build the release binaries (any target dir; the harness reads CARGO_TARGET_DIR)
export CARGO_TARGET_DIR=/tmp/hollow-stress-target
cargo build --release -p hollow-api --bin hollow-api --bin hollow-mcp

# 2. Nightly tier (phases 1-4) with a baseline diff
tools/stress/run-nightly.sh            # or SKIP_BUILD=1 to reuse the build

# Other entry points
python3 tools/stress/harness.py --tier phase2
python3 tools/stress/harness.py --only U01,G02 --label debug
python3 tools/stress/harness.py --tier full --soak-secs 600 --label pass4 \
  --write-baseline tools/stress/baseline/full.json
python3 tools/stress/harness.py --tier nightly --list   # print run ids only
```

Results go to `tools/stress/results/<stamp>/` (git-ignored): one JSON per run,
`summary.json`, `summary.txt`, and `baseline-diff.txt` when `--baseline` is set.
The exit code is 1 on a regression against the baseline (a run that was `pass`
or `expected_fail` and is now `fail`) or on any canary leak.

| Variable | Default | Meaning |
|---|---|---|
| `CARGO_TARGET_DIR` / `HOLLOW_STRESS_BIN_DIR` | `<repo>/target` | where `release/hollow-api` and `release/hollow-mcp` are |
| `HOLLOW_STRESS_DATA_ROOT` | `/tmp/hollow-stress-runs` | parent of the per-run scratch data dir; must be under a temp dir |
| `HOLLOW_STRESS_RESULTS` | `tools/stress/results` | results root |
| `HOLLOW_STRESS_PORT_BASE` | `18987` | api, stub, fixtures and proxy use base..base+3 |

## Tiers

| Tier | Groups | What it covers |
|---|---|---|
| `smoke` | 5 runs | quick sanity |
| `phase1` | reads, scroll, forms, auth (+`S01x`) | static reads, pagination, forms, demo logins with proofs |
| `phase2` | gates, handoff | submit/payment/post gates, needs-you, MCP cancel/resume, lease timeout, pause and hand back |
| `phase3` | load, `L03` | 4-profile batch, cap+1 over MCP and HTTP, mixed schedule + batch + MCP, short schedule soak |
| `phase4` | faults, adversarial, secrets | slow/5xx/proxy faults, Chrome kill, API restart, stub hang/malformed/stale ref, injection and challenge fixtures, canary leak runs |
| `extended` | spa, frames, files, tabs, horizon | runs that hit known product gaps (iframes, closed shadow roots, downloads, tabs) |
| `nightly` | phase1-4 | what CI runs |
| `full` | everything | release passes |

`expected_fail` marks a known product gap that the run documents honestly; if
such a run starts passing, update the catalogue and the baseline.

## Safety rules

- Stub model only. The harness points the scratch API at its own stub and never
  configures a real model or API key. A real-model tier needs explicit sign-off.
- Scratch everything: a fresh data dir per run under a temp dir,
  `HOLLOW_NO_KEYCHAIN=1`, `HOLLOW_MASTER_KEY` stripped from the environment.
  Nothing outside that dir is read, written or deleted.
- Ports: binds only its own four ports after `lsof` shows them free. It never
  binds or probes protected ports (9878, 8787, 3000, 5174, 51836, 18933) and
  refuses to start unless its stub answers `/health` with `hollow-stress-stub`.
- Processes: it stops only what it started. Chrome is killed only when its
  command line contains this run's scratch data dir, never Hollow.app.
- Live sites: practice and read-only targets only, at most one request per
  second per host, no sign-ups, posts, purchases or captcha solving. G02 stops
  at the checkout payment gate and cancels; it never completes an order.
- Secrets: the only credentials are the published demo passwords of the
  practice sites and a dummy canary (`CANARYPW-...`) plus a dummy TOTP seed.
  The leak scan fails any run where the canary shows up in the task view,
  prompt, artifacts or API log. Never put a real secret in this directory.
