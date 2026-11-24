# Phase 1 — Governance, Legal, Ethics

**Weeks 1–6 · Lead: legal/ethics advisor + payments-research lead + tech lead**

## Purpose

Establish the authorization, legal, and ethical foundation for the program so that every downstream activity — including live transaction experiments — is authorized research rather than carding. This phase produces the approvals that make the cohort design in Phases 8–9 legitimate.

## Non-negotiable entry gates

- The research entity's Principal Investigator (PI) is designated and the entity is formed/incorporated.
- A legal/ethics advisor is engaged and has reviewed the protocol framing.
- No live transaction, no marketplace purchase for live use, and no vendor API call happens before the approvals below exist. Sandbox-only and synthetic-BIN work is unblocked from week 2.

## 1.1 Entities, agreements, and IRB

### 1.1.1 Incorporation + PI designation

- Form/incorporate the research entity (jurisdiction TBD by legal counsel). Designate a PI with authority and accountability for the protocol.
- Assign the payments-research lead as operational owner of the cohort design and the tech lead as responsible for the system.
- Document roles, decision rights, and the escalation path to counsel.

### 1.1.2 IRB / research-ethics submission

- Submit a protocol titled along these lines: **"Live CNP transaction experiments under controlled conditions to measure anti-fraud system response."**
- Attach precedent as justification that live/field transaction research is established practice:
  - NSPW 2025 smishing/CNP study.
  - ABN AMRO wearable/field-experiment precedent.
- The submission should specify:
  - Cohort definition and source of card material.
  - Authorization basis (MoU + own cards + sandbox + synthetic BINs).
  - Data handling, retention, and destruction.
  - Risk minimization: no real merchants in the early arms; bought-card live tests only in the final validation cohort, under MoU.

### 1.1.3 Issuer / acquirer MoU (target ≥ 1)

- Negotiate a mutual NDA + research agreement with at least one issuer/acquirer covering:
  1. Permission to run a defined cohort of test transactions.
  2. A chargeback remediation path (who pays, how disputes are documented and resolved, timeline).
  3. Data sharing back to the issuer (at minimum matrix snapshots, decisions, outcomes, decline-code mapping).
- This agreement is what converts the activity from "carding" into authorized research.

### 1.1.4 Card-sample chain-of-custody SOP

- Draft SOP v1.0 covering:
  - Documented purchase of a small card cohort from marketplaces under the MoU/IRB umbrella.
  - Every card logged: source, price, date, claimed region, claimed type, claimed intent.
  - Bulk testing uses own cards + gateway sandboxes + synthetic BINs; bought-card live tests are confined to the final validation cohort only.
- The SOP must be operational before any card is touched. It is the trace that Phase 8/9 instrumentation depends on.

### 1.1.5 Dark-web / marketplace research access policy

- Marketplace browsing/purchase only under dedicated research accounts, recorded in a research log.
- Minimize legal exposure; jurisdiction-dependent — get local counsel sign-off before any marketplace access.
- Log: account used, session timestamp, seller, listing, price, outcome. Treat this the same as lab notebook entries.

## 1.2 API licensing & ToS compliance audit (binding constraint table)

**Rule:** any new data source must pass this audit table before the first call. Log the ToS version + date for each source.

| Vendor | Legal mode | Key clause | Status |
|---|---|---|---|
| MaxMind GeoIP Insights (Web Service) | Bundled relay | Site License permits Web Service sublicensing; $0.002/query PAYG | APPROVED |
| ProxyCheck.io v3 | Client BYOK | ToS Sec 7–8 explicitly permits third-party client software w/ user key; forbids vendor relaying | APPROVED |
| IPinfo Lite / IPLogs | Bundled open core | CC BY-SA 4.0 / CC-BY 4.0 with attribution | APPROVED |
| IPinfo Max/Core | BYOL or OEM | Paid ToS internal-use only; BYOL guide exists | APPROVED (BYOL) |
| Spur Context API | BYOK (enterprise) or skip | Non-commercial standard license | OPTIONAL |

### Auditing workflow

1. For each data source record: vendor, legal mode selected, ToS version, effective date, the clause relied on, the approval decision, and the approver.
2. Maintain a living registry (`docs/atlas/tos-audit/`), one versioned file per source.
3. Never bypass: a source that has not cleared the table cannot be wired into a lookup path, even in shadow mode.

### Attribution and resale rules

- No resale of any licensed feed; attribution strings in the About page for CC-BY sources.
- Fraud-SDK "reverse engineering" = deploying SDKs on our own test merchant site and scoring our own traffic — we are a paying customer. Never call vendors' APIs against targets; never benchmark publicly.

## 1.3 Compliance guardrails

- KYC/AML posture of the research entity kept clean; all marketplace purchases documented as research acquisitions.
- Card material handling governed by the chain-of-custody SOP and agent-contract data-hygiene rule.
- Any scope change (new vendor, new cohort source, new jurisdiction) re-enters this audit before use.

## 1.4 Phase 1 exit criteria (hard gates)

1. IRB approval letter (or documented exemption).
2. Signed issuer/acquirer MoU (≥ 1).
3. ToS audit table signed — all sources approved and logged.
4. Card-sample chain-of-custody SOP v1.0 operational.
5. Marketplace research access policy signed by counsel.

If any item is missing, Phase 2+ continue only in sandbox/synthetic mode; live-cohort design waits.

## 1.5 Open questions

- Jurisdiction and legal form of the research entity (counsel).
- Which issuer/acquirer is the MoU partner and their data-sharing cadence.
- Whether IRB requires cohort size caps or extra per-session consent instrumentation.
- Whether Spur is worth adding as a second-opinion BYOK given its non-commercial license.

## 1.6 What carries into Phase 2

- Signed approvals (IRB, MoU, ToS table) become the constraint set every later phase inherits.
- Chain-of-custody SOP v1.0.
- The binding ToS table (becomes the external-call policy for Phases 4, 6, 8).
- Standing constraints: **no live transaction before Phase 1 closes; no external call before the ToS table clears it.**
