# Common control layer

Status: wired end to end in the backend — definitions and row-level
mappings ship as data, sync into SQLite, drive evaluation and derivation,
and are served over the API. Dashboard pages consume the API contract
below.

## Why

Most controls repeat across frameworks (MFA, encryption, logging,
backups, access reviews). The same real-world control appears as a
separate requirement in DPDP, ISO 27001, CIS, GDPR and more, so the user
does the work once but is asked many times. The common control layer
inverts this: **real controls once, framework requirements mapped to
them, one evidence set passes many frameworks.**

Framework requirements are never deleted. They remain the audit truth —
citations, severity, framework-specific extras — and their status is
still materialised into `findings`, so posture, exports and audit
history keep working exactly as before.

## What ships

- `backend/crates/sampati-core/common-controls/definitions.yaml` — 211 common
  control definitions, every one with at least one mapped CE requirement. Each has
  a stable id (`IAM-07`, `PRI-02`, …), category, evidence types, a test,
  manual-evidence guidance, owner hint and review interval.
- `backend/crates/sampati-core/common-controls/mappings/<pack>.yaml` — row-level
  mappings for the eight bundled packs: 985 of 986 requirements mapped
  (99.9%). The one remaining requirement (GDPR-108, court suspension of
  parallel proceedings) is procedural awareness, not an organisational
  control, so it stays unmapped and keeps being evaluated directly.
- Earlier built-in ids `CC-01` … `CC-28` resolve through the
  `legacy_aliases` table in the definitions file.

## Mapping types and derivation

| Type | Meaning | Derivation |
| --- | --- | --- |
| `equivalent` | Satisfying the common control satisfies the requirement | Inherit common-control status |
| `subset` | Requirement demands less than the common control | Inherit common-control status |
| `superset` | Requirement demands more (a delta) | Common-control pass + delta pass = pass; common-control pass alone = partial |
| `related` | Informational only | Never auto-passes; direct evaluation |
| *(unmapped)* | No mapping asserted | Direct evaluation, unchanged |

With several mappings on one requirement the weakest contribution wins
(fail > unknown > partial > pass). One guard: a direct pass is never
downgraded by an unknown/partial common control — direct evidence that
the requirement itself passes is stronger than missing common-control
evidence — but a failing common control still fails the requirement.

The bundled mapping types are deliberately conservative. Round 1 was a
keyword-clustering first pass; round 2 mapped the remaining rows
semantically, adding new common controls where no existing control fit
rather than forcing a wrong mapping. `equivalent` (118) is used only
where the obligation is genuinely the same, narrower framework rows are
`superset` with the row-specific extra as the delta (789), and loosely
related rows are `related` (78) and never auto-pass. Expert review can
promote or demote any mapping; the data files are the place to do it.

## Evaluation flow

```
manual upload against a common control / collected evidence
  -> evaluate common controls (same rule evaluator)
       -> common_control_findings
  -> derive each mapped requirement's status (table above)
  -> materialise into findings (existing table and shape)
  -> per-framework posture (existing) + common-control posture (new)
```

Manual evidence can be uploaded once against a common control
(`common_control_id` on `POST /v1/evidence/manual` and the multipart
upload) instead of once per framework requirement. Legacy uploads
against a single requirement keep working.

## Honest counts

Reports must distinguish **unique controls** from **framework
mappings**: 211 common controls carrying 985 mappings is not "985
controls". The API returns both, plus coverage (mapped vs total
requirements) overall and per framework, and the tests verify they
reconcile.

## Mapping confidence and review status

Every mapping carries a confidence (`high` / `medium` / `low`) and a
`review_status`. **Independent expert review of these mappings is still
pending**: every definition is `status: draft` and every mapping is
`review_status: draft`. Until review lands, treat the layer as a
scoping and evidence-reuse aid, not legal advice or an audit opinion.
The API surfaces both fields so the dashboard can label draft mappings
wherever they are shown.

## API

- `GET /v1/common-controls?category=&status=&framework=&q=` — list with
  per-control status, mapped counts, frameworks, mapping-type and
  review-status counts, plus overall posture and coverage.
- `GET /v1/common-controls/{id}` — one control (legacy `CC-01` style ids
  resolve too) with its mapped requirements: mapping type, confidence,
  review status, delta and current finding status per requirement.
- `GET /v1/common-controls/posture` — overall common-control posture,
  per-framework coverage and posture, and total coverage.
