"""Tests for plugin lifecycle: reconcile/prune removed compliance plugins & secret cleanup."""

from __future__ import annotations

from httpx import AsyncClient
from sampati_ref_compliance.plugin import create_plugin as create_ref_compliance
from sqlalchemy import func, select

from sampati_ce.core.plugin_loader import PluginRegistry, reconcile_compliance_plugins
from sampati_ce.db.models import Control, EncryptedSecret, FrameworkChunk
from sampati_ce.db.session import get_session_factory


async def test_reconcile_prunes_removed_compliance_plugin_controls_and_corpus(
    db_ready: str, test_registry: PluginRegistry
) -> None:
    factory = get_session_factory()
    async with factory() as session:
        before_controls = (await session.execute(select(func.count(Control.id)))).scalar_one()
        before_chunks = (await session.execute(select(func.count(FrameworkChunk.id)))).scalar_one()
    assert before_controls == 4
    assert before_chunks > 0

    # Simulate uninstalling the compliance plugin package
    empty_registry = PluginRegistry()
    async with factory() as session, session.begin():
        summary = await reconcile_compliance_plugins(session, empty_registry, prune_removed=True)
    assert summary["synced_controls"] == 0
    assert summary["pruned_controls"] == 4
    assert summary["pruned_chunks"] == before_chunks

    async with factory() as session:
        assert (await session.execute(select(func.count(Control.id)))).scalar_one() == 0
        assert (await session.execute(select(func.count(FrameworkChunk.id)))).scalar_one() == 0

    # Re-installing restores controls and corpus idempotently
    reinstalled = PluginRegistry()
    reinstalled.register_compliance(create_ref_compliance())
    async with factory() as session, session.begin():
        summary2 = await reconcile_compliance_plugins(session, reinstalled, prune_removed=True)
    assert summary2["synced_controls"] == 4
    assert summary2["pruned_controls"] == 0


async def test_delete_plugin_instance_removes_owned_secrets_and_sync_endpoint_rbac(
    client: AsyncClient,
) -> None:
    boot = await client.post(
        "/v1/auth/bootstrap",
        json={
            "org_name": "Lifecycle Org",
            "entity_name": "Main",
            "industry": "SaaS",
            "admin_email": "lc@hard.in",
            "admin_name": "LC Admin",
            "admin_password": "LcAdminPassword!2026",
        },
    )
    admin_headers = {"Authorization": f"Bearer {boot.json()['access_token']}"}

    # Viewer cannot call /v1/plugins/sync
    await client.post(
        "/v1/users",
        headers=admin_headers,
        json={
            "email": "v@hard.in",
            "full_name": "Viewer",
            "password": "ViewerPassword!2026",
            "role": "viewer",
        },
    )
    v_login = await client.post(
        "/v1/auth/login",
        json={"email": "v@hard.in", "password": "ViewerPassword!2026"},
    )
    v_headers = {"Authorization": f"Bearer {v_login.json()['access_token']}"}
    assert (await client.post("/v1/plugins/sync", headers=v_headers)).status_code == 403

    # Connect -> collect (creates evidence referencing instance_id) -> delete instance
    inst = await client.post(
        "/v1/plugins/instances",
        headers=admin_headers,
        json={
            "plugin_id": "ref.mock_platform",
            "display_name": "Temp Platform",
            "config": {"org_slug": "lc", "api_mode": "mixed"},
            "secrets": {"api_token": "tok_cleanup_check_999"},
        },
    )
    assert inst.status_code == 201
    inst_id = inst.json()["id"]

    col = await client.post(
        f"/v1/plugins/instances/{inst_id}/collect?mode=sync", headers=admin_headers
    )
    assert col.status_code == 200

    factory = get_session_factory()
    async with factory() as session:
        assert (await session.execute(select(func.count(EncryptedSecret.id)))).scalar_one() == 1

    # Deleting instance removes EncryptedSecret while keeping immutable evidence intact
    assert (
        await client.delete(f"/v1/plugins/instances/{inst_id}", headers=admin_headers)
    ).status_code == 204
    async with factory() as session:
        assert (await session.execute(select(func.count(EncryptedSecret.id)))).scalar_one() == 0

    ev = await client.get("/v1/evidence", headers=admin_headers)
    assert ev.status_code == 200
    assert len(ev.json()) == 5
    assert ev.json()[0]["plugin_instance_id"] == inst_id
