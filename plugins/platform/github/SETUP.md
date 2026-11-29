# GitHub plugin — setup

Reads repository settings, organisation membership and audit activity. Never
fetches source-code contents. Uses the standard library only — no extra install.

## Create a fine-grained token

1. GitHub → your organisation → **Settings → Developer settings → Personal access
   tokens → Fine-grained tokens → Generate new token**.
2. Repository access: the org repositories to check (or "All repositories").
3. Permissions (read-only):
   - **Administration** → Read
   - **Members** → Read
   - **Security events / Audit log** → Read (where your plan exposes it)
4. Copy the token — it starts with `github_pat_`.

## Fill the form fields

| Field | What to put |
|---|---|
| Organisation login | The exact org name, e.g. `vayux-systems` |
| Token | The `github_pat_…` value from step 4 |

## What it checks

Branch protection (required reviews, signed commits, force-push), org-member MFA
and 2FA enforcement and dormant admins, and whether the org audit log is enabled
and retaining events.

## Errors

| Message | Fix |
|---|---|
| `missing input 'organisation'` | Organisation field is empty |
| `missing a GitHub token` | No token entered |
| 403 / 401 from the API | Token expired, or lacks a read permission above |
