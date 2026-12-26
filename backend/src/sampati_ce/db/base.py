"""SQLAlchemy declarative base and portable PostgreSQL-first column types."""

from __future__ import annotations

import uuid
from datetime import UTC, datetime

from sqlalchemy import JSON, DateTime, String, func
from sqlalchemy.dialects.postgresql import JSONB
from sqlalchemy.orm import DeclarativeBase, Mapped, mapped_column

# Uses native JSONB on PostgreSQL and standard JSON on SQLite unit-test runs.
JSONType = JSON().with_variant(JSONB(), "postgresql")


def new_uuid_str() -> str:
    return str(uuid.uuid4())


def utc_now() -> datetime:
    return datetime.now(UTC)


class Base(DeclarativeBase):
    """Root declarative base for all Sampati CE models."""


class IDMixin:
    id: Mapped[str] = mapped_column(String(36), primary_key=True, default=new_uuid_str)


class CreatedAtMixin:
    created_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), nullable=False, default=utc_now, server_default=func.now()
    )


class TimestampMixin(CreatedAtMixin):
    updated_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True),
        nullable=False,
        default=utc_now,
        onupdate=utc_now,
        server_default=func.now(),
    )
