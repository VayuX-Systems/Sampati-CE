"""FastAPI application factory with security headers, CSRF origin check, and extension hooks."""

from __future__ import annotations

import uuid
from collections.abc import AsyncIterator
from contextlib import asynccontextmanager

from fastapi import FastAPI, Request, Response
from fastapi.middleware.cors import CORSMiddleware
from fastapi.responses import JSONResponse

from sampati_ce import __version__
from sampati_ce.ai.providers import build_llm_provider
from sampati_ce.api.routes import (
    ai,
    auth,
    evidence,
    exports,
    findings,
    frameworks,
    health,
    jobs,
    overview,
    plugins,
)
from sampati_ce.config import get_settings
from sampati_ce.core.crypto import CryptoService
from sampati_ce.core.extensions import AppExtensionHooks
from sampati_ce.core.plugin_loader import PluginRegistry, sync_compliance_plugins_to_db
from sampati_ce.core.rate_limit import SlidingWindowRateLimiter
from sampati_ce.core.storage import LocalFilesystemStorage, StorageBackend
from sampati_ce.db.session import get_session_factory
from sampati_ce.logging import configure_logging, get_logger
from sampati_ce.telemetry import metrics

log = get_logger(__name__)
MUTATING_METHODS = frozenset({"POST", "PUT", "PATCH", "DELETE"})


def create_app(
    *,
    registry: PluginRegistry | None = None,
    crypto: CryptoService | None = None,
    storage: StorageBackend | None = None,
    hooks: AppExtensionHooks | None = None,
    skip_db_sync: bool = False,
) -> FastAPI:
    settings = get_settings()
    configure_logging(settings.log_level)

    plugin_registry = registry or PluginRegistry()
    crypto_service = crypto or CryptoService(settings.encryption_key_list)
    storage_backend = storage or LocalFilesystemStorage(settings.storage_dir)
    login_limiter = SlidingWindowRateLimiter(
        max_requests=settings.login_rate_limit_max,
        window_seconds=settings.login_rate_limit_window_seconds,
    )
    ext_hooks = hooks or AppExtensionHooks()

    @asynccontextmanager
    async def lifespan(app: FastAPI) -> AsyncIterator[None]:
        if registry is None:
            plugin_registry.discover_entry_points()
        app.state.registry = plugin_registry
        app.state.crypto = crypto_service
        app.state.storage = storage_backend
        app.state.login_limiter = login_limiter
        app.state.llm_provider = build_llm_provider(settings)
        if not skip_db_sync:
            try:
                factory = get_session_factory()
                async with factory() as session, session.begin():
                    count = await sync_compliance_plugins_to_db(session, plugin_registry)
                    log.info("controls_synced", count=count)
            except Exception as exc:
                log.warning("startup_control_sync_skipped", error=str(exc))
        for callback in ext_hooks.startup_callbacks:
            await callback(app)
        yield

    app = FastAPI(
        title="Sampati Community Edition API",
        version=__version__,
        description=(
            "Open-core (AGPL-3.0) compliance automation API. "
            "Plugins perform collection and control definition; core never hard-codes a platform "
            "or law."
        ),
        lifespan=lifespan,
    )
    app.state.registry = plugin_registry
    app.state.crypto = crypto_service
    app.state.storage = storage_backend
    app.state.login_limiter = login_limiter

    allowed_origins = set(settings.cors_origin_list)

    app.add_middleware(
        CORSMiddleware,
        allow_origins=list(allowed_origins),
        allow_credentials=True,
        allow_methods=["GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"],
        allow_headers=["Authorization", "Content-Type", "X-Request-ID"],
    )

    @app.middleware("http")
    async def security_and_tracing_middleware(request: Request, call_next) -> Response:
        req_id = request.headers.get("X-Request-ID") or str(uuid.uuid4())

        # Origin-based CSRF protection for cookie-authenticated mutating requests
        if (
            settings.enforce_csrf_origin
            and request.method in MUTATING_METHODS
            and settings.auth_cookie_name in request.cookies
            and not request.headers.get("Authorization", "").lower().startswith("bearer ")
        ):
            origin = request.headers.get("Origin")
            if origin and origin not in allowed_origins:
                return JSONResponse(
                    status_code=403,
                    content={"detail": "Cross-origin cookie mutation blocked (CSRF protection)"},
                    headers={"X-Request-ID": req_id},
                )

        response: Response = await call_next(request)
        response.headers["X-Request-ID"] = req_id
        response.headers["X-Content-Type-Options"] = "nosniff"
        response.headers["X-Frame-Options"] = "DENY"
        response.headers["Referrer-Policy"] = "strict-origin-when-cross-origin"
        response.headers["Permissions-Policy"] = "geolocation=(), microphone=(), camera=()"
        response.headers["Content-Security-Policy"] = "default-src 'none'; frame-ancestors 'none'"
        if settings.auth_cookie_secure:
            response.headers["Strict-Transport-Security"] = "max-age=63072000; includeSubDomains"
        metrics.inc(
            "sampati_http_requests_total",
            method=request.method,
            status=str(response.status_code),
        )
        return response

    app.include_router(health.router)
    app.include_router(auth.router)
    app.include_router(overview.router)
    app.include_router(frameworks.router)
    app.include_router(plugins.router)
    app.include_router(evidence.router)
    app.include_router(findings.router)
    app.include_router(exports.router)
    app.include_router(jobs.router)
    app.include_router(ai.router)

    for router in ext_hooks.extra_routers:
        app.include_router(router)

    return app


app = create_app()
