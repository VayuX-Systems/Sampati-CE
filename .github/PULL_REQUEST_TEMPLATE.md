## Base branch

- [ ] This PR targets the `Development` branch (not `main` — `main` is maintainer-only/release; PRs to `main` will be asked to retarget).

## Summary

Describe the change and link any relevant issue (`Fixes #<number>`).

## Contributor License Agreement (CLA) & DCO

- [ ] Every commit includes a valid `Signed-off-by: Name <email>` trailer (`git commit -s`).
> **CLA:** CLA Assistant checks your CLA status automatically — there is no CLA checkbox to tick. First-time contributors will be prompted by the CLA Assistant bot on this PR to sign the [`CONTRIBUTOR_LICENSE_AGREEMENT.md`](https://github.com/VayuX-Systems/Sampati-CE/blob/Development/CONTRIBUTOR_LICENSE_AGREEMENT.md); please follow the bot's prompt to sign.

## Architecture & Quality Checklist

- [ ] Keeps core engine (`backend/`) and dashboard (`frontend/`) free of hard-coded platforms or laws.
- [ ] Keeps Enterprise-only (`PCL`) code out of `sampati-ce` (`AGPL-3.0-or-later`) per [`docs/adr/0006-community-vs-enterprise-scope.md`](https://github.com/VayuX-Systems/Sampati-CE/blob/Development/docs/adr/0006-community-vs-enterprise-scope.md).
- [ ] Preserves deterministic evaluator invariants (missing, stale, `partial`, or `error` evidence -> `unknown`, never `pass`).
- [ ] Local gates pass: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, AI evals, and `npm run lint && npm run typecheck && npm run build`.
- [ ] Regenerated `docs/openapi.json` and `frontend/src/lib/openapi.generated.d.ts` if API DTOs changed.
