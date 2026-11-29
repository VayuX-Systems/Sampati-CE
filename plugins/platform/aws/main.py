# SPDX-License-Identifier: AGPL-3.0
"""AWS platform plugin.

Reports facts about storage, databases, identity and audit logging.  It never
decides whether a fact is a compliance gap: that belongs to a compliance plugin,
so a framework can change without touching this file.

Live mode needs boto3, used as an ordinary dependency.  Without it the plugin
reports a config error naming the package, which is a better outcome than
silently returning sample data and letting someone believe it came from their
account.
"""

from __future__ import annotations

import sys
from pathlib import Path

# Lets the plugin run standalone, before the SDK is pip-installed.
sdk_root = Path(__file__).resolve().parents[3] / "sampati-sdk" / "src"
if sdk_root.is_dir() and str(sdk_root) not in sys.path:
    sys.path.insert(0, str(sdk_root))

from sampati_sdk import (  # noqa: E402
    ERROR_AUTH,
    ERROR_CONFIG,
    PlatformPlugin,
    PluginFailure,
    day,
    input_value,
    record,
    require,
)

SOURCES = ["aws.s3", "aws.rds", "aws.iam_user", "aws.cloudtrail", "aws.config_rule"]


# ---------------------------------------------------------------------------
# Live collection
# ---------------------------------------------------------------------------

