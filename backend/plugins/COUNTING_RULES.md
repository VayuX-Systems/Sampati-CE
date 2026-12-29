# How compliance pack controls are counted

Every bundled compliance pack README reports its size with the same set of
numbers. This document defines those numbers so a count quoted in one pack
means the same thing in every other pack, and so nobody quotes a raw row
count as if it were the size of the underlying framework.

## The numbers in each pack README

- **Raw rows** — the number of control records shipped in the pack's
  `controls/controls.yaml`. This is a count of Sampati records, nothing
  more. **Never quote raw rows as the framework denominator**: a framework
  does not have "304 requirements" just because a pack ships 304 rows.
- **Unique dedup controls** — raw rows after collapsing records that are
  the same requirement repeated, for example the same Essential Eight
  requirement restated at maturity levels ML1, ML2 and ML3. When raw rows
  and unique dedup controls differ, the pack README says why.
- **Enumerated** — controls that map one-to-one onto a numbered item in
  the official source (a safeguard, subcategory, annex control or
  requirement-instance), so coverage can be checked item by item against
  the source's own list.
- **Enumerated title-only** — enumerated items where only the official
  title could be used, for example because the full text is licensed.
  These are counted separately so title-only coverage is never presented
  as full-text coverage.
- **Splits / sub-requirements** — extra records created by splitting one
  official requirement into several separately testable checks. Splits
  increase raw rows without increasing framework coverage, which is why
  they are reported on their own line.
- **Sampati theme** — records grouped under a Sampati-defined theme rather
  than an official framework item. Theme records are organisational aids,
  not framework requirements.
- **Obligation-level** — controls written at the level of a legal
  obligation (one duty from an Act, rule or direction) instead of a
  numbered checklist item. Obligation-level packs cannot be checked
  against a single official numbered list; their README states the
  denominator in words (which sections, annexures or articles are
  covered) instead.

## Rules that apply to every pack

1. Raw rows, unique dedup controls and the framework denominator are
   three different numbers. Marketing, dashboards and reports must say
   which one they are quoting.
2. A repeated requirement counts once in unique dedup controls, however
   many levels or contexts repeat it. The repetitions stay as separate
   raw rows only when each instance is assessed separately.
3. Splitting one requirement into several checks never increases claimed
   framework coverage.
4. Proposed, draft or not-yet-in-force duties are labelled per control
   (description plus `applicability.yaml`) and are not counted as binding
   in the pack's legal-status line.
5. Applicability is part of the count: a conditional duty (for example
   one that applies only to a class of entity) is not a universal
   control, and posture calculations must not treat it as one.
6. When a pack's counts change, its README counts line, the table below
   and the bundled-packs table in `README.md` change in the same pull
   request.

## Current bundled pack counts

These are the counts each pack README reports. They describe the shipped
records, not a claim that any pack is complete or certified.

| Pack | Raw rows | Unique dedup | Enumerated | Title-only | Splits | Theme | Obligation-level |
|---|---:|---:|---:|---:|---:|---:|---:|
| `cert-in` | 51 | 51 | 0 | 0 | 0 | 0 | 51 |
| `cis-v8` | 153 | 153 | 153 | 0 | 0 | 0 | 0 |
| `dpdp` | 78 | 78 | 0 | 0 | 0 | 0 | 78 |
| `essential-eight` | 304 | 152 | 304 | 0 | 0 | 0 | 0 |
| `gdpr` | 118 | 118 | 0 | 0 | 0 | 0 | 118 |
| `iso27001` | 137 | 137 | 119 | 0 | 18 | 0 | 0 |
| `it-act-spdi` | 39 | 39 | 0 | 0 | 0 | 0 | 39 |
| `nist-csf` | 106 | 106 | 106 | 0 | 0 | 0 | 0 |
| **Total** | **986** | | | | | | |

Notes on the rows that need them:

- `essential-eight`: 304 requirement-instances (ML1 48 + ML2 107 + ML3
  149) covering 152 unique requirement titles. Each level is assessed as
  a package, so the instances stay as separate raw rows.
- `iso27001`: 119 enumerated items (93 Annex A controls + 26 clause
  requirements) plus 18 splits/sub-requirements. ISO/IEC 27001 text is
  licensed; the official standard remains the authoritative text.
- Obligation-level packs (`cert-in`, `dpdp`, `gdpr`, `it-act-spdi`) state
  their denominator in their own README; their raw rows must not be
  quoted as the size of the law.

Pack text is paraphrased and mapped to official sources. These packs
support compliance work; they are not legal advice or certification, and
independent expert review is still strengthening them. See
`GAPS_AND_NEXT_STEPS.md` for what remains open per pack.
