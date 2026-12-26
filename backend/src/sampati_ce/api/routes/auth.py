"""Local auth (bootstrap, login, logout, change-password, me) and CE user lifecycle routes."""

from __future__ import annotations

import re
import uuid
from datetime import UTC, datetime

from fastapi import APIRouter, Depends, HTTPException, Request, Response, status
from sqlalchemy import func, select, text
from sqlalchemy.ext.asyncio import AsyncSession

from sampati_ce.api.deps import (
    AuthenticatedUser,
    get_current_user,
    get_login_limiter,
    get_raw_session,
    get_tenant_session,
    require_role,
)
from sampati_ce.api.schemas import (
    AuthStatusResponse,
    BootstrapRequest,
    ChangePasswordRequest,
    LoginRequest,
    LoginResponse,
    UserCreateRequest,
    UserResponse,
    UserUpdateRequest,
)
from sampati_ce.config import get_settings
from sampati_ce.core.audit import record_audit_event
from sampati_ce.core.rate_limit import SlidingWindowRateLimiter
from sampati_ce.core.security import Role, create_access_token, hash_password, verify_password
from sampati_ce.db.models import Entity, Organization, RevokedToken, User
from sampati_ce.db.session import apply_tenant_rls_context

router = APIRouter(prefix="/v1", tags=["auth"])


def _slugify(value: str) -> str:
    slug = re.sub(r"[^a-z0-9]+", "-", value.lower()).strip("-")
    return slug or "default"


def _set_session_cookie(response: Response, token: str) -> None:
    settings = get_settings()
    response.set_cookie(
        key=settings.auth_cookie_name,
        value=token,
        httponly=True,
        samesite="lax",
        secure=bool(settings.auth_cookie_secure),
        max_age=settings.jwt_expire_minutes * 60,
        path="/",
    )


@router.get("/auth/status", response_model=AuthStatusResponse)
async def auth_status(session: AsyncSession = Depends(get_raw_session)) -> AuthStatusResponse:
    if session.get_bind().dialect.name == "postgresql":
        bootstrapped = bool(
            (await session.execute(text("SELECT sampati_is_bootstrapped()"))).scalar_one()
        )
        return AuthStatusResponse(bootstrapped=bootstrapped)
    count = (await session.execute(select(func.count(Organization.id)))).scalar_one()
    return AuthStatusResponse(bootstrapped=count > 0)


@router.post(
    "/auth/bootstrap",
    response_model=LoginResponse,
    status_code=status.HTTP_201_CREATED,
)
async def bootstrap_instance(
    body: BootstrapRequest,
    response: Response,
    session: AsyncSession = Depends(get_raw_session),
) -> LoginResponse:
    """One-time CE setup creating the single organization, primary entity, and admin user."""
    if session.get_bind().dialect.name == "postgresql":
        already = bool(
            (await session.execute(text("SELECT sampati_is_bootstrapped()"))).scalar_one()
        )
    else:
        already = (await session.execute(select(func.count(Organization.id)))).scalar_one() > 0
    if already:
        raise HTTPException(
            status_code=status.HTTP_409_CONFLICT,
            detail="Instance is already bootstrapped",
        )

    org_id = str(uuid.uuid4())
    await apply_tenant_rls_context(session, org_id=org_id)
    org = Organization(
        id=org_id,
        name=body.org_name,
        slug=_slugify(body.org_name),
        plan="community",
        edition="ce",
    )
    session.add(org)
    await session.flush()

    entity_id = str(uuid.uuid4())
    await apply_tenant_rls_context(session, org_id=org.id, entity_id=entity_id)
    entity = Entity(
        id=entity_id,
        org_id=org.id,
        name=body.entity_name,
        slug=_slugify(body.entity_name),
        industry=body.industry,
        country="IN",
    )
    session.add(entity)
    await session.flush()

    await apply_tenant_rls_context(session, org_id=org.id, entity_id=entity.id)
    user = User(
        org_id=org.id,
        default_entity_id=entity.id,
        email=str(body.admin_email).lower(),
        full_name=body.admin_name,
        password_hash=hash_password(body.admin_password),
        role=Role.ADMIN.value,
        is_active=True,
        last_login_at=datetime.now(UTC),
    )
    session.add(user)
    await session.flush()

    await record_audit_event(
        session,
        org_id=org.id,
        entity_id=entity.id,
        actor=user.email,
        action="instance.bootstrapped",
        target=org.id,
        metadata={"entity_id": entity.id, "admin_email": user.email},
    )

    token = create_access_token(
        user_id=user.id,
        org_id=org.id,
        entity_id=entity.id,
        email=user.email,
        role=user.role,
    )
    _set_session_cookie(response, token)
    return LoginResponse(access_token=token, user=UserResponse.model_validate(user))


