"""Tests for production hardening: uploads, revocation, rate limit, CSRF, AI DB config, evals."""

from __future__ import annotations

import hashlib
from pathlib import Path

import pytest
from cryptography.fernet import Fernet
from fastapi import APIRouter
from httpx import ASGITransport, AsyncClient

from sampati_ce.ai.evals import evaluate_mapping_dataset, evaluate_pii_dataset
from sampati_ce.api.app import create_app
from sampati_ce.core.crypto import CryptoService, reencrypt_all_secrets, store_secret
from sampati_ce.core.extensions import AppExtensionHooks
from sampati_ce.core.plugin_loader import PluginRegistry
from sampati_ce.core.storage import LocalFilesystemStorage, StorageError
from sampati_ce.db.models import Entity, Organization
from sampati_ce.db.session import get_session_factory

EVAL_DIR = Path(__file__).resolve().parents[1] / "evals"


async def test_auth_revocation_password_change_user_lifecycle_and_rate_limit(
    client: AsyncClient,
) -> None:
    boot = await client.post(
        "/v1/auth/bootstrap",
        json={
            "org_name": "Hardened Org",
            "entity_name": "Main",
            "industry": "SaaS",
            "admin_email": "admin@hard.in",
            "admin_name": "Admin One",
            "admin_password": "AdminPassword!2026",
        },
    )
    assert boot.status_code == 201
    token = boot.json()["access_token"]
    admin_id = boot.json()["user"]["id"]
    headers = {"Authorization": f"Bearer {token}"}

    # Cannot demote or deactivate the last active admin
    last_admin_err = await client.patch(
        f"/v1/users/{admin_id}", headers=headers, json={"role": "viewer"}
    )
    assert last_admin_err.status_code == 400

    # Create editor user and promote/deactivate lifecycle
    u2 = await client.post(
        "/v1/users",
        headers=headers,
        json={
            "email": "ed@hard.in",
            "full_name": "Editor User",
            "password": "EditorPassword!2026",
            "role": "editor",
        },
    )
    assert u2.status_code == 201
    u2_id = u2.json()["id"]
    upd = await client.patch(
        f"/v1/users/{u2_id}", headers=headers, json={"role": "viewer", "is_active": False}
    )
    assert upd.status_code == 200
    assert upd.json()["is_active"] is False

    # Change password revokes old token and rejects old password
    chg = await client.post(
        "/v1/auth/change-password",
        headers=headers,
        json={
            "current_password": "AdminPassword!2026",
            "new_password": "NewAdminPassword!2027",
        },
    )
    assert chg.status_code == 200
    new_token = chg.json()["access_token"]
    assert (await client.get("/v1/auth/me", headers=headers)).status_code == 401

    new_headers = {"Authorization": f"Bearer {new_token}"}
    assert (await client.get("/v1/auth/me", headers=new_headers)).status_code == 200

    # CSRF origin check rejects cookie-authenticated mutation from untrusted origin
    csrf_resp = await client.post(
        "/v1/exports",
        json={"format": "json"},
        headers={
            "Origin": "https://evil.example",
            "Cookie": f"sampati_session={new_token}",
        },
    )
    assert csrf_resp.status_code == 403

    # Logout revokes Bearer token immediately
    lo = await client.post("/v1/auth/logout", headers=new_headers)
    assert lo.status_code == 200
    assert (await client.get("/v1/auth/me", headers=new_headers)).status_code == 401

    # Brute-force rate limiter triggers 429 on repeated failures
    for _ in range(10):
        resp = await client.post(
            "/v1/auth/login",
            json={"email": "admin@hard.in", "password": "wrong-password"},
        )
        assert resp.status_code == 401
    limited = await client.post(
        "/v1/auth/login",
        json={"email": "admin@hard.in", "password": "wrong-password"},
    )
    assert limited.status_code == 429
    assert "retry-after" in limited.headers


async def test_manual_evidence_file_upload_and_download(client: AsyncClient) -> None:
    boot = await client.post(
        "/v1/auth/bootstrap",
        json={
            "org_name": "Upload Org",
            "entity_name": "Main",
            "industry": "FinTech",
            "admin_email": "up@hard.in",
            "admin_name": "Uploader",
            "admin_password": "UploadPassword!2026",
        },
    )
    headers = {"Authorization": f"Bearer {boot.json()['access_token']}"}

    # Disallowed extension rejected
    bad = await client.post(
        "/v1/evidence/manual/upload",
        headers=headers,
        data={"control_id": "REF-004", "title": "Bad script", "summary": "nope"},
        files={"file": ("payload.exe", b"mz-data", "application/octet-stream")},
    )
    assert bad.status_code == 400

    # Valid upload persists blob, computes SHA-256, and turns REF-004 PASS
    content = b"%PDF-1.4\nIncident Response Policy v1\n"
    expected_sha = hashlib.sha256(content).hexdigest()
    good = await client.post(
        "/v1/evidence/manual/upload",
        headers=headers,
        data={
            "control_id": "REF-004",
            "title": "Approved IRP PDF",
            "summary": "Board signed policy.",
        },
        files={"file": ("irp-v1.pdf", content, "application/pdf")},
    )
    assert good.status_code == 201, good.text
    upload_id = good.json()["id"]
    assert good.json()["content_hash"] == expected_sha
    assert good.json()["size_bytes"] == len(content)

    dl = await client.get(f"/v1/evidence/manual/{upload_id}/download", headers=headers)
    assert dl.status_code == 200
    assert dl.content == content
    assert dl.headers["x-sampati-checksum-sha256"] == expected_sha
    assert dl.headers["x-content-type-options"] == "nosniff"

    finding = (await client.get("/v1/findings?search=REF-004", headers=headers)).json()[0]
    assert finding["status"] == "pass"


