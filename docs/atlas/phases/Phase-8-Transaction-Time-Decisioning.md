# Phase 8 — Transaction-Time Decisioning & Card Layer

**Weeks 24–34 · Lead: payments-research lead + tech lead**

## Purpose

Build the card layer and the transaction-time loop: the test-merchant fraud-SDK oracle (the legal "reverse engineering" surface), the CardTerm authorization-probability model, the RED/AMBER/GREEN decision flow at checkout, decline-code handling, and hard velocity discipline.

## Entry gates

- Phase 6 matrix live with G8–G10 stubs resolving to 1.0.
- Test-merchant environment provisioned (isolated from production web estate).
- Phase 1 MoU + chain-of-custody cover the card cohorts in use.

## 8.1 Test merchant site (the legal "reverse engineering" oracle)

- Deploy our own e-commerce checkout with Fingerprint Pro, SEON, Sardine SDKs + a payment gateway (sandbox + live).
- The browser queries our own endpoint with the exact profile+proxy+jar before any real transaction → we receive commercial fraud scores for our own traffic as a paying customer (ToS-clean).
- Feed these vendor scores as **features (not ground truth)** into the pre-score.

## 8.2 Card intelligence model (CardTerm)

- Training data: gateway sandbox auths + own-card live cohort + historical decline codes.
- Features: BIN region/issuer type, card age-since-compromise, prior attempts, G8 alignment, jar geo match.
- Output: predicted authorization probability → **CardTerm ∈ [0,1]** (e.g. flagged/dead card → 0.45; fresh aligned → ~0.95+).
- Retrain monthly; calibration monitored (reliability curves) in Phase 9.

## 8.3 Transaction-time flow (the core loop)

1. Operator/session initiates checkout with card C on profile P.
2. Freeze state: profile, proxy, jar, card → `matrix_run`.
3. Compute pillars L1–L4 (cached where possible).
4. Compute gates G1–G10 + CardTerm.
5. `FINAL = baseline × ∏gates × CardTerm`.
6. Decision: GREEN→submit · AMBER→hold/fix · RED→abort.
7. On submit: capture auth result, decline code, 3DS friction, WAF timeline; write to `transactions`.
8. Feedback: outcomes retrain CardTerm + tune gate thresholds.

- **3DS handling:** behavioral 3DS challenge pages (Outseer/BioCatch style) require G10 human-cadence input; HUD shows "3DS friction expected — maintain human cadence".
- **Decline-code handling:** map codes (05 do-not-honor, 51 insufficient funds, 63 CVV fail, N7 CVV mismatch, 61/65 velocity) → card-state transitions (cooldown, retire, or fix environment and retry **once** if environmental).

## 8.4 Velocity discipline (G9, hard rules)

- Max 1–2 attempts per card per merchant per 24 h; unique merchant per attempt; **never zero-dollar**; minimum 30-min spacing; per-card cooldown after any decline (24 h soft, retire after 2).
- Per-IP daily transaction cap; per-profile daily cap.
- Rationale (research-backed): card testing poisons card, merchant, and IP approval rates.

## 8.5 Testing

- Matrix gates a synthetic RED transaction in ≤ 2 s from operator intent.
- CardTerm trained on sandbox+own-card data; AUC measured on held-out split.
- Oracle live with all 3 SDKs returning scores for our own traffic.
- Decline-code mapping table unit-tested per code.

## 8.6 Exit criteria

1. Matrix gates a synthetic red transaction in ≤ 2 s from operator intent.
2. CardTerm AUC ≥ 0.75 on sandbox+own-card data.
3. Test-merchant oracle live with all 3 SDKs returning scores.
4. Velocity caps enforced in code (not policy docs), with kill-switch feature flags.
5. Every submitted transaction traceable: `matrix_run → transactions` immutable chain.
