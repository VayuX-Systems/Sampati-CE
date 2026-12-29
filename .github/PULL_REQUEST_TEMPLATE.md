## Base branch

- [ ] This PR targets the `Development` branch (not `main` — `main` is maintainer-only/release; PRs to `main` will be asked to retarget).

## Summary

Describe the change and link any relevant issue (`Fixes #<number>`).

## Contributor License Agreement (CLA) & DCO Sign-Off

> **CLA:** CLA Assistant checks your CLA status automatically — there is no CLA checkbox to tick. First-time contributors will be prompted by the CLA Assistant bot on this PR to sign the [`CONTRIBUTOR_LICENSE_AGREEMENT.md`](https://github.com/VayuX-Systems/Sampati-CE/blob/Development/CONTRIBUTOR_LICENSE_AGREEMENT.md); please follow the bot's prompt to sign.

- [ ] Every commit includes a valid `Signed-off-by: Name <email>` trailer (`git commit -s`).

## Checklist

- [ ] Tests pass locally (`cargo test`, `cargo clippy -- -D warnings`, `cargo fmt --check`).
- [ ] For dashboard changes: `npm run build` and `npm run lint` pass in `dashboard/`.
- [ ] No secrets, credentials, or personal data are included in this change.
- [ ] Documentation updated where behaviour or setup changed.
- [ ] Pack manifests / rule data validated if changed (pack contract in `docs/ARCHITECTURE.md`).

## Compliance note (if applicable)

If this PR changes pack/rule content, cite the regulatory source for the change (act, section, clause) in the summary above.