@router.post("/auth/login", response_model=LoginResponse)
async def login(
    request: Request,
    body: LoginRequest,
    response: Response,
    session: AsyncSession = Depends(get_raw_session),
    limiter: SlidingWindowRateLimiter = Depends(get_login_limiter),
) -> LoginResponse:
    email = str(body.email).lower()
    client_host = request.client.host if request.client else "unknown"
    rate_key = f"{client_host}:{email}"
    allowed, retry_after = limiter.allow(rate_key)
    if not allowed:
        raise HTTPException(
            status_code=status.HTTP_429_TOO_MANY_REQUESTS,
            detail="Too many login attempts. Please wait and try again.",
            headers={"Retry-After": str(retry_after)},
        )

    is_pg = session.get_bind().dialect.name == "postgresql"
    if is_pg:
        found = (
            (
                await session.execute(
                    text("SELECT * FROM sampati_lookup_user_for_login(:email)"),
                    {"email": email},
                )
            )
            .mappings()
            .first()
        )
        user_ok = (
            found is not None
            and bool(found["is_active"])
            and verify_password(body.password, str(found["password_hash"]))
        )
        if not user_ok:
            if found is not None:
                await apply_tenant_rls_context(session, org_id=str(found["org_id"]))
                await record_audit_event(
                    session,
                    org_id=str(found["org_id"]),
                    entity_id=str(found["default_entity_id"]),
                    actor=email,
                    action="auth.login.failed",
                    target=str(found["id"]),
                )
            raise HTTPException(
                status_code=status.HTTP_401_UNAUTHORIZED,
                detail="Invalid email or password",
            )
        assert found is not None
        await apply_tenant_rls_context(
            session, org_id=str(found["org_id"]), entity_id=str(found["default_entity_id"])
        )
        user = (await session.execute(select(User).where(User.id == str(found["id"])))).scalar_one()
    else:
        user_opt = (
            await session.execute(select(User).where(User.email == email))
        ).scalar_one_or_none()
        if (
            user_opt is None
            or not user_opt.is_active
            or not verify_password(body.password, user_opt.password_hash)
        ):
            if user_opt is not None:
                await apply_tenant_rls_context(session, org_id=user_opt.org_id)
                await record_audit_event(
                    session,
                    org_id=user_opt.org_id,
                    entity_id=user_opt.default_entity_id,
                    actor=email,
                    action="auth.login.failed",
                    target=user_opt.id,
                )
            raise HTTPException(
                status_code=status.HTTP_401_UNAUTHORIZED,
                detail="Invalid email or password",
            )
        user = user_opt

    limiter.reset(rate_key)
    await apply_tenant_rls_context(session, org_id=user.org_id, entity_id=user.default_entity_id)
    user.last_login_at = datetime.now(UTC)
    await record_audit_event(
        session,
        org_id=user.org_id,
        entity_id=user.default_entity_id,
        actor=user.email,
        action="auth.login.succeeded",
        target=user.id,
    )

    token = create_access_token(
        user_id=user.id,
        org_id=user.org_id,
        entity_id=user.default_entity_id,
        email=user.email,
        role=user.role,
    )
    _set_session_cookie(response, token)
    return LoginResponse(access_token=token, user=UserResponse.model_validate(user))


@router.post("/auth/logout")
async def logout(
    response: Response,
    user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
) -> dict[str, bool]:
    if user.jti:
        exp_dt = datetime.fromtimestamp(user.exp, tz=UTC) if user.exp > 0 else datetime.now(UTC)
        session.add(
            RevokedToken(
                jti=user.jti,
                org_id=user.org_id,
                user_id=user.id,
                expires_at=exp_dt,
            )
        )
    await record_audit_event(
        session,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
        action="auth.logout",
        target=user.id,
    )
    response.delete_cookie(key=get_settings().auth_cookie_name, path="/")
    return {"ok": True}


