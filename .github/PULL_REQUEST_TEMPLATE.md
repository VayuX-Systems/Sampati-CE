## Base branch

- [ ] This PR targets the `Development` branch (not `main` — `main` is maintainer-only/release; PRs to `main` will be asked to retarget).

## Summary

Describe the change and link any relevant issue (`Fixes #<number>`).

## Contributor License Agreement (CLA) & DCO

- [ ] Every commit includes a valid `Signed-off-by: Name <email>` trailer (`git commit -s`).
> **CLA:** CLA Assistant checks your CLA status automatically — there is no CLA checkbox to tick. First-time contributors will be prompted by the CLA Assistant bot on this PR to sign the [`CONTRIBUTOR_LICENSE_AGREEMENT.md`](https://github.com/VayuX-Systems/Sampati-CE/blob/Development/CONTRIBUTOR_LICENSE_AGREEMENT.md); please follow the bot's prompt to sign.

## Architecture & Quality Checklist

- [ ] Keeps core tenant-agnostic and pack-agnostic (no hard-coded tenant, sector, or framework logic in the core engine).
- [ ] Keeps Enterprise (EE) capabilities out of this repository; CE must remain fully functional on its own.
- [ ] Preserves local-first operation and the offline licensing model (no mandatory cloud dependency).
- [ ] Local gates pass, or the exact command and failure are recorded below: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --workspace`, and dashboard `npm run lint`, `npm test`, `npm run build` (if the dashboard changed).
- [ ] Regenerated `docs/DATA_MODEL.md` (and checked `docs/ARCHITECTURE.md` still matches) if schema, modules, or pack structure changed.
