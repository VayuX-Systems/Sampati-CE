"""Add minimal SECURITY DEFINER auth/scheduler helper functions for strict NOBYPASSRLS."""

from __future__ import annotations

from collections.abc import Sequence

from alembic import op

revision: str = "20261219_0003"
down_revision: str | Sequence[str] | None = "20261219_0002"
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None


def upgrade() -> None:
    bind = op.get_bind()
    if bind.dialect.name != "postgresql":
        return

    # 1. Boolean check only (never leaks tenant names or IDs)
    op.execute(
        """
        CREATE OR REPLACE FUNCTION sampati_is_bootstrapped()
        RETURNS boolean
        LANGUAGE sql
        SECURITY DEFINER
        SET search_path = public, pg_temp
        AS $$
            SELECT EXISTS (SELECT 1 FROM organizations);
        $$
        """
    )

    # 2. Exact-email single-row lookup solely for password login bootstrap
    op.execute(
        """
        CREATE OR REPLACE FUNCTION sampati_lookup_user_for_login(p_email text)
        RETURNS TABLE (
            id varchar(36),
            org_id varchar(36),
            default_entity_id varchar(36),
            email varchar(255),
            full_name varchar(200),
            password_hash varchar(512),
            role varchar(32),
            is_active boolean
        )
        LANGUAGE sql
        SECURITY DEFINER
        SET search_path = public, pg_temp
        AS $$
            SELECT u.id, u.org_id, u.default_entity_id, u.email, u.full_name,
                   u.password_hash, u.role, u.is_active
            FROM users u
            WHERE u.email = lower(p_email)
            LIMIT 1;
        $$
        """
    )

    # 3. Boolean uniqueness check for user creation
    op.execute(
        """
        CREATE OR REPLACE FUNCTION sampati_check_email_exists(p_email text)
        RETURNS boolean
        LANGUAGE sql
        SECURITY DEFINER
        SET search_path = public, pg_temp
        AS $$
            SELECT EXISTS (SELECT 1 FROM users WHERE email = lower(p_email));
        $$
        """
    )

    # 4. Minimal entity ID pairs for ARQ cron dispatch
    op.execute(
        """
        CREATE OR REPLACE FUNCTION sampati_list_active_entities()
        RETURNS TABLE (org_id varchar(36), entity_id varchar(36))
        LANGUAGE sql
        SECURITY DEFINER
        SET search_path = public, pg_temp
        AS $$
            SELECT e.org_id, e.id FROM entities e;
        $$
        """
    )

    op.execute(
        """
        DO $$
        BEGIN
            IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'sampati_app') THEN
                GRANT EXECUTE ON FUNCTION sampati_is_bootstrapped() TO sampati_app;
                GRANT EXECUTE ON FUNCTION sampati_lookup_user_for_login(text) TO sampati_app;
                GRANT EXECUTE ON FUNCTION sampati_check_email_exists(text) TO sampati_app;
                GRANT EXECUTE ON FUNCTION sampati_list_active_entities() TO sampati_app;
            END IF;
        END $$
        """
    )


def downgrade() -> None:
    bind = op.get_bind()
    if bind.dialect.name != "postgresql":
        return
    op.execute("DROP FUNCTION IF EXISTS sampati_list_active_entities()")
    op.execute("DROP FUNCTION IF EXISTS sampati_check_email_exists(text)")
    op.execute("DROP FUNCTION IF EXISTS sampati_lookup_user_for_login(text)")
    op.execute("DROP FUNCTION IF EXISTS sampati_is_bootstrapped()")