@router.post("/auth/change-password", response_model=LoginResponse)
async def change_password(
    body: ChangePasswordRequest,
    response: Response,
    user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
) -> LoginResponse:
    row = (
        await session.execute(select(User).where(User.id == user.id, User.org_id == user.org_id))
    ).scalar_one()
    if not verify_password(body.current_password, row.password_hash):
        raise HTTPException(
            status_code=status.HTTP_400_BAD_REQUEST,
            detail="Current password is incorrect",
        )
    row.password_hash = hash_password(body.new_password)
    if user.jti:
        exp_dt = datetime.fromtimestamp(user.exp, tz=UTC) if user.exp > 0 else datetime.now(UTC)
        session.add(
            RevokedToken(
                jti=user.jti,
                org_id=user.org_id,
                user_id=user.id,
                expires_at=exp_dt,
            )
        )
    await record_audit_event(
        session,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
        action="auth.password_changed",
        target=user.id,
    )
    new_token = create_access_token(
        user_id=row.id,
        org_id=row.org_id,
        entity_id=user.entity_id,
        email=row.email,
        role=row.role,
    )
    _set_session_cookie(response, new_token)
    return LoginResponse(access_token=new_token, user=UserResponse.model_validate(row))


@router.get("/auth/me", response_model=UserResponse)
async def me(
    user: AuthenticatedUser = Depends(get_current_user),
    session: AsyncSession = Depends(get_tenant_session),
) -> UserResponse:
    row = (
        await session.execute(select(User).where(User.id == user.id, User.org_id == user.org_id))
    ).scalar_one()
    return UserResponse.model_validate(row)


@router.get("/users", response_model=list[UserResponse])
async def list_users(
    user: AuthenticatedUser = Depends(require_role(Role.VIEWER)),
    session: AsyncSession = Depends(get_tenant_session),
) -> list[UserResponse]:
    rows = (
        (
            await session.execute(
                select(User).where(User.org_id == user.org_id).order_by(User.created_at)
            )
        )
        .scalars()
        .all()
    )
    return [UserResponse.model_validate(r) for r in rows]


@router.post("/users", response_model=UserResponse, status_code=status.HTTP_201_CREATED)
async def create_user(
    body: UserCreateRequest,
    user: AuthenticatedUser = Depends(require_role(Role.ADMIN)),
    session: AsyncSession = Depends(get_tenant_session),
) -> UserResponse:
    email = str(body.email).lower()
    if session.get_bind().dialect.name == "postgresql":
        exists = bool(
            (
                await session.execute(
                    text("SELECT sampati_check_email_exists(:email)"), {"email": email}
                )
            ).scalar_one()
        )
    else:
        exists = (
            await session.execute(select(User).where(User.email == email))
        ).scalar_one_or_none() is not None
    if exists:
        raise HTTPException(
            status_code=status.HTTP_409_CONFLICT,
            detail="A user with that email already exists",
        )
    new_user = User(
        org_id=user.org_id,
        default_entity_id=user.entity_id,
        email=email,
        full_name=body.full_name,
        password_hash=hash_password(body.password),
        role=body.role,
        is_active=True,
    )
    session.add(new_user)
    await session.flush()
    await record_audit_event(
        session,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
        action="user.created",
        target=new_user.id,
        metadata={"email": new_user.email, "role": new_user.role},
    )
    return UserResponse.model_validate(new_user)


@router.patch("/users/{user_id}", response_model=UserResponse)
async def update_user(
    user_id: str,
    body: UserUpdateRequest,
    user: AuthenticatedUser = Depends(require_role(Role.ADMIN)),
    session: AsyncSession = Depends(get_tenant_session),
) -> UserResponse:
    target = (
        await session.execute(select(User).where(User.id == user_id, User.org_id == user.org_id))
    ).scalar_one_or_none()
    if target is None:
        raise HTTPException(status_code=404, detail="User not found")

    next_role = body.role if body.role is not None else target.role
    next_active = body.is_active if body.is_active is not None else target.is_active

    if (
        target.role == Role.ADMIN.value
        and target.is_active
        and (next_role != Role.ADMIN.value or not next_active)
    ):
        active_admins = (
            await session.execute(
                select(func.count(User.id)).where(
                    User.org_id == user.org_id,
                    User.role == Role.ADMIN.value,
                    User.is_active.is_(True),
                )
            )
        ).scalar_one()
        if active_admins <= 1:
            raise HTTPException(
                status_code=status.HTTP_400_BAD_REQUEST,
                detail="Cannot demote or deactivate the last active admin",
            )

    if body.full_name is not None:
        target.full_name = body.full_name
    target.role = next_role
    target.is_active = next_active
    await session.flush()

    await record_audit_event(
        session,
        org_id=user.org_id,
        entity_id=user.entity_id,
        actor=user.email,
        action="user.updated",
        target=target.id,
        metadata={"role": target.role, "is_active": target.is_active},
    )
    return UserResponse.model_validate(target)
