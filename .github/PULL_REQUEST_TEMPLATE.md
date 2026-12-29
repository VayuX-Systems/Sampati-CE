## Base branch

- [ ] This PR targets the `Development` branch (not `main` — `main` is maintainer-only/release; PRs to `main` will be asked to retarget).

## Summary

Describe the change and link any relevant issue (`Fixes #<number>`).

## Contributor License Agreement (CLA) & DCO

- [ ] Every commit includes a valid `Signed-off-by: Name <email>` trailer (`git commit -s`).
> **CLA:** CLA Assistant checks your CLA status automatically — there is no CLA checkbox to tick. First-time contributors will be prompted by the CLA Assistant bot on this PR to sign the [`CONTRIBUTOR_LICENSE_AGREEMENT.md`](https://github.com/VayuX-Systems/Sampati-CE/blob/Development/CONTRIBUTOR_LICENSE_AGREEMENT.md); please follow the bot's prompt to sign.

## Architecture & Quality Checklist

- [ ] **No tenant-specific logic in core**: New core code is generic; tenant/customer specifics live in a pack or tenant configuration.
- [ ] **Local-first preserved**: No new mandatory cloud dependency or phone-home; outbound calls are opt-in and documented.
- [ ] **Pack changes**: Source/citation for any new or changed regulatory rule content is given in the Summary, and pack metadata/versioning is updated.
- [ ] **Tests**: `cargo test` (and dashboard `npm run build`/`npm run lint` if UI changed) pass; new behaviour has tests.
- [ ] **Docs**: `CHANGELOG.md` [Unreleased] and any affected docs updated.
