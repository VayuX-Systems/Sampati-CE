"""Core relational + JSONB data model (Slide 13 + Slide 14 multi-tenant & immutable)."""

from __future__ import annotations

from datetime import datetime
from typing import Any

from sqlalchemy import (
    Boolean,
    DateTime,
    ForeignKey,
    Index,
    Integer,
    String,
    Text,
    UniqueConstraint,
)
from sqlalchemy.orm import Mapped, mapped_column

from sampati_ce.db.base import Base, CreatedAtMixin, IDMixin, JSONType, TimestampMixin, utc_now


class Organization(IDMixin, TimestampMixin, Base):
    """Top-level tenant (single org in CE UX; multi-entity ready for EE)."""

    __tablename__ = "organizations"

    name: Mapped[str] = mapped_column(String(200), nullable=False)
    slug: Mapped[str] = mapped_column(String(100), nullable=False, unique=True)
    plan: Mapped[str] = mapped_column(String(40), nullable=False, default="community")
    edition: Mapped[str] = mapped_column(String(20), nullable=False, default="ce")


class Entity(IDMixin, TimestampMixin, Base):
    """One business unit / legal entity being assessed (e.g., an MSME)."""

    __tablename__ = "entities"
    __table_args__ = (
        UniqueConstraint("org_id", "slug", name="uq_entities_org_slug"),
        Index("ix_entities_org_id", "org_id"),
    )

    org_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("organizations.id", ondelete="CASCADE"), nullable=False
    )
    name: Mapped[str] = mapped_column(String(200), nullable=False)
    slug: Mapped[str] = mapped_column(String(100), nullable=False)
    industry: Mapped[str] = mapped_column(String(100), nullable=False, default="Technology")
    country: Mapped[str] = mapped_column(String(10), nullable=False, default="IN")


class User(IDMixin, TimestampMixin, Base):
    """Local user account (CE basic roles: admin, editor, viewer)."""

    __tablename__ = "users"
    __table_args__ = (
        UniqueConstraint("email", name="uq_users_email"),
        Index("ix_users_org_id", "org_id"),
    )

    org_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("organizations.id", ondelete="CASCADE"), nullable=False
    )
    default_entity_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("entities.id", ondelete="CASCADE"), nullable=False
    )
    email: Mapped[str] = mapped_column(String(255), nullable=False)
    full_name: Mapped[str] = mapped_column(String(200), nullable=False)
    password_hash: Mapped[str] = mapped_column(String(512), nullable=False)
    role: Mapped[str] = mapped_column(String(32), nullable=False, default="viewer")
    is_active: Mapped[bool] = mapped_column(Boolean, nullable=False, default=True)
    sso_subject: Mapped[str | None] = mapped_column(String(255), nullable=True)  # EE placeholder
    last_login_at: Mapped[datetime | None] = mapped_column(DateTime(timezone=True), nullable=True)


class EncryptedSecret(IDMixin, TimestampMixin, Base):
    """Encrypted credential record stored separately from PluginInstance config."""

    __tablename__ = "encrypted_secrets"
    __table_args__ = (Index("ix_encrypted_secrets_tenant", "org_id", "entity_id"),)

    org_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("organizations.id", ondelete="CASCADE"), nullable=False
    )
    entity_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("entities.id", ondelete="CASCADE"), nullable=False
    )
    key_version: Mapped[str] = mapped_column(String(64), nullable=False, default="fernet-v1")
    ciphertext: Mapped[str] = mapped_column(Text, nullable=False)
    rotated_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), nullable=False, default=utc_now
    )


class PluginInstance(IDMixin, TimestampMixin, Base):
    """Configured connection to a platform plugin (secrets referenced by ID only)."""

    __tablename__ = "plugin_instances"
    __table_args__ = (
        Index("ix_plugin_instances_tenant", "org_id", "entity_id"),
        Index("ix_plugin_instances_plugin_id", "plugin_id"),
    )

    org_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("organizations.id", ondelete="CASCADE"), nullable=False
    )
    entity_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("entities.id", ondelete="CASCADE"), nullable=False
    )
    plugin_id: Mapped[str] = mapped_column(String(128), nullable=False)
    plugin_version: Mapped[str] = mapped_column(String(64), nullable=False)
    display_name: Mapped[str] = mapped_column(String(200), nullable=False)
    # Non-secret config only; secret fields stored in secret_refs -> EncryptedSecret.id
    config: Mapped[dict[str, Any]] = mapped_column(JSONType, nullable=False, default=dict)
    secret_refs: Mapped[dict[str, str]] = mapped_column(JSONType, nullable=False, default=dict)
    schedule_cron: Mapped[str | None] = mapped_column(String(64), nullable=True)
    status: Mapped[str] = mapped_column(String(32), nullable=False, default="configured")
    last_error: Mapped[str | None] = mapped_column(Text, nullable=True)
    last_health_check_at: Mapped[datetime | None] = mapped_column(
        DateTime(timezone=True), nullable=True
    )
    last_collected_at: Mapped[datetime | None] = mapped_column(
        DateTime(timezone=True), nullable=True
    )
    enabled: Mapped[bool] = mapped_column(Boolean, nullable=False, default=True)


