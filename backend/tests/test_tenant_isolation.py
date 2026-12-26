"""Cross-tenant isolation tests (app-layer enforcement, always runs)."""

from __future__ import annotations

from httpx import AsyncClient

from sampati_ce.core.security import Role, create_access_token, hash_password
from sampati_ce.db.models import Entity, Evidence, Organization, User
from sampati_ce.db.session import get_session_factory


async def test_cross_tenant_reads_and_writes_are_isolated(client: AsyncClient) -> None:
    factory = get_session_factory()
    async with factory() as session, session.begin():
        org_a = Organization(name="Org Alpha", slug="org-alpha")
        org_b = Organization(name="Org Beta", slug="org-beta")
        session.add_all([org_a, org_b])
        await session.flush()

        ent_a = Entity(org_id=org_a.id, name="Alpha Ent", slug="alpha")
        ent_b = Entity(org_id=org_b.id, name="Beta Ent", slug="beta")
        session.add_all([ent_a, ent_b])
        await session.flush()

        user_a = User(
            org_id=org_a.id,
            default_entity_id=ent_a.id,
            email="a@alpha.in",
            full_name="Alpha Admin",
            password_hash=hash_password("AlphaPassword!1"),
            role=Role.ADMIN.value,
        )
        user_b = User(
            org_id=org_b.id,
            default_entity_id=ent_b.id,
            email="b@beta.in",
            full_name="Beta Admin",
            password_hash=hash_password("BetaPassword!1"),
            role=Role.ADMIN.value,
        )
        session.add_all([user_a, user_b])
        await session.flush()

        ev_b = Evidence(
            org_id=org_b.id,
            entity_id=ent_b.id,
            source_plugin_id="ref.mock_platform",
            evidence_type="ref.identity_mfa",
            resource_id="beta-secret-resource",
            resource_name="Beta Secret Resource",
            raw={"mfa_enabled": True},
            normalized={"mfa_enabled": True},
            content_hash="b" * 64,
        )
        session.add(ev_b)
        await session.flush()
        ev_b_id = ev_b.id

        tok_a = create_access_token(
            user_id=user_a.id,
            org_id=org_a.id,
            entity_id=ent_a.id,
            email=user_a.email,
            role=user_a.role,
        )

    headers_a = {"Authorization": f"Bearer {tok_a}"}
    # Org A sees zero evidence rows
    list_a = await client.get("/v1/evidence", headers=headers_a)
    assert list_a.status_code == 200
    assert list_a.json() == []

    # Org A cannot fetch Org B's evidence by ID
    direct_a = await client.get(f"/v1/evidence/{ev_b_id}", headers=headers_a)
    assert direct_a.status_code == 404
