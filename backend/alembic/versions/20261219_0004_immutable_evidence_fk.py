"""Drop evidence.plugin_instance_id FK so deleting a PluginInstance preserves immutable rows."""

from __future__ import annotations

from collections.abc import Sequence

import sqlalchemy as sa

from alembic import op

revision: str = "20261219_0004"
down_revision: str | Sequence[str] | None = "20261219_0003"
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None


def upgrade() -> None:
    bind = op.get_bind()
    if bind.dialect.name != "postgresql":
        return

    offline = op.get_context().as_sql
    if offline:
        op.execute(
            "ALTER TABLE evidence DROP CONSTRAINT IF EXISTS evidence_plugin_instance_id_fkey"
        )
        op.execute(
            "CREATE INDEX IF NOT EXISTS ix_evidence_plugin_instance_id "
            "ON evidence (plugin_instance_id)"
        )
        return

    inspector = sa.inspect(bind)
    for fk in inspector.get_foreign_keys("evidence"):
        if fk.get("constrained_columns") == ["plugin_instance_id"] and fk.get("name"):
            op.drop_constraint(fk["name"], "evidence", type_="foreignkey")

    existing_indexes = {idx["name"] for idx in inspector.get_indexes("evidence")}
    if "ix_evidence_plugin_instance_id" not in existing_indexes:
        op.create_index("ix_evidence_plugin_instance_id", "evidence", ["plugin_instance_id"])


def downgrade() -> None:
    bind = op.get_bind()
    if bind.dialect.name != "postgresql":
        return
    op.execute("DROP INDEX IF EXISTS ix_evidence_plugin_instance_id")
    op.execute(
        """
        ALTER TABLE evidence
        ADD CONSTRAINT evidence_plugin_instance_id_fkey
        FOREIGN KEY (plugin_instance_id) REFERENCES plugin_instances(id) ON DELETE SET NULL
        """
    )
