"""End-to-end API vertical slice: bootstrap -> plugin -> collect -> findings -> manual -> export."""

from __future__ import annotations

from httpx import AsyncClient


async def test_full_community_edition_vertical_slice(client: AsyncClient) -> None:
    # 1. Status is unbootstrapped
    st = await client.get("/v1/auth/status")
    assert st.status_code == 200
    assert st.json()["bootstrapped"] is False

    # 2. One-time bootstrap creates org, entity, and admin user
    boot = await client.post(
        "/v1/auth/bootstrap",
        json={
            "org_name": "Acme India Pvt Ltd",
            "entity_name": "Acme HQ",
            "industry": "SaaS",
            "admin_email": "admin@acme.in",
            "admin_name": "Asha Admin",
            "admin_password": "StrongAdminPassword!1",
        },
    )
    assert boot.status_code == 201, boot.text
    admin_token = boot.json()["access_token"]
    headers = {"Authorization": f"Bearer {admin_token}"}

    # Double bootstrap rejected
    boot_dup = await client.post(
        "/v1/auth/bootstrap",
        json={
            "org_name": "Other Org",
            "entity_name": "Other Entity",
            "industry": "SaaS",
            "admin_email": "other@acme.in",
            "admin_name": "Other",
            "admin_password": "StrongAdminPassword!2",
        },
    )
    assert boot_dup.status_code == 409

    # 3. Create viewer user and verify RBAC blocks admin-only writes
    viewer_resp = await client.post(
        "/v1/users",
        headers=headers,
        json={
            "email": "viewer@acme.in",
            "full_name": "Vijay Viewer",
            "password": "ViewerPassword!1",
            "role": "viewer",
        },
    )
    assert viewer_resp.status_code == 201
    viewer_login = await client.post(
        "/v1/auth/login",
        json={"email": "viewer@acme.in", "password": "ViewerPassword!1"},
    )
    viewer_headers = {"Authorization": f"Bearer {viewer_login.json()['access_token']}"}
    forbidden = await client.post(
        "/v1/plugins/instances",
        headers=viewer_headers,
        json={
            "plugin_id": "ref.mock_platform",
            "display_name": "Denied",
            "config": {"org_slug": "acme-in", "api_mode": "mixed"},
            "secrets": {"api_token": "tok_123456"},
        },
    )
    assert forbidden.status_code == 403

    # 4. Catalog exposes reference plugins via manifest metadata
    catalog = await client.get("/v1/plugins/catalog", headers=headers)
    assert catalog.status_code == 200
    plugin_ids = {p["id"] for p in catalog.json()["plugins"]}
    assert "ref.mock_platform" in plugin_ids
    assert "ref.baseline" in plugin_ids

    # 5. Connect reference platform plugin — secret stored separately, never returned
    secret_val = "tok_super_secret_do_not_expose_999"  # noqa: S105
    inst = await client.post(
        "/v1/plugins/instances",
        headers=headers,
        json={
            "plugin_id": "ref.mock_platform",
            "display_name": "Acme Fixture Source",
            "config": {
                "org_slug": "acme-in",
                "api_mode": "mixed",
                "simulate_audit_retention_days": 180,
            },
            "secrets": {"api_token": secret_val},
        },
    )
    assert inst.status_code == 201, inst.text
    inst_data = inst.json()
    assert secret_val not in inst.text
    assert inst_data["configured_secret_fields"] == ["api_token"]
    inst_id = inst_data["id"]

    # 6. Health check
    health = await client.post(f"/v1/plugins/instances/{inst_id}/test", headers=headers)
    assert health.status_code == 200
    assert health.json()["ok"] is True

    # 7. Trigger collection + deterministic evaluation (sync mode for test)
    col = await client.post(
        f"/v1/plugins/instances/{inst_id}/collect?mode=sync",
        headers=headers,
    )
    assert col.status_code == 200, col.text
    assert col.json()["status"] == "succeeded"
    assert col.json()["summary"]["collection"]["records_collected"] == 5

    # 8. Evidence never contains secret literal
    ev = await client.get("/v1/evidence", headers=headers)
    assert ev.status_code == 200
    assert len(ev.json()) == 5
    assert secret_val not in ev.text

    # 9. Verify findings reflect mixed fixture (pass, fail, unknown for manual REF-004)
    findings = await client.get("/v1/findings", headers=headers)
    assert findings.status_code == 200
    rows = findings.json()
    statuses = {(r["control_id"], r["resource_id"]): r["status"] for r in rows}
    assert statuses[("REF-001", "acme-in:user-admin-01")] == "pass"
    assert statuses[("REF-001", "acme-in:user-ops-02")] == "fail"
    assert statuses[("REF-002", "acme-in:bucket-primary-docs")] == "pass"
    assert statuses[("REF-002", "acme-in:bucket-legacy-exports")] == "fail"
    assert statuses[("REF-003", "acme-in:audit-stream-main")] == "pass"
    assert statuses[("REF-004", "entity")] == "unknown"

    # 10. Upload manual evidence for REF-004 -> turns PASS deterministically
    man = await client.post(
        "/v1/evidence/manual",
        headers=headers,
        json={
            "control_id": "REF-004",
            "title": "Approved Incident Response Policy v1",
            "document_ref": "docs/policies/irp-v1.pdf",
            "file_type": "pdf",
            "summary": "Reviewed and approved by management.",
        },
    )
    assert man.status_code == 201, man.text
    ref004 = await client.get("/v1/findings?search=REF-004", headers=headers)
    assert ref004.json()[0]["status"] == "pass"

    # 11. Partial failure mode turns REF-002 unknown (NEVER pass by default!)
    await client.patch(
        f"/v1/plugins/instances/{inst_id}",
        headers=headers,
        json={
            "config": {
                "org_slug": "acme-in",
                "api_mode": "partial_failure",
                "simulate_audit_retention_days": 180,
            }
        },
    )
    col_partial = await client.post(
        f"/v1/plugins/instances/{inst_id}/collect?mode=sync",
        headers=headers,
    )
    assert col_partial.status_code == 200
    assert col_partial.json()["status"] == "partial"
    ref002_after = await client.get("/v1/findings?search=REF-002", headers=headers)
    assert all(r["status"] == "unknown" for r in ref002_after.json())

    # 12. Finding detail includes evidence trail, citations, history, and AI explainer works
    target_finding_id = ref002_after.json()[0]["id"]
    detail = await client.get(f"/v1/findings/{target_finding_id}", headers=headers)
    assert detail.status_code == 200
    assert len(detail.json()["history"]) >= 2
    assert len(detail.json()["evidence"]) >= 1
    assert len(detail.json()["citations"]) >= 1

    explain = await client.post(f"/v1/ai/explain-finding/{target_finding_id}", headers=headers)
    assert explain.status_code == 200
    assert explain.json()["assistive_only"] is True
    assert explain.json()["citations"]

    # 13. Export JSON and CSV with checksum header
    exp_json = await client.post("/v1/exports", headers=headers, json={"format": "json"})
    assert exp_json.status_code == 201
    dl_json = await client.get(f"/v1/exports/{exp_json.json()['id']}/download", headers=headers)
    assert dl_json.status_code == 200
    assert dl_json.headers["x-sampati-checksum-sha256"] == exp_json.json()["checksum"]
    assert "evidence_ids" in dl_json.text

    exp_csv = await client.post("/v1/exports", headers=headers, json={"format": "csv"})
    assert exp_csv.status_code == 201
    dl_csv = await client.get(f"/v1/exports/{exp_csv.json()['id']}/download", headers=headers)
    assert dl_csv.status_code == 200
    assert "finding_id" in dl_csv.text

    # 14. Overview and append-only audit log
    ov = await client.get("/v1/overview", headers=headers)
    assert ov.status_code == 200
    assert ov.json()["total_controls"] == 4
    assert ov.json()["edition"] == "community"

    audit = await client.get("/v1/audit-events", headers=headers)
    assert audit.status_code == 200
    actions = {a["action"] for a in audit.json()}
    assert "instance.bootstrapped" in actions
    assert "plugin.instance.created" in actions
    assert "plugin.collect.completed" in actions
    assert "export.created" in actions

    # 15. Security headers present
    assert ov.headers["x-content-type-options"] == "nosniff"
    assert ov.headers["x-frame-options"] == "DENY"