class Evidence(IDMixin, CreatedAtMixin, Base):
    """Immutable evidence record: never updated or deleted, only superseded."""

    __tablename__ = "evidence"
    __table_args__ = (
        Index("ix_evidence_tenant_type", "org_id", "entity_id", "evidence_type"),
        Index("ix_evidence_resource", "org_id", "entity_id", "resource_id"),
        Index("ix_evidence_collected_at", "collected_at"),
    )

    org_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("organizations.id", ondelete="CASCADE"), nullable=False
    )
    entity_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("entities.id", ondelete="CASCADE"), nullable=False
    )
    # Kept as an immutable reference ID (no FK ON DELETE SET NULL) so removing a
    # PluginInstance never triggers an UPDATE on the append-only evidence table.
    plugin_instance_id: Mapped[str | None] = mapped_column(String(36), nullable=True)
    schema_version: Mapped[str] = mapped_column(String(32), nullable=False, default="1.0.0")
    source_plugin_id: Mapped[str] = mapped_column(String(128), nullable=False)
    evidence_type: Mapped[str] = mapped_column(String(128), nullable=False)
    resource_id: Mapped[str] = mapped_column(String(256), nullable=False)
    resource_name: Mapped[str] = mapped_column(String(256), nullable=False)
    collection_status: Mapped[str] = mapped_column(String(32), nullable=False, default="complete")
    collection_error: Mapped[str | None] = mapped_column(Text, nullable=True)
    raw: Mapped[dict[str, Any]] = mapped_column(JSONType, nullable=False, default=dict)
    normalized: Mapped[dict[str, Any]] = mapped_column(JSONType, nullable=False, default=dict)
    content_hash: Mapped[str] = mapped_column(String(64), nullable=False)
    supersedes_id: Mapped[str | None] = mapped_column(
        String(36), ForeignKey("evidence.id", ondelete="SET NULL"), nullable=True
    )
    collected_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), nullable=False, default=utc_now
    )


class ManualEvidenceUpload(IDMixin, CreatedAtMixin, Base):
    """Policy/document attestation uploaded for manual-evidence controls."""

    __tablename__ = "manual_evidence_uploads"
    __table_args__ = (
        Index("ix_manual_evidence_tenant_control", "org_id", "entity_id", "control_id"),
    )

    org_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("organizations.id", ondelete="CASCADE"), nullable=False
    )
    entity_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("entities.id", ondelete="CASCADE"), nullable=False
    )
    control_id: Mapped[str] = mapped_column(String(64), nullable=False)
    title: Mapped[str] = mapped_column(String(200), nullable=False)
    document_ref: Mapped[str] = mapped_column(String(500), nullable=False)
    file_type: Mapped[str] = mapped_column(String(32), nullable=False, default="pdf")
    summary: Mapped[str] = mapped_column(Text, nullable=False, default="")
    content_hash: Mapped[str] = mapped_column(String(64), nullable=False)
    submitted_by: Mapped[str] = mapped_column(String(36), nullable=False)
    expires_at: Mapped[datetime | None] = mapped_column(DateTime(timezone=True), nullable=True)
    storage_key: Mapped[str | None] = mapped_column(String(500), nullable=True)
    original_filename: Mapped[str | None] = mapped_column(String(255), nullable=True)
    mime_type: Mapped[str | None] = mapped_column(String(120), nullable=True)
    size_bytes: Mapped[int | None] = mapped_column(Integer, nullable=True)


