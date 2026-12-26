"""Shared test fixtures for Sampati CE backend tests."""

from __future__ import annotations

import os
from collections.abc import AsyncIterator
from pathlib import Path

import pytest
from cryptography.fernet import Fernet
from httpx import ASGITransport, AsyncClient

os.environ["SAMPATI_ENV"] = "test"
os.environ["SAMPATI_QUEUE_ENABLED"] = "false"
os.environ["SAMPATI_ENCRYPTION_KEYS"] = Fernet.generate_key().decode("ascii")
os.environ["SAMPATI_JWT_SECRET"] = "test-jwt-secret-key-with-at-least-32-bytes-len"  # noqa: S105
os.environ["SAMPATI_AI_PROVIDER"] = "none"

from sampati_ref_compliance.plugin import create_plugin as create_ref_compliance
from sampati_ref_platform.plugin import create_plugin as create_ref_platform

from sampati_ce.api.app import create_app
from sampati_ce.config import get_settings
from sampati_ce.core.crypto import CryptoService
from sampati_ce.core.plugin_loader import PluginRegistry, sync_compliance_plugins_to_db
from sampati_ce.core.storage import LocalFilesystemStorage
from sampati_ce.db.base import Base
from sampati_ce.db.session import configure_database, get_engine, get_session_factory


@pytest.fixture()
def test_registry() -> PluginRegistry:
    registry = PluginRegistry()
    registry.register_platform(create_ref_platform())
    registry.register_compliance(create_ref_compliance())
    return registry


@pytest.fixture()
async def db_ready(tmp_path: Path, test_registry: PluginRegistry) -> AsyncIterator[str]:
    db_file = tmp_path / "sampati_test.db"
    db_url = f"sqlite+aiosqlite:///{db_file}"
    os.environ["SAMPATI_DATABASE_URL"] = db_url
    get_settings.cache_clear()
    engine = configure_database(db_url)
    async with engine.begin() as conn:
        await conn.run_sync(Base.metadata.create_all)

    factory = get_session_factory()
    async with factory() as session, session.begin():
        await sync_compliance_plugins_to_db(session, test_registry)

    yield db_url
    await get_engine().dispose()


@pytest.fixture()
async def client(
    db_ready: str, test_registry: PluginRegistry, tmp_path: Path
) -> AsyncIterator[AsyncClient]:
    crypto = CryptoService(get_settings().encryption_key_list)
    storage = LocalFilesystemStorage(tmp_path / "blobs")
    app = create_app(registry=test_registry, crypto=crypto, storage=storage, skip_db_sync=True)
    app.state.registry = test_registry
    app.state.crypto = crypto
    app.state.storage = storage
    app.state.llm_provider = None
    transport = ASGITransport(app=app)
    async with AsyncClient(transport=transport, base_url="http://testserver") as ac:
        yield ac