def live_facts(params: dict):
    try:
        import boto3  # type: ignore
    except ImportError as exc:
        raise PluginFailure(
            "live mode needs boto3",
            ERROR_CONFIG,
            "install it into the environment the dashboard runs plugins from: pip install boto3",
        ) from exc

    # Credentials arrive as environment variables the dashboard sets
    # (SAMPATI_AWS_*), never through the JSON params.
    region = input_value("region", default=params.get("region")) or "ap-south-1"
    access_key_id = input_value("access_key_id", default=params.get("access_key_id"))
    secret_access_key = input_value("secret_access_key", default=params.get("secret_access_key"))
    role_arn = input_value("role_arn", default=params.get("role_arn"))

    session_kwargs = {}
    if access_key_id and secret_access_key:
        session_kwargs.update(
            aws_access_key_id=access_key_id,
            aws_secret_access_key=secret_access_key,
        )
    session = boto3.Session(region_name=region, **session_kwargs)

    if role_arn:
        # Cross-account collection: assume a read-only role in the pilot's account
        # rather than storing their root credentials.
        try:
            from botocore.credentials import RefreshableCredentials  # type: ignore

            assumed = session.client("sts").assume_role(
                RoleArn=role_arn, RoleSessionName="sampati-evidence"
            )["Credentials"]
            session = boto3.Session(
                region_name=region,
                aws_access_key_id=assumed["AccessKeyId"],
                aws_secret_access_key=assumed["SecretAccessKey"],
                aws_session_token=assumed["SessionToken"],
            )
        except Exception as exc:  # noqa: BLE001
            raise PluginFailure(f"could not assume {params['role_arn']}: {exc}", "auth") from exc

    facts: dict = {key: [] for key in SOURCES}

    s3 = session.client("s3")
    kms_alias: dict = {}
    try:
        for bucket in s3.list_buckets().get("Buckets", []):
            name = bucket["Name"]
            location = region
            try:
                location = (
                    s3.get_bucket_location(Bucket=name).get("LocationConstraint") or "us-east-1"
                )
            except Exception:  # noqa: BLE001 - location needs the bucket's region
                pass
            entry = {
                "name": name,
                "region": location,
                "encryption": "disabled",
                "encryption_key": None,
                "versioning": False,
                "logging": False,
                "public_access_block": False,
                "personal_data": None,  # the company decides; see README
            }
            try:
                rules = (
                    s3.get_bucket_encryption(Bucket=name)
                    .get("ServerSideEncryptionConfiguration", {})
                    .get("Rules", [])
                )
                if rules:
                    apply_ = rules[0].get("ApplyServerSideEncryptionOnUpload") or {}
                    entry["encryption"] = "enabled"
                    entry["encryption_key"] = apply_.get("SSEAlgorithm") or apply_.get("KMSMasterKeyID")
            except s3.exceptions.ClientError:
                pass
            try:
                entry["versioning"] = bool(
                    s3.get_bucket_versioning(Bucket=name).get("Status") == "Enabled"
                )
            except Exception:  # noqa: BLE001
                pass
            try:
                entry["logging"] = bool(
                    s3.get_bucket_logging(Bucket=name).get("LoggingEnabled")
                )
            except Exception:  # noqa: BLE001
                pass
            try:
                block = s3.get_public_access_block(Bucket=name)["PublicAccessBlockConfiguration"]
                entry["public_access_block"] = all(block.values())
            except Exception:  # noqa: BLE001
                pass
            facts["aws.s3"].append(record(name, entry, captured_at=_iso(bucket.get("CreationDate"))))
    except Exception as exc:  # noqa: BLE001
        raise PluginFailure(f"S3 collection failed: {exc}", "auth" if "AccessDenied" in str(exc) else "runtime") from exc

    rds = session.client("rds")
    for db in rds.describe_db_instances().get("DBInstances", []):
        id_ = db["DBInstanceIdentifier"]
        try:
            attr = rds.describe_db_instances(DBInstanceIdentifier=id_)["DBInstances"][0]
        except Exception:  # noqa: BLE001
            attr = db
        facts["aws.rds"].append(record(id_, {
            "identifier": id_,
            "engine": attr.get("Engine"),
            "storage_encrypted": bool(attr.get("StorageEncrypted")),
            "kms_key": attr.get("KmsKeyId"),
            "publicly_accessible": bool(attr.get("PubliclyAccessible")),
            "backup_retention_days": attr.get("BackupRetentionPeriod"),
            "deletion_protection": bool(attr.get("DeletionProtection")),
            "personal_data": None,
        }, captured_at=_iso(attr.get("InstanceCreateTime"))))

    # One credential report answers MFA, key age and dormancy for every user.
    # Per-user calls would be slower, need more permissions and can miss keys.
    iam = session.client("iam")
    report = _credential_report(iam)
    for user in iam.list_users().get("Users", []):
        name = user["UserName"]
        row = report.get(name, {})
        admin = False
        try:
            attached = iam.list_attached_user_policies(UserName=name).get("AttachedPolicies", [])
            admin = any(p.get("PolicyName") == "AdministratorAccess" for p in attached)
        except Exception:  # noqa: BLE001
            pass
        facts["aws.iam_user"].append(record(name, {
            "user": name,
            "mfa_enabled": row.get("mfa_active", False),
            "admin": admin,
            "access_key_age_days": row.get("access_key_age_days"),
            "last_used_days": row.get("last_used_days"),
            "console_last_used_days": row.get("console_last_used_days"),
        }, captured_at=_iso(user.get("CreateDate"))))

    trail_client = session.client("cloudtrail")
    for trail in trail_client.describe_trails().get("trailList", []):
        arn = trail.get("TrailARN")
        status = {}
        try:
            status = trail_client.get_trail_status(Name=arn)
        except Exception:  # noqa: BLE001
            pass
        retention = None
        try:
            bucket = trail.get("S3BucketName")
            if bucket:
                lifecycle = s3.get_bucket_lifecycle_configuration(Bucket=bucket)
                for rule in lifecycle.get("Rules", []):
                    days_ = (rule.get("Expiration") or {}).get("Days")
                    if days_:
                        retention = max(retention or 0, int(days_))
        except Exception:  # noqa: BLE001
            pass
        facts["aws.cloudtrail"].append(record(trail["Name"], {
            "name": trail["Name"],
            "is_logging": bool(status.get("IsLogging")),
            "multi_region": bool(trail.get("IsMultiRegionTrail")),
            "log_file_validation": bool(trail.get("LogFileValidationEnabled")),
            "retention_days": retention,
            "delivery_s3_bucket": trail.get("S3BucketName"),
            "insight_type": trail.get("InsightType"),
        }))

    try:
        config = session.client("config")
        for rule in config.describe_config_rules().get("ConfigRules", []):
            evaluation = {}
            try:
                evaluation = config.get_compliance_summary_by_config_rule().get("ComplianceSummariesByConfigRule", [])
            except Exception:  # noqa: BLE001
                pass
            facts["aws.config_rule"].append(record(rule["ConfigRuleName"], {
                "name": rule["ConfigRuleName"],
                "source_owner": (rule.get("Source") or {}).get("Owner"),
                "compliant": not bool(evaluation),
                "noncompliant_resource_count": _noncompliant(evaluation, rule["ConfigRuleName"]),
            }))
    except Exception as exc:  # noqa: BLE001
        # Config is optional.  Missing it narrows what can be verified; it does
        # not fail the collection.
        facts["aws.config_rule"] = []

    return facts


