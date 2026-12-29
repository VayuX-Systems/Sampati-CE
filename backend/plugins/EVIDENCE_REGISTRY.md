# Evidence types used by the bundled packs

Pack controls name the evidence they expect by type. This registry gives
each type one meaning across all eight bundled packs, so the same upload
or plugin payload can satisfy the same-named requirement everywhere, and
so synonyms do not drift apart pack by pack.

## Register-style evidence

- `audit_report` — a completed audit or assessment report covering the
  control's scope and period.
- `breach_register` — the record of personal-data / security breaches,
  notifications made and timelines followed.
- `compliance_register` — the organisation's register of applicable
  obligations, owners and review dates.
- `consent_record` — records showing consent was requested, given,
  refused or withdrawn, with the notice version shown.
- `data_inventory` — the inventory of personal / regulated data held,
  its purpose, location and retention.
- `dpia_register` — data protection impact assessments and their
  outcomes.
- `dsar_register` — data-subject / data-principal requests received and
  how each was answered.
- `grievance_register` — grievances received, acknowledged and resolved.
- `incident_register` — security incidents detected, reported and closed,
  including regulator reporting where required.
- `kyc_register` — know-your-customer records for the classes of
  subscriber or customer the duty covers.
- `processor_register` — processors / vendors handling regulated data,
  their contracts and review status.
- `subscriber_register` — subscriber records a direction requires to be
  maintained and produced on demand.
- `transfer_register` — cross-border or third-party data transfers and
  the basis for each.
- `vendor_register` — vendors in scope of the framework and their
  assessment status.

## Document-style evidence

- `contact_register` — designated points of contact (for example for
  incident reporting) and proof they are current.
- `privacy_notice` — the published privacy notice, in the languages and
  versions actually shown to users.
- `retention_schedule` — how long each data class is kept and how
  deletion is performed and evidenced.

## Configuration-style evidence

- `log_config` — logging configuration showing what is logged, where
  logs are kept and for how long.
- `security_config` — security configuration artefacts (settings exports,
  policy configuration, scan output) backing an automated rule. A bare
  boolean assertion without the artefact is attested only; see
  `ASSURANCE_LABELING.md`.

## Rules

1. A control names its required evidence type(s) in its definition;
   manual controls also give upload guidance. Accepted manual upload
   formats are stated per pack (commonly pdf/docx/xlsx/png).
2. Evidence age matters: a control's maximum evidence age is its review
   interval, and stale evidence must be refreshed and re-tested rather
   than silently carried forward.
3. Evidence field names in yaml rules are proposed Sampati payload
   fields. Platform plugins and manual upload flows must be built or
   mapped to produce them before automated checks can pass; an unmapped
   field is a gap, not a pass.
4. If a new evidence type is needed, add it here in the same pull
   request that introduces it, with a definition another pack could
   reuse. Do not coin a pack-local synonym for a type that already
   exists above.
