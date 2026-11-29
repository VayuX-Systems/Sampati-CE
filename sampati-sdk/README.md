# sampati-sdk

Write a plugin for [Sampati](https://vayux.systems/sampati) — the open-source compliance evidence platform for Indian technology companies.

MIT licensed. Use it however you like, including for a closed plugin you never publish. The dashboard it plugs into is AGPL-3.0; the two are separate processes that talk over a documented protocol, so neither license reaches into the other. See [License](#license).

---

## What a plugin is

A plugin is **one executable file and one manifest**. It is not a Python module the dashboard imports, not a class that inherits from a framework, not a service you deploy. The dashboard starts it as a child process, sends one JSON request on stdin, reads one JSON answer on stdout, and waits for it to exit.

That single decision is why anyone can extend Sampati:

- A plugin that crashes, loops or leaks memory is killed at its deadline. It cannot take the dashboard down.
- A plugin runs with a scrubbed environment. It cannot read the dashboard's signing key or database URL.
- A plugin can be Python, Go, or a shell script wrapping an existing scanner. Only the protocol matters.

There are two kinds, and they are kept apart on purpose.

| | **platform plugin** | **compliance plugin** |
|---|---|---|
| Job | fetch data from a platform | declare controls and the rules that verify them |
| Method | `collect` | `evaluate` |
| Holds credentials | yes | never |
| Makes network calls | yes | no |
| Reviewed by | security / integrations | privacy / compliance |
| Examples | AWS, GitHub, Zoho Workspace | DPDP safeguards, ISO 27001, CERT-In |

A platform plugin never decides whether something is a gap. It reports facts. The compliance plugin decides. That separation is what lets a new framework ship without touching a connector, and lets a new connector ship without touching a framework.

## Start here

Requires Python 3.10 or newer. No dependencies.

```bash
pip install sampati-sdk        # or: git clone https://github.com/vayux-systems/sampati-sdk
```

A complete platform plugin:

```python
# main.py
from sampati_sdk import PlatformPlugin, record, day

class Aws(PlatformPlugin):
    key = "aws"
    name = "Amazon Web Services"
    summary = "Storage, database and IAM configuration"
    sources = ["aws.s3", "aws.rds"]

    def collect(self, params):
        return {
            "aws.s3": [
                record("sampati-audit-logs", {
                    "name": "sampati-audit-logs",
                    "encryption": "enabled",
                    "versioning": True,
                    "logging": True,
                    "public_access_block": True,
                    "personal_data": False,
                }, captured_at=day(1)),
            ],
            "aws.rds": [
                record("sampati-pg", {
                    "identifier": "sampati-pg",
                    "storage_encrypted": True,
                    "publicly_accessible": False,
                    "personal_data": True,
                }),
            ],
        }

Aws().main()
```

A manifest beside it tells the dashboard how to run it:

```yaml
# plugin.yaml
key: aws
name: Amazon Web Services
kind: platform
summary: Storage, database and IAM configuration
version: 0.1.0
sources: [aws.s3, aws.rds]
inputs:
  - {name: region, label: Region, default: ap-south-1}
  - {name: access_key_id, label: Access key ID, secret: true}
  - {name: secret_access_key, label: Secret access key, secret: true}
```

Drop both into `plugins/platform/aws/` and the dashboard finds it on the next load. Nothing is registered, wired or restarted. That is the entire integration surface.

To see what a plugin would report without running a collection:

```bash
python main.py --describe
```

## Compliance plugin

Controls are data, so a rule change is a diff a privacy reviewer can read.

```python
# main.py
from sampati_sdk import CompliancePlugin

class Dpdp(CompliancePlugin):
    key = "dpdp-safeguards"
    name = "DPDP safeguards"
    framework = "DPDP Act, 2023"

    def controls(self, params):
        return [{
            "id": "dpdp.safeguards.encryption-at-rest",
            "name": "Encryption at rest is enabled on data stores",
            "objective": "Personal data is stored encrypted.",
            "references": ["DPDP Rules 2025, r. 4(1)"],
            "requires": ["aws.s3", "aws.rds"],
            "rules": [{
                "label": "RDS instances holding personal data",
                "source": "aws.rds",
                "mode": "all",
                "filter": {"field": {"personal_data": {"path": ["data", "personal_data"]}}},
                "assert": {"field": {"storage_encrypted": {"path": ["data", "storage_encrypted"]}}},
            }],
        }]

Dpdp().main()
```

## The protocol in one screen

Request on stdin:

```json
{"protocol": 1, "method": "collect", "params": {"mode": "live"}, "plugin": {"kind": "platform", "key": "aws"}}
```

Response on stdout:

```json
{"ok": true, "result": {"facts": {"aws.s3": []}, "summary": {"records": 0}}}
```

Failure:

```json
{"ok": false, "error": {"kind": "auth", "message": "access key rejected", "detail": "HTTP 403"}}
```

Print progress to stdout before the answer if you like — the dashboard takes the last JSON object that parses cleanly. Log to stderr freely; it is captured and shown on the Plugins page.

Full reference: [docs/protocol.md](docs/protocol.md) · manifest fields: [docs/manifest.md](docs/manifest.md) · guide: [docs/writing-a-plugin.md](docs/writing-a-plugin.md)

## Rules the engine understands

A rule is declarative. The dashboard evaluates it; your plugin never runs code during an evaluation. That is what keeps a framework plugin from being able to do anything at all.

| `mode` | passes when |
|---|---|
| `all` | every record in scope satisfies `assert` |
| `any` | at least one does |
| `none` | none do |
| `count` | the number in scope satisfies `count: {op, value}` |

Operators for `where` and `assert`: `eq` `ne` `lt` `lte` `gt` `gte` `in` `not_in` `any` `all` `none` `exists` `missing` `truthy`. Paths are lists of keys, so `["data", "parameters", "encrypt"]` reads a nested value.

## Three states, not two

This is the most important thing to get right, and the SDK enforces it:

| | meaning |
|---|---|
| **pass** | evidence exists and satisfies every rule |
| **gap** | evidence exists and contradicts a rule — a real finding |
| **unknown** | no usable evidence: never collected, or older than the window |

A control with no evidence is **unknown**, never a gap. Reporting an uncollected check as a compliance failure is the most damaging error a tool like this can make, and it is the one that destroys an auditor's trust fastest. If your plugin returns nothing for a source, the dashboard says the check has not run yet.

## Live mode

`collect` receives `mode`: it is always `live` — the plugin fetches facts from the real platform using credentials supplied as inputs.

```python
def collect(self, params):
    return self.collect_live()
```

`sampati_sdk.mode()` reads the same value from the environment if you prefer not to thread params through. For live calls, `sampati_sdk.fetch()` is a stdlib JSON helper with TLS verification always on, no redirect following, and an 8 MB cap. Most plugins will reach for `requests` or the vendor SDK instead — nothing in the protocol requires either.

## Errors worth naming

`sampati_sdk.PluginFailure` takes a `kind`, and the kind changes what the user sees:

- `auth` — missing or rejected credentials. The Plugins page says "check the credential" rather than "the plugin failed".
- `config` — the plugin cannot work as configured: a bad region, a method it does not implement, a protocol mismatch.
- `runtime` — everything else, including an HTTP failure you did not classify.

`sampati_sdk.require("access_token", "create a secret in Zoho")` raises a `config` failure for you.

## Examples

| | |
|---|---|
| [examples/platform-aws](examples/platform-aws) | storage, database and IAM facts |
| [examples/platform-github](examples/platform-github) | branch protection, org 2FA, dormant members |
| [examples/platform-zoho](examples/platform-zoho) | directory roles, MFA, audit log retention |
| [examples/compliance-dpdp](examples/compliance-dpdp) | controls and rules over all three |

Each runs standalone: `python examples/platform-aws/main.py --describe`.

## Testing a plugin

The protocol is three method calls, so there is not much to mock:

```python
import json, subprocess

def call(method, params=None):
    request = json.dumps({"protocol": 1, "method": method, "params": params or {}})
    done = subprocess.run(["python", "main.py"], input=request,
                          capture_output=True, text=True)
    return json.loads(done.stdout)

def test_describe_declares_sources():
    result = call("describe")["result"]
    assert "aws.s3" in result["sources"]

def test_every_record_has_a_timestamp():
    facts = call("collect", {"mode": "live"})["result"]["facts"]
    for rows in facts.values():
        for row in rows:
            assert row["captured_at"]
```

Run it against a real dashboard with `sampati plugin test ./plugins/platform/aws`.

## Every plugin ships with a `SETUP.md`

A plugin is not complete until someone can use it, so each plugin directory
contains a `SETUP.md` next to `plugin.yaml`. It explains, in the plugin's own
words:

- what the plugin collects and what it never touches,
- any one-time runtime dependency (`pip install boto3`, etc.),
- step-by-step how to obtain each declared input (the IAM user, the token, the
  OAuth client + refresh token…),
- what the platform checks once connected,
- a small table mapping the specific error the dashboard shows to its fix.

Compliance plugins include one too — it says "no credentials" and what the two
settings mean. The dashboard reads it when it renders the Plugins page, so the
"how do I get these values" answer lives with the plugin, not in central docs.

## Adding a platform that is not here

The dashboard has AWS, GitHub and Zoho Workspace. Adding Azure, Okta or a favourite Indian SaaS is a directory with two files, and it is a good first contribution: pick a platform you already use, model four or five facts an auditor would ask about, and let the existing DPDP plugin try to verify them. If a control cannot be evaluated because the data model is missing something, that is a useful bug report rather than a reason to give up.

Platform facts should be things the platform *states*, not your interpretation of them. Put interpretation in a compliance plugin, where a reviewer can argue about it.

## License

MIT — see [LICENSE](LICENSE).

Two licenses, deliberately. The SDK is MIT so that a consultancy or a product company can write a plugin for their own internal systems and keep it private; nothing in an MIT licence can pull their code into copyleft. The dashboard is AGPL-3.0 so that nobody can host a closed derivative of Sampati as their own SaaS. The process boundary keeps the two clean: plugins are separate programs, not linked works.

If you contribute to this SDK, you license your contribution under MIT. If you contribute a plugin to the Sampati project's own plugin directory, that plugin's licence is stated in its manifest.

## Status

Protocol v1. The dashboard is a v0.1 prototype and the protocol will stay compatible: new optional fields are fine, changing meanings is not. Additions are versioned by the `protocol` field, and a plugin that needs something newer should exit with a `config` error rather than return partial results.

Built by [VayuX Systems LLP](https://vayux.systems) · Vadodara, Gujarat.
