"""Initial Sampati CE v1 schema with PostgreSQL FORCE RLS and immutable triggers."""

from __future__ import annotations

from collections.abc import Sequence

from alembic import op
from sampati_ce.db import Base

revision: str = "20261219_0001"
down_revision: str | Sequence[str] | None = None
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None

# Tables scoped by both org_id AND entity_id
ENTITY_SCOPED_TABLES = (
    "encrypted_secrets",
    "plugin_instances",
    "evidence",
    "manual_evidence_uploads",
    "findings",
    "finding_history",
    "exports",
    "job_runs",
)

# Tables scoped by org_id (may span entities inside one org)
ORG_SCOPED_TABLES = (
    "entities",
    "users",
    "audit_events",
)


def upgrade() -> None:
    bind = op.get_bind()
    is_pg = bind.dialect.name == "postgresql"

    if is_pg:
        # Optional pgvector extension (ignored gracefully if unavailable in plain Postgres)
        op.execute(
            "DO $$ BEGIN CREATE EXTENSION IF NOT EXISTS vector; "
            "EXCEPTION WHEN OTHERS THEN NULL; END $$"
        )

    Base.metadata.create_all(bind=bind)

    if not is_pg:
        return

    # Append-only immutability trigger for evidence and audit_events
    op.execute(
        """
        CREATE OR REPLACE FUNCTION sampati_reject_mutation()
        RETURNS trigger AS $$
        BEGIN
            RAISE EXCEPTION 'Table % is immutable/append-only: % operations are prohibited',
                TG_TABLE_NAME, TG_OP;
        END;
        $$ LANGUAGE plpgsql
        """
    )

    for tbl in ("evidence", "audit_events"):
        op.execute(f"DROP TRIGGER IF EXISTS trg_{tbl}_immutable ON {tbl}")
        op.execute(
            f"""
            CREATE TRIGGER trg_{tbl}_immutable
            BEFORE UPDATE OR DELETE ON {tbl}
            FOR EACH ROW
            EXECUTE FUNCTION sampati_reject_mutation()
            """
        )

    # PostgreSQL FORCE ROW LEVEL SECURITY for tenant isolation
    op.execute("ALTER TABLE organizations ENABLE ROW LEVEL SECURITY")
    op.execute("ALTER TABLE organizations FORCE ROW LEVEL SECURITY")
    op.execute("DROP POLICY IF EXISTS org_isolation ON organizations")
    op.execute(
        """
        CREATE POLICY org_isolation ON organizations
            USING (id = NULLIF(current_setting('app.current_org_id', true), ''))
            WITH CHECK (id = NULLIF(current_setting('app.current_org_id', true), ''))
        """
    )

    for tbl in ORG_SCOPED_TABLES:
        op.execute(f"ALTER TABLE {tbl} ENABLE ROW LEVEL SECURITY")
        op.execute(f"ALTER TABLE {tbl} FORCE ROW LEVEL SECURITY")
        op.execute(f"DROP POLICY IF EXISTS tenant_org_isolation ON {tbl}")
        op.execute(
            f"""
            CREATE POLICY tenant_org_isolation ON {tbl}
                USING (org_id = NULLIF(current_setting('app.current_org_id', true), ''))
                WITH CHECK (org_id = NULLIF(current_setting('app.current_org_id', true), ''))
            """
        )

    for tbl in ENTITY_SCOPED_TABLES:
        op.execute(f"ALTER TABLE {tbl} ENABLE ROW LEVEL SECURITY")
        op.execute(f"ALTER TABLE {tbl} FORCE ROW LEVEL SECURITY")
        op.execute(f"DROP POLICY IF EXISTS tenant_entity_isolation ON {tbl}")
        op.execute(
            f"""
            CREATE POLICY tenant_entity_isolation ON {tbl}
                USING (
                    org_id = NULLIF(current_setting('app.current_org_id', true), '')
                    AND (
                        NULLIF(current_setting('app.current_entity_id', true), '') IS NULL
                        OR entity_id = NULLIF(current_setting('app.current_entity_id', true), '')
                    )
                )
                WITH CHECK (
                    org_id = NULLIF(current_setting('app.current_org_id', true), '')
                    AND (
                        NULLIF(current_setting('app.current_entity_id', true), '') IS NULL
                        OR entity_id = NULLIF(current_setting('app.current_entity_id', true), '')
                    )
                )
            """
        )


def downgrade() -> None:
    bind = op.get_bind()
    is_pg = bind.dialect.name == "postgresql"

    if is_pg:
        for tbl in ENTITY_SCOPED_TABLES:
            op.execute(f"DROP POLICY IF EXISTS tenant_entity_isolation ON {tbl};")
            op.execute(f"ALTER TABLE {tbl} NO FORCE ROW LEVEL SECURITY;")
            op.execute(f"ALTER TABLE {tbl} DISABLE ROW LEVEL SECURITY;")
        for tbl in ORG_SCOPED_TABLES:
            op.execute(f"DROP POLICY IF EXISTS tenant_org_isolation ON {tbl};")
            op.execute(f"ALTER TABLE {tbl} NO FORCE ROW LEVEL SECURITY;")
            op.execute(f"ALTER TABLE {tbl} DISABLE ROW LEVEL SECURITY;")
        op.execute("DROP POLICY IF EXISTS org_isolation ON organizations;")
        op.execute("ALTER TABLE organizations NO FORCE ROW LEVEL SECURITY;")
        op.execute("ALTER TABLE organizations DISABLE ROW LEVEL SECURITY;")
        for tbl in ("evidence", "audit_events"):
            op.execute(f"DROP TRIGGER IF EXISTS trg_{tbl}_immutable ON {tbl};")
        op.execute("DROP FUNCTION IF EXISTS sampati_reject_mutation();")

    Base.metadata.drop_all(bind=bind)
