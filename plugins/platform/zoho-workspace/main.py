# SPDX-License-Identifier: AGPL-3.0
"""Zoho Workspace (Zoho Directory) platform plugin.

Directory accounts, role assignments, MFA state and audit logs.  Mail, Drive
and CRM are never touched — a compliance tool that reads your mail is a
different product.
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
    PlatformPlugin,
    PluginFailure,
    day,
    fetch,
    input_value,
    record,
    require,
)

SOURCES = ["zoho.user", "zoho.role", "zoho.audit_log"]

API = "https://www.zohoapis.com"


def live_facts(params: dict):
    # Credentials arrive as environment variables the dashboard sets
    # (SAMPATI_ZOHO_WORKSPACE_*), never through the JSON params.
    org = input_value("organisation", default=params.get("organisation"))
    client_id = input_value("client_id", default=params.get("client_id"))
    client_secret = input_value("client_secret", default=params.get("client_secret"))
    refresh_token = input_value("refresh_token", default=params.get("refresh_token"))
    if not org:
        raise PluginFailure("missing input 'organisation'", ERROR_CONFIG,
                            "set the Organisation / domain name on the Plugins page")
    if not client_id or not client_secret:
        raise PluginFailure("missing OAuth credentials", ERROR_CONFIG,
                            "create a client in the Zoho Developer Console and set its ID and secret")
    if not refresh_token:
        raise PluginFailure("missing refresh token", ERROR_CONFIG,
                            "obtain one during onboarding with scope ZohoDirectory.read")

    access = _access_token(client_id, client_secret, refresh_token)
    if not access:
        raise PluginFailure("could not refresh access token", ERROR_AUTH,
                            "check client_id, client_secret and refresh_token")

    headers = {"Authorization": f"Zoho-oauthtoken {access}", "Accept": "application/json"}

    facts = {key: [] for key in SOURCES}

    # Users are paged; the plugin stops after 10 pages (1000 users) which is
    # generous for the prototype's pilot scope.
    for page in range(1, 11):
        resp = fetch(f"{API}/directory/v1/users", headers=headers,
                     params={"domain": org, "page": page, "per_page": 100})
        users = resp.get("users", [])
        if not users:
            break
        for user in users:
            zuid = user.get("zuid", "")
            facts["zoho.user"].append(record(zuid, {
                "zuid": zuid,
                "email": user.get("email"),
                "name": user.get("name"),
                "role": user.get("role"),
                "mfa_enabled": bool(user.get("mfa_enabled")),
                "status": user.get("status"),
                "department": user.get("department"),
            }, captured_at=user.get("created_time") or day(0)))

    # Roles and their assignments.
    try:
        resp = fetch(f"{API}/directory/v1/roles", headers=headers,
                     params={"domain": org})
        for role in resp.get("roles", []):
            rid = role.get("role_id", role.get("name", ""))
            assigned = role.get("assigned_users_count", 0)
            facts["zoho.role"].append(record(rid, {
                "name": role.get("name"),
                "type": role.get("type"),
                "privileges": role.get("privileges", []),
                "assigned_count": assigned,
            }))
    except PluginFailure:
        pass  # optional scope

    # Audit log configuration, not the log itself — we only need to know it is
    # on and what it retains, so an auditor sees the capability.
    try:
        resp = fetch(f"{API}/directory/v1/auditlogs/settings", headers=headers,
                     params={"domain": org})
        audit = {
            "name": "Organisation audit log",
            "enabled": resp.get("enabled", True),
            "retention_days": resp.get("retention_days"),
            "login": resp.get("login", False),
            "admin_action": resp.get("admin_action", False),
            "data_export": resp.get("data_export", False),
        }
    except PluginFailure:
        audit = {"name": "Organisation audit log", "enabled": False}
    facts["zoho.audit_log"] = [record("org-audit-log", audit)]

    return facts


def _access_token(client_id: str, client_secret: str, refresh_token: str) -> str | None:
    """Exchange a refresh token for an access token.

    Zoho's token endpoint is stable and documented.  This uses stdlib so the
    plugin has no dependency.
    """
    import urllib.parse
    import urllib.request
    import json

    data = urllib.parse.urlencode({
        "client_id": client_id,
        "client_secret": client_secret,
        "refresh_token": refresh_token,
        "grant_type": "refresh_token",
    }).encode()

    try:
        req = urllib.request.Request(
            "https://accounts.zoho.com/oauth/v2/token",
            data=data,
            headers={"Content-Type": "application/x-www-form-urlencoded"},
            method="POST",
        )
        with urllib.request.urlopen(req, timeout=10) as response:
            payload = json.loads(response.read().decode("utf-8"))
            return payload.get("access_token")
    except Exception:  # noqa: BLE001
        return None


class ZohoWorkspace(PlatformPlugin):
    key = "zoho-workspace"
    name = "Zoho Workspace"
    summary = "Directory accounts, role assignments, MFA state and audit logs"
    version = "0.1.0"
    homepage = "https://github.com/vayux-systems/sampati-plugins-zoho"
    sources = SOURCES
    inputs_spec = [
        {"name": "organisation", "label": "Organisation / domain name", "secret": False},
        {"name": "client_id", "label": "OAuth client ID", "secret": True},
        {"name": "client_secret", "label": "OAuth client secret", "secret": True},
        {"name": "refresh_token", "label": "Refresh token", "secret": True},
    ]

    def collect(self, params):
        return live_facts(params)


if __name__ == "__main__":
    raise SystemExit(ZohoWorkspace().main())