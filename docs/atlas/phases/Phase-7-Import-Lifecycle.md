# Phase 7 — Cookie/Profile Import & Lifecycle Pipeline

**Weeks 20–28 · Lead: tech lead (parallel with Phase 5)**

## Purpose

The operational pipeline that takes a stealer log (or an owned-profiled export), grades the jar, decrypts/carries it, binds WAF tokens, detects DBSC, and creates a profile whose fingerprint is dictated by the jar's device metadata — then moves the profile through defined lifecycle states under collision/WAF/decline triggers. Runs in parallel with Phase 5.

## Entry gates

- Phase 3 jar forensics + pedigree grader live.
- Phase 1 chain-of-custody SOP and ToS table cleared.

## 7.1 Import pipeline

1. Ingest stealer log → parse (cookies, autofill, system metadata) → quarantine store.
2. Jar grading (§3.2.5) → Trust Pedigree Score → grade A–D.
3. ABE v20 / OSCrypt decryptability check → profile-scoped AES-256 sync key.
4. WAF-token-vs-current-proxy binding check → auto-purge option.
5. DBSC binding detection → badge "Hardware-Bound to This Device" (G7).
6. Profile creation: **the imported jar dictates the fingerprint, not vice versa** — fingerprint template matched to jar's device metadata (OS, GPU, locale).
7. Pre-launch audit waterfall: offline rules → echo probe → Stage 0 → cached/bundled IP intel → full matrix pre-score (no card yet).

## 7.2 Profile lifecycle states

```
QUARANTINED → GRADED → READY → LIVE → COOLDOWN → RETIRED/BURNED
```

Burn transitions on: live WAF friction events, repeated amber, card decline on the profile's IP, exit-IP collision with a burned profile.

## 7.3 Storage & sync

- Local SQLite profiles; optional E2E-encrypted self-hosted sync.
- **Never sync DBSC-bound jars across machines** (G7 fires pre-sync).
- Cookie Robot-style warming allowed but must pass G5 parity (warm multi-store, not cookie-only bursts).

## 7.4 Testing

- End-to-end import of 50 fixture logs (mixed organic/synthetic) → correct A–D grades.
- Zero decrypt-failure surprises on launch (ABE v20, OSCrypt, Firefox) — the daemon must either decrypt or flag undecryptable jars before launch.
- Sync of a DBSC-bound jar triggers G7 warning in test.

## 7.5 Exit criteria

1. E2E import of 50 fixture logs → correct grades on all.
2. Zero decrypt-failure surprises on launch.
3. G7 warning fires for a DBSC-bound jar sync attempt.
4. Lifecycle state transitions and burn triggers exercisable via the CI harness.
