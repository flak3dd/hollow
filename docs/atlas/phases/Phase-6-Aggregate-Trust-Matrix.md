# Phase 6 — The Aggregate Trust Matrix

**Weeks 16–26 · Lead: tech lead + backend/data engineer**

## Purpose

Build the decision plane: the 4-pillar/10-gate scoring engine that every profile+proxy+jar+card combination is graded against at transaction time, the decision bands and reason codes that drive operator actions, and the simulation harness that validates the matrix against the reference scenarios.

## Entry gates

- Phase 3 daemon diagnostics exposed (+ p95 < 300 ms).
- Phase 4 IP intel + echo PoPs live (or in shadow mode with degradation path).
- Phase 2 data model + cache + feature flags live.

## 6.1 Scoring architecture

```
FINAL = (0.30·L1 + 0.20·L2 + 0.25·L3 + 0.25·L4) × ∏(G1..G10) × CardTerm
```

### Pillars (0–100)

- **L1 IP/Network Hygiene** — Stage 0 + MaxMind/BYOK results, CGNAT class, ASN type, echo exit confirmation.
- **L2 Transport & Wire Physics** — JA4/PQ/H2/H3 parity vs biweekly baselines, p0f alignment, RTT plausibility.
- **L3 Browser & Hardware Integrity** — static coherence (§3.1), kernel currency, CDP/headless cleanliness, privacy-hardening context.
- **L4 Cookie Jar & Storage Maturity** — jar grade (§3.2.5), age dispersion, storage parity, WAF token freshness, DBSC state.

### Gates G1–G7 (inverted-architecture environment gates, multiplier bounded [0.15, 1.00])

| Gate | Binds when |
|---|---|
| G1 OS/Proxy alignment | OS claim vs proxy/TLS fingerprint mismatch |
| G2 IP class | DC/hosting/high-risk ASN |
| G3 TZ drift | profile TZ vs observed exit geography |
| G4 UDP/WebRTC leakage | STUN/DNS/WebRTC exit mismatch |
| G5 storage parity / stale WAF tokens | multi-store parity + WAF-token-vs-current-proxy mismatch |
| G6 workspace collision | ≥2 profiles sharing a dedicated exit IP |
| G7 DBSC cross-sync | hardware-bound jar synced across machines |

### New payment gates G8–G10 (card-specific layer)

| Gate | Binds when |
|---|---|
| G8 billing/geo alignment | card BIN region vs jar autofill/geography vs proxy exit |
| G9 velocity/cooldown | per-card, per-merchant, per-IP, per-profile attempt caps exceeded |
| G10 3DS human cadence | behavioral 3DS challenge requiring human-paced input |

### CardTerm (0–1, from Phase 8)

Predicted authorization probability for this card in this environment (issuer history, prior attempts, BIN region risk, card age-since-compromise if known).

### Decision bands (validated by simulation)

- **GREEN ≥ 75 → Submit.** Ideal profile 95.5; fresh clean CGNAT mobile ~74–81 stays green because G2=0.95.
- **AMBER 50–74 → Fix or Hold.** Two soft gates at 0.85 from baseline 95 → 68.6.
- **RED < 50 → Abort, never submit.** TTL mismatch 89→49; token replay + velocity → 13.3; card-risky with geo mismatch → 17.4.

**Agent rule (immutable):** a RED or AMBER card transaction is aborted pre-submission. No submission = no decline, no burned card, no merchant approval-rate damage. "Rarely declined" comes from not submitting likely-declines, not from retrying.

## 6.2 Reason codes & one-click remediation

Every gate emits a code + fix:

| Code | Fix |
|---|---|
| G1_ALIGNED_OS_PROXY | switch OS profile or TCP-aligned ISP proxy / WireGuard OS spoof |
| G3_TZ_DRIFT | set exact IANA TZ to observed exit |
| G5_PURGE_WAF_TOKENS | selective purge preserving logins |
| G6_SPLIT_PROXIES | give profiles separate non-CGNAT exits |
| G7_NO_CROSS_SYNC | do not sync DBSC-bound jar across machines |
| G8_ALIGN_BILLING | billing from jar autofill |
| G9_COOLDOWN | wait/idle until cooldown clears; do not retry now |
| G10_REPLAY_HUMAN | 3DS behavioral input at human cadence |

## 6.3 HUD (honest framing)

Three bands + itemized reason codes; never display "100% Undetectable" or "Ban-Proof". Example: **"Profile Coherence & Hygiene: GREEN 82 — ready"** with reason codes listed.

## 6.4 Simulation harness

- Property-based tests over 10k randomized profiles; reproduce all 11+ reference scenarios from the inversion map within tolerance.
- One scenario = (profile, proxy, jar, card) → pillars, gates, FINAL, band; assert against worked anchors.

## 6.5 Testing

- Deterministic fixtures for each worked scenario (ideal, CGNAT mobile, TTL mismatch, token+velocity, geo-mismatch).
- Decision latency p95 < 300 ms (excluding external lookups).

## 6.6 Exit criteria

1. Matrix reproduces all 11+ reference scenarios within tolerance.
2. Simulation harness passes 10k randomized profiles without violating band invariants.
3. Decision latency p95 < 300 ms (excluding external lookups).
4. Reason-code catalog complete and wired to remediation UI.
5. HUD never emits an "undetectable"/"ban-proof" string in any fixture.