- `GET /v1/overview` also carries a `common_control_posture` headline summary,
  kept separate from per-framework posture; the two are never blended
  into one number.
- `GET /v1/common-controls/review-queue?status=pending` — auto-mapping
  suggestions awaiting a human (see below), with candidates and scores.
- `POST /v1/common-controls/review-queue/{id}/resolve` — admin only;
  `{action: "approve" | "create_unique" | "reject", common_control_id?}`.

## Plugin auto-mapping

A plugin that brings a list of controls maps to the catalogue
automatically on install/sync — no manual configuration. Inputs, all
optional (old plugins keep working): a compliance pack's own control
rows, `provides_controls` declared in `manifest.yaml` (id, title, and
optionally the exact `common_control_id`, description, category,
keywords, evidence types), `provides_common_controls` exact IDs, and a
pack `mapping_file` of exact declarations.

Matching rules, in order:

1. **Exact ID** asserted by the author (or the incoming control_id is a
   catalogue ID; legacy `CC-01`…`CC-28` aliases resolve): mapped as
   `equivalent`, `review_status: draft`. If that ID is not in the
   catalogue yet, the control is added under it first, with the plugin
   recorded as its source.
2. **Strong text match** (identical normalised titles, or a high score
   with a clear margin over the runner-up): a draft `related` mapping
   plus a review-queue entry. `related` never auto-passes, so a machine
   guess cannot produce a false pass; only an admin approving the queue
   entry upgrades it to `equivalent` (`review_status: reviewed` — an
   admin decision, not claimed as expert review).
3. **Weak or ambiguous match**: review queue only, no mapping row, and
   no catalogue addition (a near-duplicate would poison future
   matching). The requirement keeps direct evaluation.
4. **Unique control** (nothing in the catalogue is close): added to the
   catalogue automatically under a new `PREFIX-NN` id, `status: draft`,
   `source_bundle: plugin:<plugin_id>`, provenance recorded, and mapped
   to itself. A later plugin bringing the same control reuses that
   entry instead of duplicating it.

The eight bundled packs are the one exception: their rows already carry
curated draft mappings, and the unmapped remainder is a known
expert-mapping gap, so auto-mapping does not invent entries for them
unless they declare new controls. Rows that already have a mapping are
never given a second guessed one. Re-running sync is idempotent, and a
rejected suggestion stays rejected.

## Mapping review checklist

- [ ] Clause citation checked against the official source text
- [ ] Mapping type re-assessed (equivalent must be earned, not assumed)
- [ ] Confidence re-assessed by a reviewer who did not write the mapping
- [ ] Evidence type is something a plugin or manual upload can produce
- [ ] Test rule uses only fields the evidence actually carries
- [ ] CE/EE boundary respected (no EE-only capability implied)

## Citations, licensing and tiers

Sampati ships its own wording — common-control objectives, test procedures
and evidence guidance written by VayuX — plus factual citation IDs pointing
at framework clauses (for example `ISO/IEC 27001:2022 A.5.15`, `SOC 2 CC6.1`,
`NIST SP 800-53 AC-2`). Verbatim text is included only for public-domain or
verified open-licence sources (for example NIST publications); the code
rejects verbatim text for proprietary frameworks. No paid OEM mapping feed
is used.

Two separate responsibilities, kept separate on purpose:

- **Mapping accuracy** is Sampati's judgement: mappings are labelled draft
  until independent expert review, with confidence and review status shown.
  A mapping is not a certification and not legal advice.
- **Verbatim regulatory text** is not provided for proprietary standards.
  For ISO/IEC 27001, SOC 2 (AICPA), PCI DSS and similar publications, you
  are responsible for holding a licensed copy and reading the cited clause
  there. A citation ID is a pointer, not a substitute for the standard.

Tier gating is by crosswalk breadth, not by withholding text: Community
Edition exposes the crosswalk for the eight bundled frameworks (DPDP,
CERT-In, ISO/IEC 27001, NIST CSF, CIS Controls, GDPR, Essential Eight,
IT-SPDI); Enterprise Edition unlocks 60+ frameworks. Evidence, owners and
tests are keyed to common controls, so upgrading CE to EE adds clauses and
mappings only — already-passing common controls satisfy the newly unlocked
equivalent/subset clauses with no evidence re-upload and no migration.
Framework metadata (standard version, official source, licence class,
review state) is available at `GET /v1/frameworks/metadata`.
