"""Health, readiness, and Prometheus-compatible metrics routes."""

from __future__ import annotations

from fastapi import APIRouter, Response
from sqlalchemy import text

from sampati_ce.db.session import get_engine
from sampati_ce.telemetry import metrics

router = APIRouter(tags=["health"])


@router.get("/healthz")
async def healthz() -> dict[str, str]:
    return {"status": "ok", "service": "sampati-ce", "edition": "community"}


@router.get("/readyz")
async def readyz() -> dict[str, str]:
    engine = get_engine()
    async with engine.connect() as conn:
        await conn.execute(text("SELECT 1"))
    return {"status": "ready", "database": "ok"}


@router.get("/metrics")
async def get_metrics() -> Response:
    return Response(content=metrics.render_prometheus(), media_type="text/plain; version=0.0.4")
