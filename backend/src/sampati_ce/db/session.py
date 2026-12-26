"""Async database engine, session factory, and tenant RLS context helper."""

from __future__ import annotations

from collections.abc import AsyncIterator
from contextlib import asynccontextmanager

from sqlalchemy import text
from sqlalchemy.ext.asyncio import (
    AsyncEngine,
    AsyncSession,
    async_sessionmaker,
    create_async_engine,
)

from sampati_ce.config import get_settings


def create_engine(database_url: str | None = None) -> AsyncEngine:
    url = database_url or get_settings().database_url
    kwargs: dict[str, object] = {"pool_pre_ping": True}
    if url.startswith("sqlite"):
        kwargs = {"connect_args": {"check_same_thread": False}}
    return create_async_engine(url, **kwargs)


_engine: AsyncEngine | None = None
_session_factory: async_sessionmaker[AsyncSession] | None = None


def get_engine() -> AsyncEngine:
    global _engine
    if _engine is None:
        _engine = create_engine()
    return _engine


def get_session_factory() -> async_sessionmaker[AsyncSession]:
    global _session_factory
    if _session_factory is None:
        _session_factory = async_sessionmaker(
            bind=get_engine(),
            class_=AsyncSession,
            expire_on_commit=False,
        )
    return _session_factory


def configure_database(database_url: str) -> AsyncEngine:
    """Reconfigure engine and session factory (used by CLI and tests)."""
    global _engine, _session_factory
    _engine = create_engine(database_url)
    _session_factory = async_sessionmaker(
        bind=_engine,
        class_=AsyncSession,
        expire_on_commit=False,
    )
    return _engine


async def apply_tenant_rls_context(
    session: AsyncSession,
    *,
    org_id: str,
    entity_id: str | None = None,
) -> None:
    """Apply PostgreSQL SET LOCAL variables enforced by FORCE ROW LEVEL SECURITY."""
    bind = session.get_bind()
    if bind.dialect.name != "postgresql":
        return
    await session.execute(
        text("SELECT set_config('app.current_org_id', :org_id, true)"),
        {"org_id": org_id},
    )
    if entity_id is not None:
        await session.execute(
            text("SELECT set_config('app.current_entity_id', :entity_id, true)"),
            {"entity_id": entity_id},
        )


@asynccontextmanager
async def tenant_session(
    org_id: str,
    entity_id: str | None = None,
    session_factory: async_sessionmaker[AsyncSession] | None = None,
) -> AsyncIterator[AsyncSession]:
    """Open a transaction-scoped session bound to the given org/entity tenant context."""
    factory = session_factory or get_session_factory()
    async with factory() as session, session.begin():
        await apply_tenant_rls_context(session, org_id=org_id, entity_id=entity_id)
        yield session
