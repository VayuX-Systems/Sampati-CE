"""Authentication and basic CE role-based access control helpers."""

from __future__ import annotations

import uuid
from datetime import UTC, datetime, timedelta
from enum import StrEnum
from typing import Any

import jwt
from argon2 import PasswordHasher
from argon2.exceptions import InvalidHashError, VerifyMismatchError

from sampati_ce.config import get_settings

_hasher = PasswordHasher()


class Role(StrEnum):
    """Basic local roles shipped in Community Edition (granular RBAC is Enterprise)."""

    ADMIN = "admin"
    EDITOR = "editor"
    VIEWER = "viewer"


ROLE_RANK: dict[str, int] = {
    Role.VIEWER.value: 1,
    Role.EDITOR.value: 2,
    Role.ADMIN.value: 3,
}


def has_role(user_role: str, required_role: Role) -> bool:
    return ROLE_RANK.get(user_role, 0) >= ROLE_RANK[required_role.value]


def hash_password(password: str) -> str:
    return _hasher.hash(password)


def verify_password(password: str, password_hash: str) -> bool:
    try:
        return _hasher.verify(password_hash, password)
    except (VerifyMismatchError, InvalidHashError):
        return False


def create_access_token(
    *,
    user_id: str,
    org_id: str,
    entity_id: str,
    email: str,
    role: str,
    expires_minutes: int | None = None,
    jti: str | None = None,
) -> str:
    settings = get_settings()
    now = datetime.now(UTC)
    ttl = timedelta(minutes=expires_minutes or settings.jwt_expire_minutes)
    payload: dict[str, Any] = {
        "jti": jti or uuid.uuid4().hex,
        "sub": user_id,
        "org_id": org_id,
        "entity_id": entity_id,
        "email": email,
        "role": role,
        "iat": int(now.timestamp()),
        "exp": int((now + ttl).timestamp()),
        "iss": "sampati-ce",
    }
    return jwt.encode(payload, settings.jwt_secret, algorithm=settings.jwt_algorithm)


def decode_access_token(token: str) -> dict[str, Any]:
    settings = get_settings()
    return jwt.decode(
        token,
        settings.jwt_secret,
        algorithms=[settings.jwt_algorithm],
        issuer="sampati-ce",
    )