async def test_storage_path_traversal_is_blocked(tmp_path: Path) -> None:
    storage = LocalFilesystemStorage(tmp_path / "blobs")
    with pytest.raises(StorageError):
        await storage.get_object("../../etc/passwd")


async def test_ai_runtime_db_config_encrypts_key_and_key_rotation_works(
    client: AsyncClient,
) -> None:
    boot = await client.post(
        "/v1/auth/bootstrap",
        json={
            "org_name": "Key Org",
            "entity_name": "Main",
            "industry": "Tech",
            "admin_email": "key@hard.in",
            "admin_name": "Key Admin",
            "admin_password": "KeyAdminPassword!2026",
        },
    )
    headers = {"Authorization": f"Bearer {boot.json()['access_token']}"}
    raw_key = "sk-test-byok-secret-key-should-never-leak"  # noqa: S105

    put = await client.put(
        "/v1/ai/config",
        headers=headers,
        json={
            "provider": "openai",
            "model": "gpt-4o-mini",
            "base_url": "https://api.openai.com/v1",
            "api_key": raw_key,
            "enabled": True,
        },
    )
    assert put.status_code == 200
    assert raw_key not in put.text
    assert put.json()["source"] == "database"
    assert put.json()["has_api_key"] is True
    assert put.json()["configured"] is True

    status = await client.get("/v1/ai/status", headers=headers)
    assert status.status_code == 200
    assert raw_key not in status.text


async def test_reencrypt_all_secrets_rotates_key_version(db_ready: str) -> None:
    old_key = Fernet.generate_key().decode("ascii")
    new_key = Fernet.generate_key().decode("ascii")
    crypto_old = CryptoService([old_key])
    crypto_ring = CryptoService([new_key, old_key])

    factory = get_session_factory()
    async with factory() as session, session.begin():
        org = Organization(name="Rot Org", slug="rot-org")
        session.add(org)
        await session.flush()
        ent = Entity(org_id=org.id, name="Rot Ent", slug="rot-ent")
        session.add(ent)
        await session.flush()
        sec = await store_secret(
            session, crypto_old, org_id=org.id, entity_id=ent.id, value="secret-val"
        )
        old_ver = sec.key_version
        sec_id = sec.id

    async with factory() as session, session.begin():
        rotated = await reencrypt_all_secrets(session, crypto_ring)
        assert rotated == 1

    async with factory() as session, session.begin():
        from sqlalchemy import select

        from sampati_ce.db.models import EncryptedSecret

        row = (
            await session.execute(select(EncryptedSecret).where(EncryptedSecret.id == sec_id))
        ).scalar_one()
        assert row.key_version != old_ver
        assert CryptoService([new_key]).decrypt(row.ciphertext) == "secret-val"


async def test_extension_hooks_mount_external_router(
    db_ready: str, test_registry: PluginRegistry
) -> None:
    ext_router = APIRouter(prefix="/v1/ext", tags=["ext"])

    @ext_router.get("/ping")
    async def ping() -> dict[str, str]:
        return {"ok": "extension-mounted"}

    app = create_app(
        registry=test_registry,
        hooks=AppExtensionHooks(extra_routers=[ext_router]),
        skip_db_sync=True,
    )
    async with AsyncClient(transport=ASGITransport(app=app), base_url="http://test") as ac:
        resp = await ac.get("/v1/ext/ping")
        assert resp.status_code == 200
        assert resp.json()["ok"] == "extension-mounted"


def test_ai_eval_harness_meets_release_gates(test_registry: PluginRegistry) -> None:
    pii_report = evaluate_pii_dataset(EVAL_DIR / "pii_eval_set.json")
    assert pii_report.precision >= 0.95, pii_report
    assert pii_report.recall >= 0.95, pii_report
    assert pii_report.f1 >= 0.95, pii_report

    controls = [
        ctrl.model_dump(mode="json")
        for comp in test_registry.compliance_plugins.values()
        for ctrl in comp.controls
    ]
    map_report = evaluate_mapping_dataset(EVAL_DIR / "mapping_eval_set.json", controls, top_k=2)
    assert map_report.hit_rate >= 0.9, map_report
    assert map_report.citation_rate >= 0.9, map_report
