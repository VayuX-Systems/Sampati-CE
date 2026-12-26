"""Production hardening: manual file columns, revoked_tokens, ai_provider_configs, RLS."""

from __future__ import annotations

from collections.abc import Sequence

import sqlalchemy as sa

from alembic import op

revision: str = "20261219_0002"
down_revision: str | Sequence[str] | None = "20261219_0001"
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None


def upgrade() -> None:
    bind = op.get_bind()
    is_pg = bind.dialect.name == "postgresql"
    offline = op.get_context().as_sql

    existing_tables: set[str] = set() if offline else set(sa.inspect(bind).get_table_names())
    manual_cols: set[str] = (
        set()
        if offline or "manual_evidence_uploads" not in existing_tables
        else {c["name"] for c in sa.inspect(bind).get_columns("manual_evidence_uploads")}
    )

    if offline or "storage_key" not in manual_cols:
        op.add_column(
            "manual_evidence_uploads",
            sa.Column("storage_key", sa.String(length=500), nullable=True),
        )
    if offline or "original_filename" not in manual_cols:
        op.add_column(
            "manual_evidence_uploads",
            sa.Column("original_filename", sa.String(length=255), nullable=True),
        )
    if offline or "mime_type" not in manual_cols:
        op.add_column(
            "manual_evidence_uploads",
            sa.Column("mime_type", sa.String(length=120), nullable=True),
        )
    if offline or "size_bytes" not in manual_cols:
        op.add_column(
            "manual_evidence_uploads",
            sa.Column("size_bytes", sa.Integer(), nullable=True),
        )

    if offline or "revoked_tokens" not in existing_tables:
        op.create_table(
            "revoked_tokens",
            sa.Column("jti", sa.String(length=64), primary_key=True),
            sa.Column(
                "org_id",
                sa.String(length=36),
                sa.ForeignKey("organizations.id", ondelete="CASCADE"),
                nullable=False,
            ),
            sa.Column(
                "user_id",
                sa.String(length=36),
                sa.ForeignKey("users.id", ondelete="CASCADE"),
                nullable=False,
            ),
            sa.Column("expires_at", sa.DateTime(timezone=True), nullable=False),
            sa.Column("revoked_at", sa.DateTime(timezone=True), nullable=False),
        )
        op.create_index("ix_revoked_tokens_org_id", "revoked_tokens", ["org_id"])
        op.create_index("ix_revoked_tokens_expires_at", "revoked_tokens", ["expires_at"])

    if offline or "ai_provider_configs" not in existing_tables:
        op.create_table(
            "ai_provider_configs",
            sa.Column("id", sa.String(length=36), primary_key=True),
            sa.Column(
                "org_id",
                sa.String(length=36),
                sa.ForeignKey("organizations.id", ondelete="CASCADE"),
                nullable=False,
            ),
            sa.Column("provider", sa.String(length=32), nullable=False, server_default="none"),
            sa.Column("model", sa.String(length=120), nullable=False, server_default=""),
            sa.Column("base_url", sa.String(length=300), nullable=False, server_default=""),
            sa.Column(
                "api_key_secret_id",
                sa.String(length=36),
                sa.ForeignKey("encrypted_secrets.id", ondelete="SET NULL"),
                nullable=True,
            ),
            sa.Column("enabled", sa.Boolean(), nullable=False, server_default=sa.true()),
            sa.Column(
                "created_at",
                sa.DateTime(timezone=True),
                nullable=False,
                server_default=sa.func.now(),
            ),
            sa.Column(
                "updated_at",
                sa.DateTime(timezone=True),
                nullable=False,
                server_default=sa.func.now(),
            ),
            sa.UniqueConstraint("org_id", name="uq_ai_provider_configs_org"),
        )

    if not is_pg:
        return

    for tbl in ("revoked_tokens", "ai_provider_configs"):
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

    # Grant least-privilege DML on all tables to non-superuser runtime role if created
    op.execute(
        """
        DO $$
        BEGIN
            IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'sampati_app') THEN
                GRANT USAGE ON SCHEMA public TO sampati_app;
                GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO sampati_app;
                REVOKE UPDATE, DELETE ON TABLE evidence, audit_events FROM sampati_app;
                ALTER DEFAULT PRIVILEGES IN SCHEMA public
                    GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO sampati_app;
            END IF;
        END $$
        """
    )


def downgrade() -> None:
    bind = op.get_bind()
    is_pg = bind.dialect.name == "postgresql"
    if is_pg:
        for tbl in ("ai_provider_configs", "revoked_tokens"):
            op.execute(f"DROP POLICY IF EXISTS tenant_org_isolation ON {tbl}")
            op.execute(f"ALTER TABLE {tbl} NO FORCE ROW LEVEL SECURITY")
            op.execute(f"ALTER TABLE {tbl} DISABLE ROW LEVEL SECURITY")
    op.drop_table("ai_provider_configs")
    op.drop_index("ix_revoked_tokens_expires_at", table_name="revoked_tokens")
    op.drop_index("ix_revoked_tokens_org_id", table_name="revoked_tokens")
    op.drop_table("revoked_tokens")
    op.drop_column("manual_evidence_uploads", "size_bytes")
    op.drop_column("manual_evidence_uploads", "mime_type")
    op.drop_column("manual_evidence_uploads", "original_filename")
    op.drop_column("manual_evidence_uploads", "storage_key")
