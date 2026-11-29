# DPDP safeguards plugin — setup

Compliance plugin: it holds no credentials and makes no network calls. It only
reads the facts that the platform plugins (AWS, GitHub, Zoho) have already
collected and applies the security-safeguard rules from the Digital Personal
Data Protection Act, 2023.

So there is nothing to connect here. Fill the two settings, make sure at least
one platform plugin is collecting, then run the evaluation.

## Settings

| Field | What to put |
|---|---|
| Organisation slug | A short name for your org, e.g. `vayux` |
| Evidence freshness window | How old evidence may be before it is treated as
  **unknown**. `90` means anything older than 90 days stops counting. |

## What it checks

Encryption at rest, access control, MFA, audit logging, data minimisation and
breach-notification readiness, per the controls declared in `controls.yaml`.

Because it is declarative data, a privacy reviewer can read the rules without
knowing Python. A control with no usable evidence is **unknown**, never a
**gap** — that is the rule that keeps the tool honest.
