# Phase 3 — Profile Diagnostic Daemon

**Weeks 4–12 · Lead: Rust systems engineer**

## Purpose

An out-of-process Rust daemon that performs all profile diagnostics **outside the browser engine**, keeping the Chromium rebase surface minimal (Phase 5 carries only what must live in-browser). The daemon owns: static fingerprint coherence, cookie-jar forensics + provenance grading, workspace collision detection, and DBSC forensics.

## Entry gates

- Phase 2 data model live (`profiles`, `jars`, `proxies` tables).
- Fixture corpus seeded (organic jars, synthetic jars, ABE v20 encrypted, Firefox schema-16, WAF-replay, DBSC-bound).

## 3.0 Daemon architecture

- Single Rust binary, workspace-shared `atlas-types` crate; gRPC/UDS interface to the control plane and the browser fork.
- Modules:
  - `coherence` — static fingerprint rules (§3.1)
  - `jar forensics` — Chromium/Firefox cookie SQLite parsing, ABE/Oscrypt handling (§3.2)
  - `parity` — cross-store LevelDB/IDB/cache parity (§3.2.4)
  - `pedigree` — stealer-log provenance scoring (§3.2.5)
  - `collision` — workspace/proxy exit-IP collision (§3.3)
  - `dbsc` — Device Bound Session forensics (§3.4)
- All diagnostics read-only on user data; quarantine store for parsed jars; correlation IDs in every log line.

## 3.1 Static fingerprint coherence (L3 offline rules)

- OS ↔ WebGL renderer ↔ GPU vendor strings ↔ 51-font OS base sets ↔ Sec-CH-UA ↔ UA ↔ platform/Accept-Language triads.
- **Kernel lag check:** profile kernel vs current Chrome stable — flag > 4 milestones behind; red > 8.
- Hardware plausibility: screen dims, deviceMemory, cores, touch support consistent with claimed OS/device class.

## 3.2 Cookie-jar grading module

*(The "grade cookies from high-trust individuals" system.)*

### 3.2.1 Chromium Cookies SQLite forensics

- Timestamps (µs since 1601 epoch); schema v18–v24 aware.
- `creation_utc` vs `last_update_utc` dispersion: organic = multi-day spread; synthetic = minutes-clustered bursts.
- `last_update_utc == creation_utc` ratio as a synthetic tell.
- CHIPS partition keys (`topframesitekey`), v20 `UNIQUE(sourcescheme, sourceport)`, v24 SHA256(host_key) 32-byte digest validation.

### 3.2.2 ABE v20 / OSCrypt handling

- Detect v10 vs v20 `encrypted_value` prefixes.
- v20 requires DPAPI SYSTEM+User double-wrap + ChromeKey1 CNG + IElevator COM path validation — the daemon must decrypt via the browser's profile-scoped AES-256 sync key or flag undecryptable jars before launch.

### 3.2.3 Firefox branch

- `moz_cookies` schema 16 (expiry seconds → milliseconds since FF142; check `PRAGMA user_version`).
- originAttributes/schemeMap.
- LSNG `storage/default/<origin>/ls/data.sqlite` (+ usage/lastvacuumtime, `.metadata-v2`).
- `places.sqlite` corroboration for browsing-history plausibility.

### 3.2.4 Cross-store parity (strongest authenticity signal)

- Local Storage/IndexedDB LevelDB presence vs cookie domains (CCL: 5–60s batch flush latency; Chrome 129+ Snappy on large values; in-memory SQLite IDB backend flag in 2026).
- Classic synthetic tell: hundreds of cookie domains + empty LS/IDB/Cache dirs → G5 = 0.70.

### 3.2.5 Provenance grading (stealer-log jars)

- Input: full stealer log (cookies + autofill billing + system metadata + screenshots) → **Trust Pedigree Score 0–100**: jar age, multi-store dispersion, geo stability of autofill addresses, device metadata coherence, WAF-token age, DBSC binding.
- Grades: **A ≥ 85** organic high-trust individual · **B 70–84** mostly-organic · **C 50–69** partially synthetic · **D < 50** synthetic/burned.
- Card-jar geo matching: log's device locale/autofill region vs target card BIN region → feeds G8.
- WAF token hygiene: `cfclearance`/`abck`/`_px3`/`datadome`/`reese84` bound to IP/UA/TLS — compare last-launch IP vs current proxy; mismatch → **"Purge Stale WAF Tokens Only"** action (preserve login cookies).

## 3.3 Workspace collision module (G6)

- Local veto: ≥ 2 active profiles sharing a dedicated (non-CGNAT) exit IP → G6 = 0.40.
- Detect proxy-fallback-to-host-IP (compare observed exit vs configured; STUN/DNS leak check).

## 3.4 DBSC forensics (G7)

- Detect Secure-Session-Registration domains, hardware-bound keys; warn before cross-machine sync (0.85 advisory).

## 3.5 Testing

- 200+ unit tests incl. fixture jars: organic-aged, overnight Cookie-Robot, ABE v20-encrypted, Firefox schema-16, cross-IP WAF replay, DBSC-bound.
- Property tests: dispersion scorer monotone in burst concentration; pedigree score monotone in each positive signal.
- Golden-file tests for SQLite schema v18–v24 and Firefox schema 16.

## 3.6 Exit criteria

1. Daemon passes 200+ unit tests incl. all fixture classes above.
2. Jar grading reproduces expected A–D grades on the 50-log fixture corpus (Phase 7 dependency).
3. Workspace-collision module detects the shared-exit-IP and host-IP-fallback fixtures.
4. DBSC forensics flags hardware-bound jars pre-sync.
5. Decision-relevant diagnostics exposed to the control plane with p95 compute < 300 ms per profile (excluding external lookups).
