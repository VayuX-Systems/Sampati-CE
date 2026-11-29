# Zoho Workspace plugin — setup

Reads Directory accounts, role assignments, MFA state and audit logs. Never
reads Mail, Drive or CRM data. Uses the standard library only — no extra install.

This plugin uses OAuth, so onboarding takes a few more steps than the others.

## Create the OAuth client

1. **Zoho Developer Console** → *Create a new Client* → add API scope
   **Zoho Directory** with `ZohoDirectory.read`.
2. Set a **Callback URL** (a dummy value is fine, e.g.
   `https://sampati.invalid/callback` — the plugin exchanges a refresh token, it
   does not do a browser redirect).

## Authorize the app as a Directory admin

`zoho.com` → **Directory → Settings → Connected apps → Authorize** for that
client. This one-time approval is what produces the refresh token.

## Get the four values

| Field | Where it comes from |
|---|---|
| Organisation / domain name | Your Zoho domain, e.g. `vayux.systems` |
| Client ID | Zoho Developer Console → your client → "View Credentials" |
| Client secret | Same page (shown once) |
| Refresh token | From the authorization step above (a `refresh_token` field);
  paste the long value in. The plugin uses it to mint short access tokens. |

## What it checks

Directory accounts and their MFA status, role assignments (super-admins and
dormant admins), and whether the org audit log is enabled and its retention
window.

If you cannot complete Zoho onboarding yet, leave this plugin disabled — its
controls will simply show as **unknown** (not collected), never a false gap.

## Errors

| Message | Fix |
|---|---|
| Zoho 401 / token error | Refresh token expired, or the app was not authorized in Directory |
| `missing input 'organisation'` | Domain field is empty |
