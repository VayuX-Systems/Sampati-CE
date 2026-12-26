"""FastAPI dependency wiring: auth, RBAC role guards, tenant-scoped DB sessions, services."""

from __future__ import annotations

from collections.abc import AsyncIterator, Callable
from dataclasses import dataclass

import jwt
from fastapi import Depends, HTTPException, Request, status
from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession

from sampati_ce.ai.providers import LLMProvider, build_llm_provider
from sampati_ce.config import get_settings
from sampati_ce.core.crypto import CryptoService
from sampati_ce.core.plugin_loader import PluginRegistry
from sampati_ce.core.rate_limit import SlidingWindowRateLimiter
from sampati_ce.core.security import Role, decode_access_token, has_role
from sampati_ce.core.storage import LocalFilesystemStorage, StorageBackend
from sampati_ce.db.models import RevokedToken, User
from sampati_ce.db.session import apply_tenant_rls_context, get_session_factory


@dataclass(frozen=True)
class AuthenticatedUser:
    id: str
    org_id: str
    entity_id: str
    email: str
    full_name: str
    role: str
    jti: str = ""
    exp: int = 0


def get_registry(request: Request) -> PluginRegistry:
    return request.app.state.registry


def get_crypto(request: Request) -> CryptoService:
    return request.app.state.crypto


def get_storage(request: Request) -> StorageBackend:
    if hasattr(request.app.state, "storage"):
        return request.app.state.storage
    return LocalFilesystemStorage(get_settings().storage_dir)


def get_login_limiter(request: Request) -> SlidingWindowRateLimiter:
    return request.app.state.login_limiter


def get_llm_provider(request: Request) -> LLMProvider | None:
    if hasattr(request.app.state, "llm_provider"):
        return request.app.state.llm_provider
    return build_llm_provider()


async def get_raw_session() -> AsyncIterator[AsyncSession]:
    """Unscoped session used ONLY for bootstrap, login, and read-only catalog checks."""
    factory = get_session_factory()
    async with factory() as session, session.begin():
        yield session


def _extract_token(request: Request) -> str | None:
    auth_header = request.headers.get("Authorization", "")
    if auth_header.lower().startswith("bearer "):
        return auth_header[7:].strip()
    cookie_name = get_settings().auth_cookie_name
    return request.cookies.get(cookie_name)


async def get_current_user(request: Request) -> AuthenticatedUser:
    token = _extract_token(request)
    if not token:
        raise HTTPException(
            status_code=status.HTTP_401_UNAUTHORIZED,
            detail="Authentication required",
        )
    try:
        claims = decode_access_token(token)
    except jwt.PyJWTError as exc:
        raise HTTPException(
            status_code=status.HTTP_401_UNAUTHORIZED,
            detail="Invalid or expired session token",
        ) from exc

    user_id = str(claims.get("sub", ""))
    org_id = str(claims.get("org_id", ""))
    entity_id = str(claims.get("entity_id", ""))
    jti = str(claims.get("jti", ""))
    exp = int(claims.get("exp", 0) or 0)
    if not (user_id and org_id and entity_id):
        raise HTTPException(
            status_code=status.HTTP_401_UNAUTHORIZED,
            detail="Malformed token claims",
        )

    factory = get_session_factory()
    async with factory() as session, session.begin():
        await apply_tenant_rls_context(session, org_id=org_id, entity_id=entity_id)
        if jti:
            revoked = (
                await session.execute(select(RevokedToken.jti).where(RevokedToken.jti == jti))
            ).scalar_one_or_none()
            if revoked is not None:
                raise HTTPException(
                    status_code=status.HTTP_401_UNAUTHORIZED,
                    detail="Session token has been revoked",
                )
        user = (
            await session.execute(select(User).where(User.id == user_id, User.org_id == org_id))
        ).scalar_one_or_none()
        if user is None or not user.is_active:
            raise HTTPException(
                status_code=status.HTTP_401_UNAUTHORIZED,
                detail="User account not active",
            )
        return AuthenticatedUser(
            id=user.id,
            org_id=user.org_id,
            entity_id=entity_id,
            email=user.email,
            full_name=user.full_name,
            role=user.role,
            jti=jti,
            exp=exp,
        )


def require_role(minimum_role: Role) -> Callable[..., AuthenticatedUser]:
    """Backend-enforced role guard (admin > editor > viewer)."""

    def _checker(user: AuthenticatedUser = Depends(get_current_user)) -> AuthenticatedUser:
        if not has_role(user.role, minimum_role):
            raise HTTPException(
                status_code=status.HTTP_403_FORBIDDEN,
                detail=f"Requires '{minimum_role.value}' role or higher",
            )
        return user

    return _checker


async def get_tenant_session(
    user: AuthenticatedUser = Depends(get_current_user),
) -> AsyncIterator[AsyncSession]:
    """Transaction-scoped session with PostgreSQL FORCE RLS tenant variables applied."""
    factory = get_session_factory()
    async with factory() as session, session.begin():
        await apply_tenant_rls_context(session, org_id=user.org_id, entity_id=user.entity_id)
        yield session