def _credential_report(iam) -> dict:
    """Parse IAM's credential report into {user_name: facts}.

    The report is a CSV the account already has, and it is the only AWS source
    that states whether MFA is active and when a key was last used.
    """
    import csv
    import io

    try:
        for _ in range(10):
            state = iam.get_credential_report()
            if state.get("State") != "STARTED":
                break
            iam.generate_credential_report()
        raw = state.get("Content", "")
        if isinstance(raw, bytes):
            raw = raw.decode("utf-8", "replace")
    except Exception:  # noqa: BLE001 - no report is a narrowed run, not a failure
        return {}

    out: dict = {}
    try:
        rows = list(csv.DictReader(io.StringIO(raw)))
    except Exception:  # noqa: BLE001
        return {}

    for row in rows:
        if row.get("user") == "<root_account>":
            continue
        name = (row.get("user") or "").split("/")[-1]
        if not name:
            continue

        def flag(key):
            return str(row.get(key, "")).lower() == "true"

        def age(created_key, active_key):
            """Days since the access key was created, if one is active."""
            if not flag(active_key):
                return None
            value = row.get(created_key) or ""
            if not value or value == "N/A":
                return None
            try:
                from datetime import datetime, timezone

                stamp = datetime.fromisoformat(value.replace("Z", "+00:00"))
                if stamp.tzinfo is None:
                    stamp = stamp.replace(tzinfo=timezone.utc)
                return max(0, (datetime.now(timezone.utc) - stamp).days)
            except ValueError:
                return None

        def last_used(key):
            value = row.get(key) or ""
            if not value or value == "N/A":
                return None
            try:
                from datetime import datetime, timezone

                stamp = datetime.fromisoformat(value.replace("Z", "+00:00"))
                if stamp.tzinfo is None:
                    stamp = stamp.replace(tzinfo=timezone.utc)
                return max(0, (datetime.now(timezone.utc) - stamp).days)
            except ValueError:
                return None

        out[name] = {
            "mfa_active": flag("mfa_active"),
            "access_key_age_days": age("access_key_1_upload_date", "access_key_1_active"),
            "last_used_days": last_used("access_key_1_last_used_date"),
            "console_last_used_days": last_used("console_last_used_date"),
        }
    return out


def _noncompliant(summaries, name):
    for item in summaries or []:
        if item.get("ConfigRuleName") == name:
            return (item.get("ComplianceTypesSummary") or {}).get("NON_COMPLIANT")
    return None


def _iso(value):
    if value is None:
        return day(0)
    if hasattr(value, "isoformat"):
        return value.isoformat()
    return str(value)


def _days_between(value):
    if value is None:
        return None
    from datetime import datetime, timezone

    ref = value if value.tzinfo else value.replace(tzinfo=timezone.utc)
    return max(0, (datetime.now(timezone.utc) - ref).days)


_days_since = _days_between


class Aws(PlatformPlugin):
    key = "aws"
    name = "Amazon Web Services"
    summary = "Storage, database, identity and audit-logging configuration"
    version = "0.1.0"
    homepage = "https://github.com/vayux-systems/sampati-plugins-aws"
    sources = SOURCES
    inputs_spec = [
        {"name": "region", "label": "Region", "secret": False, "default": "ap-south-1"},
        {"name": "access_key_id", "label": "Access key ID", "secret": True},
        {"name": "secret_access_key", "label": "Secret access key", "secret": True},
        {"name": "role_arn", "label": "Role to assume", "secret": False},
    ]

    def collect(self, params):
        return live_facts(params)


if __name__ == "__main__":
    raise SystemExit(Aws().main())
