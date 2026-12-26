"""Credential encryption at rest with MultiFernet key versioning and rotation."""

from __future__ import annotations

import hashlib
from datetime import UTC, datetime

from cryptography.fernet import Fernet, InvalidToken, MultiFernet
from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from sampati_ce.config import get_settings
from sampati_ce.db.models import EncryptedSecret


class DecryptionError(RuntimeError):
    """Raised when an encrypted credential cannot be decrypted with configured keys."""


class CryptoService:
    """Encrypts and decrypts plugin secrets using Fernet / MultiFernet key rings."""

    def __init__(self, keys: list[str] | None = None) -> None:
        raw_keys = keys if keys is not None else get_settings().encryption_key_list
        if not raw_keys:
            raise ValueError("At least one Fernet encryption key is required")
        self._keys = raw_keys
        self._fernets = [Fernet(k.encode("ascii")) for k in raw_keys]
        self._multi = MultiFernet(self._fernets)

    @property
    def primary_key_version(self) -> str:
        digest = hashlib.sha256(self._keys[0].encode("ascii")).hexdigest()[:12]
        return f"fernet-{digest}"

    def encrypt(self, plaintext: str) -> tuple[str, str]:
        """Return (ciphertext, key_version)."""
        token = self._multi.encrypt(plaintext.encode("utf-8")).decode("ascii")
        return token, self.primary_key_version

    def decrypt(self, ciphertext: str) -> str:
        try:
            return self._multi.decrypt(ciphertext.encode("ascii")).decode("utf-8")
        except (InvalidToken, ValueError) as exc:
            raise DecryptionError("Failed to decrypt stored credential") from exc

    def rotate(self, ciphertext: str) -> tuple[str, str]:
        """Re-encrypt ciphertext under the newest primary key."""
        try:
            rotated = self._multi.rotate(ciphertext.encode("ascii")).decode("ascii")
            return rotated, self.primary_key_version
        except (InvalidToken, ValueError) as exc:
            raise DecryptionError("Failed to rotate stored credential") from exc


async def store_secret(
    session: AsyncSession,
    crypto: CryptoService,
    *,
    org_id: str,
    entity_id: str,
    value: str,
) -> EncryptedSecret:
    ciphertext, key_version = crypto.encrypt(value)
    row = EncryptedSecret(
        org_id=org_id,
        entity_id=entity_id,
        key_version=key_version,
        ciphertext=ciphertext,
        rotated_at=datetime.now(UTC),
    )
    session.add(row)
    await session.flush()
    return row


async def load_secrets_map(
    session: AsyncSession,
    crypto: CryptoService,
    *,
    org_id: str,
    entity_id: str,
    secret_refs: dict[str, str],
) -> dict[str, str]:
    """Decrypt secret_refs strictly scoped to org_id and entity_id."""
    if not secret_refs:
        return {}
    ids = list(secret_refs.values())
    stmt = select(EncryptedSecret).where(
        EncryptedSecret.org_id == org_id,
        EncryptedSecret.entity_id == entity_id,
        EncryptedSecret.id.in_(ids),
    )
    rows = {row.id: row for row in (await session.execute(stmt)).scalars().all()}
    resolved: dict[str, str] = {}
    for field_name, secret_id in secret_refs.items():
        row = rows.get(secret_id)
        if row is not None:
            resolved[field_name] = crypto.decrypt(row.ciphertext)
    return resolved


async def rotate_secret_value(
    session: AsyncSession,
    crypto: CryptoService,
    *,
    org_id: str,
    entity_id: str,
    secret_id: str,
    new_value: str,
) -> EncryptedSecret:
    stmt = select(EncryptedSecret).where(
        EncryptedSecret.org_id == org_id,
        EncryptedSecret.entity_id == entity_id,
        EncryptedSecret.id == secret_id,
    )
    row = (await session.execute(stmt)).scalar_one_or_none()
    if row is None:
        raise KeyError(f"Secret '{secret_id}' not found in tenant scope")
    ciphertext, key_version = crypto.encrypt(new_value)
    row.ciphertext = ciphertext
    row.key_version = key_version
    row.rotated_at = datetime.now(UTC)
    await session.flush()
    return row


async def reencrypt_all_secrets(
    session: AsyncSession,
    crypto: CryptoService,
    *,
    org_id: str | None = None,
) -> int:
    """Re-encrypt EncryptedSecret rows under the newest primary Fernet key."""
    stmt = select(EncryptedSecret)
    if org_id is not None:
        stmt = stmt.where(EncryptedSecret.org_id == org_id)
    rows = (await session.execute(stmt)).scalars().all()
    rotated = 0
    for row in rows:
        if row.key_version == crypto.primary_key_version:
            continue
        new_ct, new_ver = crypto.rotate(row.ciphertext)
        row.ciphertext = new_ct
        row.key_version = new_ver
        row.rotated_at = datetime.now(UTC)
        rotated += 1
    await session.flush()
    return rotated
