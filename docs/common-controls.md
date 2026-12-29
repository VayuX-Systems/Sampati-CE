# Common-control library

Status: library and dedup-aware counts landed
(`core::common_controls`, issue #61) — 28 common controls mapped across
the eight pre-installed CE packs. Dashboard/report surfaces showing
unique-versus-mapping counts are the remaining wiring.

## Why

Most controls repeat across frameworks (MFA, encryption, logging,
backups, access reviews). One common control with a stable ID
(`CC-01` …), evidence types and a test rule, mapped to DPDP, CERT-In,
ISO 27001, NIST CSF, CIS Controls, GDPR, Essential Eight and IT SPDI
clauses, means one piece of evidence satisfies many frameworks.

## Honest counts

Reports must distinguish **unique controls** from **framework
mappings**: 28 unique controls carrying well over a hundred mappings is
not "100+ controls". `counts()` returns both, plus mappings per
framework, and the tests verify they reconcile.

## Mapping confidence and review status

Every mapping carries a confidence (`high` / `medium` / `low`) for how
direct the clause correspondence is. **Independent expert review of
these mappings is still pending**; until then treat them as a scoping
starting point, not legal advice or an audit opinion.

## Mapping review checklist

- [ ] Clause citation checked against the official source text
- [ ] Confidence re-assessed by a reviewer who did not write the mapping
- [ ] Evidence type is something a plugin or manual upload can produce
- [ ] Test rule uses only fields the evidence actually carries
- [ ] CE/EE boundary respected (no EE-only capability implied)
