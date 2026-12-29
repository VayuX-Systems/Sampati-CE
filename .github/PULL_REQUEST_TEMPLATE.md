## Base branch

- [ ] This PR targets the `Development` branch (not `main` — `main` is maintainer-only/release; PRs to `main` will be asked to retarget).

## Summary

Describe the change and link any relevant issue (`Fixes #<number>`).

## Contributor License Agreement (CLA) & DCO

- [ ] Every commit includes a valid `Signed-off-by: Name <email>` trailer (`git commit -s`).

> **CLA:** CLA Assistant checks your CLA status automatically — there is no CLA checkbox to tick. First-time contributors will be prompted by the CLA Assistant bot on this PR to sign the [`CONTRIBUTOR_LICENSE_AGREEMENT.md`](https://github.com/VayuX-Systems/Sampati-CE/blob/Development/CONTRIBUTOR_LICENSE_AGREEMENT.md); please follow the bot's prompt to sign.

## Architecture & Quality Checklist

- [ ] **Pack rule changes**: Updated the required metadata fields (e.g., `source_url`, `last_verified`) and incremented the pack version per schema requirements.
- [ ] **No regressions**: All automated tests pass locally (`cargo test`, `npm test`).
- [ ] **Documentation**: Updated relevant developer/user documentation for any new features or configuration changes.
- [ ] **Security & PII**: No hardcoded secrets, credentials, or personal data (PII) introduced.

## Testing Notes

Describe how you tested this change (commands run, manual steps, screenshots if UI).
