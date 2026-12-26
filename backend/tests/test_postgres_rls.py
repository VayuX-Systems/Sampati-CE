"""Real PostgreSQL FORCE RLS and immutable trigger verification tests.

Executed automatically in CI against postgres:16 service container whenever
TEST_DATABASE_URL points at a PostgreSQL instance.
"""

from __future__ import annotations

import os

import pytest
from sqlalchemy import text
from sqlalchemy.ext.asyncio import create_async_engine

PG_URL = os.getenv("TEST_DATABASE_URL", "")


@pytest.mark.skipif(not PG_URL.startswith("postgresql"), reason="Requires PostgreSQL instance")
async def test_postgres_rls_and_immutability_triggers() -> None:
    engine = create_async_engine(PG_URL)
    async with engine.begin() as conn:
        await conn.execute(text("SELECT set_config('app.current_org_id', 'org-alpha', true)"))
        await conn.execute(
            text(
                "INSERT INTO organizations (id, name, slug, plan, edition) "
                "VALUES ('org-alpha', 'Alpha', 'alpha-rls', 'community', 'ce') "
                "ON CONFLICT (id) DO NOTHING"
            )
        )
        await conn.execute(
            text(
                "INSERT INTO entities (id, org_id, name, slug, industry, country) "
                "VALUES ('ent-alpha', 'org-alpha', 'Alpha Ent', 'alpha-ent', 'Tech', 'IN') "
                "ON CONFLICT (id) DO NOTHING"
            )
        )
        await conn.execute(
            text(
                "INSERT INTO audit_events "
                "(id, org_id, entity_id, actor, action, target, metadata_json, at) "
                "VALUES ('aud-rls-1', 'org-alpha', 'ent-alpha', 'tester', 'test.event', "
                "'x', '{}'::jsonb, NOW()) "
                "ON CONFLICT (id) DO NOTHING"
            )
        )

    # Verify Org Beta cannot read Org Alpha's audit events even without WHERE clause
    async with engine.begin() as conn:
        await conn.execute(text("SELECT set_config('app.current_org_id', 'org-beta', true)"))
        rows = (await conn.execute(text("SELECT id FROM audit_events"))).fetchall()
        assert rows == []

    # Verify UPDATE on audit_events is blocked by immutability trigger
    with pytest.raises(Exception, match="immutable|append-only"):
        async with engine.begin() as conn:
            await conn.execute(text("SELECT set_config('app.current_org_id', 'org-alpha', true)"))
            await conn.execute(
                text("UPDATE audit_events SET action = 'tampered' WHERE id = 'aud-rls-1'")
            )

    await engine.dispose()
