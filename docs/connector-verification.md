# Official connector verification

What "verified" means, and the review record for the first eight official
connectors.

**55+ verified plugins** — the official plugins maintained in the [Sampati-Plugins](https://github.com/Sampati-Plugins) organisation. Plugins published outside that organisation are unverified until maintainer review. "Verified" means official and maintained by VayuX Systems; it does not mean every plugin has been tested against a live vendor account.

The marketplace badge is narrower than that: it is a per-version review
record in the registry, described below. A plugin can be one of the 50+
verified (official) plugins before its exact version carries that
marketplace review record.

## What verified means

A connector version is shown as verified only when **all** of these hold for
that exact version in the marketplace registry
(`sampati-plugin-sdk/marketplace/registry.json`, fetched by CE at runtime):

- `verification.status` is `verified`;
- `verification.reviewed_by` names a person (a team or role string such as
  "maintainer-team" does not count);
- `verification.reviewed_at` is a valid timestamp; and
- the listing's `latest_verified_version` points at that version.

The product checks all four before showing the badge or installing without
the unreviewed warning — the status word alone is never enough. The badge
names who reviewed which version and when.

A review covers, at the pinned commit:

- **Permissions** — every declared permission is read-only, and the code only
  calls the read endpoints those permissions describe.
- **Evidence types** — the evidence types the code emits match the manifest
  and registry listing.
- **Secret handling** — secrets are declared as `secret` config fields, are
  only sent to the provider's own API (or an admin-configured base URL), and
  are redacted from evidence and error messages.

Verified is a point-in-time review, not a guarantee. The registry is
authenticated with a detached Ed25519 signature when a trusted key is
pinned or embedded (until then it is shown as unsigned and installs ask for
explicit acknowledgement); installs always verify the archive is served
from the claimed source repository and matches the approved pinned commit
and SHA-256 artifact and manifest checksums. See
[Marketplace trust model](marketplace-trust.md). If a version is revoked in the
registry, it cannot be installed, and an already-installed copy of that
version stops collecting (collection and health checks refuse before any
secret is decrypted). Revocations are synced on every successful registry
fetch and kept if a later fetch fails.

## Review record — 31 December 2026

Reviewer: **PragneshKumar S. Singh**. Each connector was reviewed at the
exact commit pinned in the registry (version `0.1.0` for all eight): the
manifest in the connector repository was checked byte-for-byte against the
registry `manifest_sha256`, declared permissions and evidence types were
compared with the code, secret fields and redaction were inspected, and each
connector's own test suite was run (all passing, no third-party runtime
dependencies).

| Connector | Version | Pinned commit | Permissions reviewed | Secret fields |
|---|---|---|---|---|
| `aws.account` (AWS) | 0.1.0 | `242ae4a320c140457f69bf452f4da058d21df7d2` | 15 read-only IAM/S3/CloudTrail/KMS/STS actions | `access_key_id`, `secret_access_key`, `session_token` |
| `github.org` (GitHub) | 0.1.0 | `dba29c159dc386ff0a6622a720d4602c10c96c7e` | 5 read-only org/repo scopes | `api_token` |
| `google.workspace` (Google Workspace) | 0.1.0 | `95ec8f46d4d3281ee31d4c6617d710f55576dfdf` | 3 read-only Admin SDK scopes | `service_account_private_key` |
| `microsoft.m365` (Microsoft 365) | 0.1.0 | `23de0f2e0e0544716b72ed629602fb6cb61735ea` | 6 read-only Graph permissions | `client_secret` |
| `msg91.comms` (MSG91) | 0.1.0 | `6e21ac19cfd24f4b7e6313130b0763f0a522bfe3` | 3 read-only account/template scopes | `auth_key` |
| `razorpay.payments` (Razorpay) | 0.1.0 | `5c6a8ffa416f8bc289f20d752eddf1b5e1c0bb49` | 2 read-only webhook/payment-count scopes | `key_secret` |
| `tally.accounting` (TallyPrime) | 0.1.0 | `10a8b1d16c09a0ac663ce614cb83dbf83c5edae3` | 1 read-only XML gateway scope | `api_token` (optional) |
| `zoho.org` (Zoho) | 0.1.0 | `1c2d7cbb4a0fd90bed51a5b62f52a13399805251` | 4 read-only Zoho CRM scopes | `client_secret`, `refresh_token` |

Findings and limits, stated plainly:

- All declared permissions are read-only. The only `POST` requests are OAuth
  token exchanges (Google, Microsoft, Zoho), AWS SigV4 query-API reads, and
  Tally's XML `Export` read; no connector creates, updates or deletes
  anything in the connected system.
- Evidence types emitted by the code match each manifest and registry
  listing. Secrets are redacted from evidence and errors by the shared SDK
  redaction helpers, and no connector logs its secret values.
- Several connectors accept an admin-configured API base URL (for example a
  GitHub Enterprise Server URL). Secrets go to that configured URL, so only
  point it at endpoints you trust. Tally defaults to
  `http://localhost:9000`, its local XML gateway.
- This was a code and manifest review at the pinned commits plus each
  connector's unit tests. It did not include live collection against real
  AWS/GitHub/Google/Microsoft/Zoho/Tally/Razorpay/MSG91 accounts, and it is
  not a penetration test. A new version needs a new review before it can be
  marked verified.

The registry entries for these versions are marked verified with this
reviewer and date in `sampati-plugin-sdk` (`marketplace/registry.json` and
`marketplace/plugins/<plugin_id>/listing.json`); CE reads that registry, so
the badge appears once the updated registry is published.
