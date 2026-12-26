## Summary

Describe the change and link any relevant issue (`Fixes #<number>`).

## Contributor License Agreement (CLA) & DCO

- [ ] Every commit includes a valid `Signed-off-by: Name <email>` trailer (`git commit -s`).
- [ ] I have read and agree to [`CONTRIBUTOR_LICENSE_AGREEMENT.md`](CONTRIBUTOR_LICENSE_AGREEMENT.md) (one-way grant to VayuX Systems LLP; contributors receive no licensing or ownership rights).

## Architecture & Quality Checklist

- [ ] Keeps core engine (`backend/`) and dashboard (`frontend/`) free of hard-coded platforms or laws.
- [ ] Keeps Enterprise-only (`PCL`) code out of `sampati-ce` (`AGPL-3.0`) per [`docs/adr/0006-community-vs-enterprise-scope.md`](docs/adr/0006-community-vs-enterprise-scope.md).
- [ ] Preserves deterministic evaluator invariants (missing, stale, `partial`, or `error` evidence -> `unknown`, never `pass`).
- [ ] Local gates pass: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, AI evals, and `npm run lint && npm run typecheck && npm run build`.
- [ ] Regenerated `docs/openapi.json` and `frontend/src/lib/openapi.generated.d.ts` if API DTOs changed.