class Control(IDMixin, TimestampMixin, Base):
    """Read-only control snapshot synced from installed compliance plugins."""

    __tablename__ = "controls"
    __table_args__ = (
        UniqueConstraint("framework", "framework_version", "control_id", name="uq_control_ver"),
        Index("ix_controls_framework", "framework"),
    )

    plugin_id: Mapped[str] = mapped_column(String(128), nullable=False)
    control_id: Mapped[str] = mapped_column(String(64), nullable=False)
    framework: Mapped[str] = mapped_column(String(64), nullable=False)
    framework_version: Mapped[str] = mapped_column(String(64), nullable=False)
    title: Mapped[str] = mapped_column(String(200), nullable=False)
    description: Mapped[str] = mapped_column(Text, nullable=False)
    category: Mapped[str] = mapped_column(String(100), nullable=False, default="general")
    severity: Mapped[str] = mapped_column(String(32), nullable=False, default="medium")
    requires: Mapped[list[str]] = mapped_column(JSONType, nullable=False, default=list)
    max_evidence_age_hours: Mapped[int] = mapped_column(Integer, nullable=False, default=168)
    rule: Mapped[dict[str, Any]] = mapped_column(JSONType, nullable=False, default=dict)
    manual_evidence: Mapped[dict[str, Any] | None] = mapped_column(JSONType, nullable=True)
    citations: Mapped[list[dict[str, Any]]] = mapped_column(JSONType, nullable=False, default=list)
    remediation: Mapped[str] = mapped_column(Text, nullable=False)
    owner_role_hint: Mapped[str] = mapped_column(String(64), nullable=False, default="admin")


class Finding(IDMixin, TimestampMixin, Base):
    """Current evaluation state of (entity, control, resource)."""

    __tablename__ = "findings"
    __table_args__ = (
        UniqueConstraint(
            "org_id",
            "entity_id",
            "framework",
            "control_id",
            "resource_id",
            name="uq_finding_target",
        ),
        Index("ix_findings_tenant_status", "org_id", "entity_id", "status"),
        Index("ix_findings_tenant_framework", "org_id", "entity_id", "framework"),
    )

    org_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("organizations.id", ondelete="CASCADE"), nullable=False
    )
    entity_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("entities.id", ondelete="CASCADE"), nullable=False
    )
    framework: Mapped[str] = mapped_column(String(64), nullable=False)
    framework_version: Mapped[str] = mapped_column(String(64), nullable=False)
    control_id: Mapped[str] = mapped_column(String(64), nullable=False)
    control_title: Mapped[str] = mapped_column(String(200), nullable=False)
    severity: Mapped[str] = mapped_column(String(32), nullable=False)
    resource_id: Mapped[str] = mapped_column(String(256), nullable=False)
    status: Mapped[str] = mapped_column(String(32), nullable=False, default="unknown")
    reason: Mapped[str] = mapped_column(Text, nullable=False)
    remediation: Mapped[str] = mapped_column(Text, nullable=False)
    evidence_ids: Mapped[list[str]] = mapped_column(JSONType, nullable=False, default=list)
    details: Mapped[dict[str, Any]] = mapped_column(JSONType, nullable=False, default=dict)
    owner_user_id: Mapped[str | None] = mapped_column(
        String(36), ForeignKey("users.id", ondelete="SET NULL"), nullable=True
    )
    triage_note: Mapped[str] = mapped_column(Text, nullable=False, default="")
    first_seen: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), nullable=False, default=utc_now
    )
    last_seen: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), nullable=False, default=utc_now
    )


class FindingHistory(IDMixin, CreatedAtMixin, Base):
    """Immutable status/triage transition history for every finding."""

    __tablename__ = "finding_history"
    __table_args__ = (Index("ix_finding_history_finding", "org_id", "entity_id", "finding_id"),)

    org_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("organizations.id", ondelete="CASCADE"), nullable=False
    )
    entity_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("entities.id", ondelete="CASCADE"), nullable=False
    )
    finding_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("findings.id", ondelete="CASCADE"), nullable=False
    )
    previous_status: Mapped[str | None] = mapped_column(String(32), nullable=True)
    new_status: Mapped[str] = mapped_column(String(32), nullable=False)
    reason: Mapped[str] = mapped_column(Text, nullable=False)
    evidence_ids: Mapped[list[str]] = mapped_column(JSONType, nullable=False, default=list)
    actor_id: Mapped[str | None] = mapped_column(String(64), nullable=True)


class AuditEvent(IDMixin, Base):
    """Append-only audit trail (PostgreSQL triggers reject UPDATE and DELETE)."""

    __tablename__ = "audit_events"
    __table_args__ = (
        Index("ix_audit_events_org_at", "org_id", "at"),
        Index("ix_audit_events_action", "action"),
    )

    org_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("organizations.id", ondelete="CASCADE"), nullable=False
    )
    entity_id: Mapped[str | None] = mapped_column(String(36), nullable=True)
    actor: Mapped[str] = mapped_column(String(200), nullable=False)
    action: Mapped[str] = mapped_column(String(120), nullable=False)
    target: Mapped[str] = mapped_column(String(255), nullable=False)
    metadata_json: Mapped[dict[str, Any]] = mapped_column(JSONType, nullable=False, default=dict)
    at: Mapped[datetime] = mapped_column(DateTime(timezone=True), nullable=False, default=utc_now)


