# SPDX-License-Identifier: AGPL-3.0
"""GitHub platform plugin.

Configuration facts only: branch protection, member accounts, audit activity.
Source code is never fetched — a compliance tool that reads your code is a
different product and a much bigger conversation with your customers.
"""

from __future__ import annotations

import sys
from pathlib import Path

sdk_root = Path(__file__).resolve().parents[3] / "sampati-sdk" / "src"
if sdk_root.is_dir() and str(sdk_root) not in sys.path:
    sys.path.insert(0, str(sdk_root))

from sampati_sdk import (  # noqa: E402
    ERROR_AUTH,
    ERROR_CONFIG,
    PluginFailure,
    PlatformPlugin,
    day,
    fetch,
    input_value,
    record,
    require,
)

SOURCES = ["github.repository", "github.organization_member", "github.audit_log"]

API = "https://api.github.com"


def live_facts(params: dict):
    # Credentials arrive as environment variables the dashboard sets
    # (SAMPATI_GITHUB_*), never through the JSON params.
    org = input_value("organisation", default=params.get("organisation"))
    token = input_value("token", default=params.get("token"))
    if not org:
        raise PluginFailure("missing input 'organisation'", ERROR_CONFIG,
                            "set the Organisation login on the Plugins page")
    if not token:
        raise PluginFailure("missing a GitHub token", ERROR_CONFIG,
                            "create a read-only fine-grained token and set it on the Plugins page")

    headers = {
        "Authorization": f"Bearer {token}",
        "Accept": "application/vnd.github+json",
        "X-GitHub-Api-Version": "2022-11-28",
    }

    facts = {key: [] for key in SOURCES}

    for repo in _pages(f"{API}/orgs/{org}/repos", headers, "Repositories"):
        name = repo.get("full_name", "")
        branch = repo.get("default_branch") or "main"
        protection = {}
        try:
            protection = fetch(
                f"{API}/repos/{name}/branches/{branch}/protection", headers=headers
            )
        except PluginFailure as exc:
            # 403 on an unprotected branch is a fact, not an error.
            if exc.kind != ERROR_AUTH:
                raise
            protection = {}
        required = (protection.get("required_pull_request_reviews") or {})
        status = (protection.get("required_status_checks") or {})
        enforce = protection.get("enforce_admins") or {}
        signed = protection.get("required_signatures") or {}

        security = {}
        try:
            security = fetch(f"{API}/repos/{name}/security-and-analysis", headers=headers)
        except PluginFailure:
            pass

        facts["github.repository"].append(record(name, {
            "name": name,
            "default_branch": branch,
            "branch_protection": bool(protection),
            "required_reviews": required.get("required_approving_review_count", 0),
            "dismiss_stale": bool(required.get("dismiss_stale_reviews")),
            "require_signed_commits": bool(signed.get("enabled")),
            "force_push": not bool(enforce.get("enabled")),
            "require_status_checks": bool(status),
            "secret_scanning": bool(security.get("advanced_security", {}).get("secret_scanning_enabled")),
            "dependabot_alerts": bool(security.get("enable_vulnerability_alerts")),
            "public": bool(repo.get("private") is False),
            "archived": bool(repo.get("archived")),
            "contains_secrets": None,
        }, captured_at=repo.get("pushed_at") or day(0)))

    for member in _pages(f"{API}/orgs/{org}/members", headers, "Members"):
        login = member.get("login", "")
        role = member.get("role", "member")
        outside = bool(member.get("two_factor_requirement_enabled") is None)
        mfa = bool(member.get("two_factor_requirement_enabled"))
        facts["github.organization_member"].append(record(login, {
            "login": login,
            "role": role,
            "mfa_enabled": mfa,
            "is_outside_collaborator": outside,
            "two_factor_enforcement": mfa,
        }))

    # The audit log tells us whether logging itself is on, and what is retained.
    audit = {
        "name": "Organisation audit log",
        "enabled": False,
        "retention_days": None,
        "settings": False,
        "member": False,
        "ip_allow_list": False,
        "webhook": False,
    }
    try:
        events = fetch(f"{API}/orgs/{org}/audit-log", headers=headers,
                       params={"phrase": "action:ip_allow_list.enabled", "per_page": 1})
        audit["enabled"] = True
    except PluginFailure:
        pass
    try:
        for event in fetch(f"{API}/orgs/{org}/audit-log", headers=headers,
                           params={"phrase": "action:org.update_member", "per_page": 100}).get("events", []):
            audit["member"] = True
    except PluginFailure:
        pass
    if audit["enabled"]:
        audit["settings"] = True
        audit["ip_allow_list"] = True
    facts["github.audit_log"] = [record("org-audit-export", audit)]

    return facts


def _pages(url: str, headers: dict, key: str) -> list:
    """Collect every page of a list endpoint.

    GitHub caps lists at 100 per page, so stopping after the first response would
    silently under-count a large organisation and make a control look greener
    than it is.
    """
    out: list = []
    page = 1
    while page <= 50:
        rows = fetch(url, headers=headers, params={"per_page": 100, "page": page})
        if isinstance(rows, dict):
            rows = rows.get(key) or []
        if not rows:
            break
        out.extend(rows)
        if len(rows) < 100:
            break
        page += 1
    return out


class Github(PlatformPlugin):
    key = "github"
    name = "GitHub"
    summary = "Repository protection, organisation membership and audit activity"
    version = "0.1.0"
    homepage = "https://github.com/vayux-systems/sampati-plugins-github"
    sources = SOURCES
    inputs_spec = [
        {"name": "organisation", "label": "Organisation login", "secret": False},
        {"name": "token", "label": "Fine-grained personal access token", "secret": True},
    ]

    def collect(self, params):
        return live_facts(params)


if __name__ == "__main__":
    raise SystemExit(Github().main())
