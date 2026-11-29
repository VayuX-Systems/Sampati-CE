# AWS plugin — setup

Fetches storage, database, identity and audit-logging configuration from an AWS
account. Read-only: it never reads object contents or customer personal data.

## One-time runtime dependency

This plugin uses `boto3`. Install it wherever the dashboard runs:

```bash
pip install boto3
```

Without it, "Collect live" reports `live mode needs boto3`.

## Create a least-privilege IAM user

1. AWS Console → **IAM → Users → Add user** (e.g. `sampati-readonly`).
2. Attach read-only managed policies covering the services the plugin reads:
   - S3 (read buckets, encryption, versioning, logging, public-access-block)
   - RDS (describe instances — storage encryption)
   - IAM (list users, their MFA and access keys)
   - CloudTrail (describe trails)
   - Config (list rules and compliance)

   `ReadOnlyAccess` scoped to those services is a fine starting point.
3. IAM user → **Security credentials → Create access key** → download the pair.

## Fill the form fields

| Field | What to put |
|---|---|
| Region | The region your resources live in, e.g. `ap-south-1` |
| Access key ID | The `AKIA…` access key from step 3 |
| Secret access key | The matching secret (shown once; stored in the form, never printed) |
| Role to assume | *(optional)* An ARN like `arn:aws:iam::123456789012:role/sampati`
  to collect from a different account. The user then needs `sts:AssumeRole` for
  that role. Leave blank to use the access key directly. |

## What it checks

S3 encryption / versioning / logging, RDS storage encryption, IAM-user MFA and
stale access keys, CloudTrail configuration, and AWS Config rules. A control is
**gap** only when evidence exists and contradicts the rule; missing evidence is
**unknown**, never a false gap.

## Errors

| Message | Fix |
|---|---|
| `live mode needs boto3` | `pip install boto3` |
| `could not assume <role>` | Wrong ARN, or the user lacks `sts:AssumeRole` |
| `AccessDenied` | Add the missing read scope to the IAM policy |