class Export(IDMixin, CreatedAtMixin, Base):
    """Generated CSV/JSON export artifact with SHA-256 checksum."""

    __tablename__ = "exports"
    __table_args__ = (Index("ix_exports_tenant", "org_id", "entity_id"),)

    org_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("organizations.id", ondelete="CASCADE"), nullable=False
    )
    entity_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("entities.id", ondelete="CASCADE"), nullable=False
    )
    scope: Mapped[dict[str, Any]] = mapped_column(JSONType, nullable=False, default=dict)
    format: Mapped[str] = mapped_column(String(16), nullable=False)
    status: Mapped[str] = mapped_column(String(32), nullable=False, default="ready")
    created_by: Mapped[str] = mapped_column(String(36), nullable=False)
    checksum: Mapped[str] = mapped_column(String(64), nullable=False)
    row_count: Mapped[int] = mapped_column(Integer, nullable=False, default=0)
    content: Mapped[str] = mapped_column(Text, nullable=False, default="")


class JobRun(IDMixin, TimestampMixin, Base):
    """Durable PostgreSQL tracking for background ARQ jobs."""

    __tablename__ = "job_runs"
    __table_args__ = (
        UniqueConstraint("idempotency_key", name="uq_job_runs_idempotency"),
        Index("ix_job_runs_tenant_status", "org_id", "entity_id", "status"),
    )

    org_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("organizations.id", ondelete="CASCADE"), nullable=False
    )
    entity_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("entities.id", ondelete="CASCADE"), nullable=False
    )
    job_type: Mapped[str] = mapped_column(String(64), nullable=False)
    target_id: Mapped[str | None] = mapped_column(String(64), nullable=True)
    idempotency_key: Mapped[str] = mapped_column(String(200), nullable=False)
    status: Mapped[str] = mapped_column(String(32), nullable=False, default="queued")
    attempts: Mapped[int] = mapped_column(Integer, nullable=False, default=0)
    result_summary: Mapped[dict[str, Any]] = mapped_column(JSONType, nullable=False, default=dict)
    error_message: Mapped[str | None] = mapped_column(Text, nullable=True)
    started_at: Mapped[datetime | None] = mapped_column(DateTime(timezone=True), nullable=True)
    finished_at: Mapped[datetime | None] = mapped_column(DateTime(timezone=True), nullable=True)


class FrameworkChunk(IDMixin, CreatedAtMixin, Base):
    """Public law/framework clause excerpts indexed for citation-grounded AI Q&A."""

    __tablename__ = "framework_chunks"
    __table_args__ = (Index("ix_framework_chunks_framework", "framework"),)

    framework: Mapped[str] = mapped_column(String(64), nullable=False)
    source: Mapped[str] = mapped_column(String(200), nullable=False)
    clause: Mapped[str] = mapped_column(String(120), nullable=False)
    text: Mapped[str] = mapped_column(Text, nullable=False)
    embedding_json: Mapped[list[float] | None] = mapped_column(JSONType, nullable=True)


class RevokedToken(Base):
    """JWT revocation denylist ensuring logout and password changes invalidate active sessions."""

    __tablename__ = "revoked_tokens"
    __table_args__ = (
        Index("ix_revoked_tokens_org_id", "org_id"),
        Index("ix_revoked_tokens_expires_at", "expires_at"),
    )

    jti: Mapped[str] = mapped_column(String(64), primary_key=True)
    org_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("organizations.id", ondelete="CASCADE"), nullable=False
    )
    user_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("users.id", ondelete="CASCADE"), nullable=False
    )
    expires_at: Mapped[datetime] = mapped_column(DateTime(timezone=True), nullable=False)
    revoked_at: Mapped[datetime] = mapped_column(
        DateTime(timezone=True), nullable=False, default=utc_now
    )


class AIProviderConfig(IDMixin, TimestampMixin, Base):
    """Runtime BYOK AI configuration per org (API key stored in EncryptedSecret)."""

    __tablename__ = "ai_provider_configs"
    __table_args__ = (UniqueConstraint("org_id", name="uq_ai_provider_configs_org"),)

    org_id: Mapped[str] = mapped_column(
        String(36), ForeignKey("organizations.id", ondelete="CASCADE"), nullable=False
    )
    provider: Mapped[str] = mapped_column(String(32), nullable=False, default="none")
    model: Mapped[str] = mapped_column(String(120), nullable=False, default="")
    base_url: Mapped[str] = mapped_column(String(300), nullable=False, default="")
    api_key_secret_id: Mapped[str | None] = mapped_column(
        String(36), ForeignKey("encrypted_secrets.id", ondelete="SET NULL"), nullable=True
    )
    enabled: Mapped[bool] = mapped_column(Boolean, nullable=False, default=True)
