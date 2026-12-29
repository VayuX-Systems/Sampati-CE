# How assurance is labelled in the bundled packs

A control showing green in Sampati does not always mean the same thing.
This document defines the assurance labels the bundled compliance packs
use, so a self-attestation is never presented as verified assurance.

## The labels

- **Attested (yaml-boolean)** — an automated rule evaluated a boolean
  evidence field and it was true. This means somebody or some plugin
  asserted the fact; it does not mean Sampati independently verified the
  underlying configuration, log or document. A boolean self-attestation
  alone is weak evidence.
- **Evidence submitted, pending review (manual upload)** — a person
  uploaded evidence (for example a PDF, spreadsheet or screenshot) for a
  manual-evidence control. Until a reviewer accepts it, this is a
  submission, not a pass.
- **Reviewed** — a reviewer checked the submitted evidence against the
  control's requirement and accepted it. Review is a human judgement
  recorded in Sampati; it is still not an external audit or
  certification.
- **Not applicable, declared** — the organisation declared that a
  conditional duty does not apply to it, with the reason recorded.
  Conditional controls must not be silently treated as universal passes
  or universal failures.

## Rules

1. Neither attested nor evidence-submitted is verified assurance, and no
   dashboard, report or export may label them as such.
2. Evidence field names in pack yaml rules are proposed Sampati evidence
   payload fields. A rule can only attest once a platform plugin or a
   manual upload flow actually produces that field; until then the
   control is unmapped, not passing.
3. Numeric thresholds are regulatory only where the control description
   or citation says so. Every other numeric target (including evidence
   age and review intervals) is a Sampati default and is labelled as
   such in the control.
4. Severity and owner are Sampati defaults unless a clause says
   otherwise; they describe triage priority, not legal exposure.
5. Proposed, draft or not-yet-in-force duties are labelled per control
   and are not counted as binding. See `COUNTING_RULES.md` for how
   legal status interacts with pack counts.
6. Pack text is paraphrased. Where a framework is licensed or
   restricted, the official text governs; a green control is readiness
   evidence, not legal advice or certification.

Each pack README states which of these labels its controls use and what
evidence types it expects; `EVIDENCE_REGISTRY.md` defines those types.
