"""Additional tests for AI assistant, frameworks, health, secret rotation, and finding triage."""

from __future__ import annotations

from httpx import AsyncClient


async def test_health_metrics_and_assistive_ai_endpoints(client: AsyncClient) -> None:
    hz = await client.get("/healthz")
    assert hz.status_code == 200
    assert hz.json()["edition"] == "community"

    rz = await client.get("/readyz")
    assert rz.status_code == 200
    assert rz.json()["database"] == "ok"

    met = await client.get("/metrics")
    assert met.status_code == 200
    assert "sampati_http_requests_total" in met.text

    boot = await client.post(
        "/v1/auth/bootstrap",
        json={
            "org_name": "AI Test Org",
            "entity_name": "AI Test Entity",
            "industry": "FinTech",
            "admin_email": "owner@aitest.in",
            "admin_name": "Owner",
            "admin_password": "StrongOwnerPassword!1",
        },
    )
    assert boot.status_code == 201
    headers = {"Authorization": f"Bearer {boot.json()['access_token']}"}
    user_id = boot.json()["user"]["id"]

    # Frameworks and controls endpoints
    fws = await client.get("/v1/frameworks", headers=headers)
    assert fws.status_code == 200
    assert fws.json()[0]["framework"] == "REF-BASELINE"

    ctrls = await client.get("/v1/controls?framework=REF-BASELINE", headers=headers)
    assert ctrls.status_code == 200
    assert len(ctrls.json()) == 4

    one = await client.get("/v1/controls/REF-001", headers=headers)
    assert one.status_code == 200

    # AI status + PII redaction preview + mapping suggestions
    status = await client.get("/v1/ai/status", headers=headers)
    assert status.status_code == 200
    assert status.json()["assistive_only"] is True

    redact = await client.post(
        "/v1/ai/redact-preview",
        headers=headers,
        json={"text": "Contact security@aitest.in with PAN ABCDE1234F"},
    )
    assert redact.status_code == 200
    assert "ABCDE1234F" not in redact.json()["redacted_text"]

    suggest = await client.post(
        "/v1/ai/suggest-mappings",
        headers=headers,
        json={
            "policy_text": "All user accounts must enable multi-factor authentication MFA.",
            "framework": "REF-BASELINE",
        },
    )
    assert suggest.status_code == 200
    assert suggest.json()["requires_human_confirmation"] is True
    assert suggest.json()["suggestions"][0]["control_id"] == "REF-001"

    # Plugin create -> rotate secret -> delete
    inst = await client.post(
        "/v1/plugins/instances",
        headers=headers,
        json={
            "plugin_id": "ref.mock_platform",
            "display_name": "Rotate Test",
            "config": {"org_slug": "rot", "api_mode": "compliant"},
            "secrets": {"api_token": "tok_old_111111"},
        },
    )
    assert inst.status_code == 201
    inst_id = inst.json()["id"]

    rot = await client.post(
        f"/v1/plugins/instances/{inst_id}/rotate-secret",
        headers=headers,
        json={"field_name": "api_token", "new_value": "tok_new_222222"},
    )
    assert rot.status_code == 200
    assert "tok_new_222222" not in rot.text

    col = await client.post(
        f"/v1/plugins/instances/{inst_id}/collect?mode=sync",
        headers=headers,
    )
    assert col.status_code == 200

    # Finding assignment + recheck + jobs listing
    findings = (await client.get("/v1/findings", headers=headers)).json()
    fid = findings[0]["id"]
    upd = await client.patch(
        f"/v1/findings/{fid}",
        headers=headers,
        json={"owner_user_id": user_id, "triage_note": "Verified by owner"},
    )
    assert upd.status_code == 200
    assert upd.json()["owner_user_id"] == user_id

    rec = await client.post(f"/v1/findings/{fid}/recheck", headers=headers)
    assert rec.status_code == 200

    jobs = await client.get("/v1/jobs", headers=headers)
    assert jobs.status_code == 200
    assert len(jobs.json()) >= 1

    deleted = await client.delete(f"/v1/plugins/instances/{inst_id}", headers=headers)
    assert deleted.status_code == 204
