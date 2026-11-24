# Phase 2 — Control Plane, Repo, CI, Data Model

**Weeks 2–8 · Lead: tech lead + backend/data engineer**

## Purpose

Stand up the engineering substrate: repository topology, CI, the Postgres/Redis data model that every phase reads and writes, scheduling/caching strategy for external intel, BYOK vault, and observability with feature flags so every gate and external call is kill-switchable.

## Entry gates

- Phase 1 exit criteria recorded (IRB, MoU, ToS table, chain-of-custody SOP).
- Team provisioned with repo access and CI runners.

## 2.1 Repository topology

```
atlas/
  daemon/            # Rust Profile Diagnostic Daemon (phases 3, 5, 7, 8)
  browser-fork/      # minimal Chromium/Gecko patches (phase 6)
  echo-pops/         # fingerproxy/ja4+tokio-quiche, p0f, RTT (phase 4)
  control-plane/     # API server, scheduler, Redis, Postgres (phase 2)
  test-merchant/     # our checkout site w/ fraud SDKs + gateway (phase 8)
  trust-matrix/      # scoring engine, gates G1–G10 (phase 6)
  analytics/         # cohort runner, stats, dashboards (phase 9)
  docs/              # IRB, MoU, ToS, SOPs, runbooks
```

Conventions:

- One crate/package per plane; shared types live in a small `atlas-types` crate to avoid cyclic deps.
- Every repo package must build and test green in CI before merge; pre-commit runs fmt+clippy+test.
- `docs/` mirrors the phase sub-specs; every phase exit records evidence links here.

## 2.2 Core data model (Postgres + Redis cache)

```sql
profiles(id, os_claim, gpu, fonts_hash, ua, client_hints, kernel_version,
         proxy_id, jar_grade, jar_provenance, last_launch_at, status)

proxies(id, type, endpoint, exit_ip, asn, cgnat, mm_insights jsonb,
        first_seen, last_checked, exit_ip_history[])

jars(id, profile_id, source_log_id, grade_score, age_days, dispersion_score,
     chips_ratio, storage_parity, waf_tokens jsonb, dbsc_bound bool)

cards(id, cohort, bin, issuer_country, state, source, acquired_at,
      attempts[], last_attempt_at, cooldown_until)

matrix_runs(id, profile_id, proxy_id, jar_id, card_id, pillars jsonb,
            gates jsonb, final_score, decision, reason_codes[], created_at)

transactions(id, matrix_run_id, merchant, amount, decision, auth_result,
             decline_code, 3ds_friction, chargeback bool)
```

Notes:

- `matrix_runs` is the immutable scoring snapshot — append-only, no updates.
- `transactions.matrix_run_id` ties every real outcome to the exact scoring state at submission time (agent-contract rule 4).
- Card state machine fields (`attempts[]`, `cooldown_until`, `state`) implement the Phase 8 velocity discipline.
- All card-adjacent columns encrypted at rest; chain-of-custody metadata on `cards.source`/`acquired_at`.

## 2.3 Scheduling & caching

- **IP-change gate:** skip all external lookups if the exit IP is unchanged since the last check.
- **Differential-TTL Redis cache:** DC ASN 24h · clean residential 10–60 min · flagged residential/CGNAT 1–15 min.
- **Nightly refresh** of IPinfo Lite + IPLogs local datasets (Stage 0 pre-filter, $0).
- **Biweekly CI job:** capture stock Chrome (2-week train) and Firefox JA4/PQ/H2/H3 baselines against our echo servers (replaces discontinued ja4db.com).
- Cache writes include source + fetched-at + TTL class so staleness is auditable.

## 2.4 Config, secrets, observability

- **BYOK key vault:** encrypted at rest; user-supplied keys never leave the client except directly to the vendor (Phase 4 legal modes).
- **Structured logging:** JSON, correlation IDs across daemon → control plane → matrix.
- **Feature flags** for every gate and every external call, kill-switchable from the control plane without redeploy.
- Observability dashboards: billable-call volume by vendor, cache hit ratio, gate fire rates, decision latency.

## 2.5 CI

- Rust workspace (daemon, trust-matrix, control-plane services) — fmt, clippy `-D warnings`, test.
- Chromium-fork patches build job (Phase 5) triggered on browser-fork changes.
- Echo PoP integration job (Phase 4) — smoke tests against dev PoPs.
- Nightly dataset refresh job with freshness alerts.
- Biweekly baseline-capture job (§2.3).
- Test-merchant deployment job gated to the research environment only.

## 2.6 Exit criteria

1. CI green on all packages.
2. Data model migrated (all six tables live with indexes and encryption-at-rest on card fields).
3. Echo CI baseline job produces the first Chrome/Firefox reference hashes.
4. Differential-TTL cache demonstrably skipping billable calls (shadow-mode report).
5. Feature flags and kill switches wired for every external call.
