# Phase 9 — Controlled Validation Study

**Weeks 34–46 · Lead: payments-research lead**

## Purpose

Run the controlled study that measures whether matrix gating actually reduces live-decline rate, with statistics that survive peer review and honesty sections that document what the matrix cannot see. This phase produces the evidence and the dataset Visa/Mastercard receive.

## Entry gates

- Phases 1–8 exit criteria recorded (esp. MoU, IRB coverage of bought-card cohort).
- Matrix + oracle + velocity caps live in the research environment.

## 9.1 Design

- **Arms:**
  - (A) ungated own-card baseline
  - (B) matrix-gated own-card
  - (C) ungated bought-card (small, MoU-covered)
  - (D) matrix-gated bought-card (primary)
- Diverse merchants (digital goods, retail, subscription), BIN regions; randomized profile assignment.
- n per arm powered for decline-rate difference (≈ 100 tx/arm for 30% vs 3% at α=0.05, power 0.8 — exact n from pilot variance).
- **Primary endpoint:** live-decline rate D vs B (and D vs C).
- **Secondary:** false-abort rate (greens the matrix wrongly rejected), 3DS challenge rate, chargeback rate, score calibration.

## 9.2 Instrumentation

- Every transaction logged: matrix snapshot, decision, auth result, decline code, WAF timeline, behavioral session recording (with consent/IRB coverage).
- Immutable audit trail for issuer partners (append-only storage; hash-chained `matrix_run` ids).

## 9.3 Honesty & ceilings (must appear in the report)

- A flagged/dead bought card declines regardless of environment — the matrix can only predict and abort (hence "rarely", not "never").
- Fresh residential proxy recall is 0–24% within 5 minutes (Peakhour n=25) — IP intel is probabilistic, never proof of clean.
- Silent shadow scores, behavioral-biometric ML, and consortium graphs (Sift 34k sites, Mastercard 125B tx/yr scoring in ~50 ms) are structurally unobservable — the matrix approximates, not replicates, issuer-side judgment.
- Goodhart risk: passing our own oracle ≠ passing every merchant; report per-merchant variance.

## 9.4 Deliverables to Visa/Mastercard

- Detection-gap analysis.
- Card-testing early-warning improvements.
- DBSC/ECH/PACT impact assessment.
- Measured ceiling of device/IP intelligence at transaction time.

## 9.5 Testing

- Statistical protocol reviewed by an external statistician before unblinding.
- Power analysis re-run on pilot variance; n adjusted before arms run.
- Calibration (reliability curves) computed for CardTerm and FINAL.

## 9.6 Exit criteria

1. Statistically significant decline-rate reduction in D vs C (and B vs A).
2. False-abort rate ≤ 15%.
3. Chargebacks on the bought-card cohort remediated per MoU.
4. Issuer partner sign-off on the dataset.
