"""FastAPI REST API DTOs for /v1 OpenAPI contract."""

from __future__ import annotations

from datetime import datetime
from typing import Any, Literal

from pydantic import BaseModel, ConfigDict, EmailStr, Field


class BootstrapRequest(BaseModel):
    org_name: str = Field(..., min_length=2, max_length=200)
    entity_name: str = Field(..., min_length=2, max_length=200)
    industry: str = Field(..., min_length=2, max_length=100)
    admin_email: EmailStr
    admin_name: str = Field(..., min_length=2, max_length=200)
    admin_password: str = Field(..., min_length=10, max_length=200)


class LoginRequest(BaseModel):
    email: EmailStr
    password: str = Field(..., min_length=1, max_length=200)


class UserCreateRequest(BaseModel):
    email: EmailStr
    full_name: str = Field(..., min_length=2, max_length=200)
    password: str = Field(..., min_length=10, max_length=200)
    role: Literal["admin", "editor", "viewer"] = "viewer"


class UserUpdateRequest(BaseModel):
    role: Literal["admin", "editor", "viewer"] | None = None
    is_active: bool | None = None
    full_name: str | None = Field(default=None, min_length=2, max_length=200)


class ChangePasswordRequest(BaseModel):
    current_password: str = Field(..., min_length=1, max_length=200)
    new_password: str = Field(..., min_length=10, max_length=200)


class UserResponse(BaseModel):
    model_config = ConfigDict(from_attributes=True)

    id: str
    org_id: str
    default_entity_id: str
    email: str
    full_name: str
    role: str
    is_active: bool
    last_login_at: datetime | None = None
    created_at: datetime


class AuthStatusResponse(BaseModel):
    bootstrapped: bool
    edition: str = "community"


class LoginResponse(BaseModel):
    access_token: str
    token_type: str = "bearer"  # noqa: S105
    user: UserResponse


class FrameworkSummary(BaseModel):
    framework: str
    framework_version: str
    control_count: int
    pass_count: int
    fail_count: int
    partial_count: int
    unknown_count: int
    posture_score: float


class OverviewResponse(BaseModel):
    organization_name: str
    entity_name: str
    edition: str
    overall_posture_score: float
    total_controls: int
    total_findings: int
    status_counts: dict[str, int]
    severity_counts: dict[str, int]
    plugin_counts: dict[str, int]
    frameworks: list[FrameworkSummary]
    recent_audit_events: list[AuditEventResponse]


class ControlResponse(BaseModel):
    model_config = ConfigDict(from_attributes=True)

    id: str
    plugin_id: str
    control_id: str
    framework: str
    framework_version: str
    title: str
    description: str
    category: str
    severity: str
    requires: list[str]
    max_evidence_age_hours: int
    rule: dict[str, Any]
    manual_evidence: dict[str, Any] | None
    citations: list[dict[str, Any]]
    remediation: str
    owner_role_hint: str


class PluginInstanceCreateRequest(BaseModel):
    plugin_id: str = Field(..., min_length=3, max_length=128)
    display_name: str = Field(..., min_length=2, max_length=200)
    config: dict[str, Any] = Field(default_factory=dict)
    secrets: dict[str, str] = Field(default_factory=dict)
    schedule_cron: str | None = Field(default=None, max_length=64)
    enabled: bool = True


class PluginInstanceUpdateRequest(BaseModel):
    display_name: str | None = Field(default=None, min_length=2, max_length=200)
    config: dict[str, Any] | None = None
    schedule_cron: str | None = Field(default=None, max_length=64)
    enabled: bool | None = None


class SecretRotateRequest(BaseModel):
    field_name: str = Field(..., min_length=1, max_length=64)
    new_value: str = Field(..., min_length=1, max_length=4000)


class PluginInstanceResponse(BaseModel):
    id: str
    org_id: str
    entity_id: str
    plugin_id: str
    plugin_version: str
    display_name: str
    config: dict[str, Any]
    configured_secret_fields: list[str]
    schedule_cron: str | None
    status: str
    last_error: str | None
    last_health_check_at: datetime | None
    last_collected_at: datetime | None
    enabled: bool
    created_at: datetime
    updated_at: datetime


class HealthTestResponse(BaseModel):
    ok: bool
    message: str
    details: dict[str, Any]


class CollectTriggerResponse(BaseModel):
    job_run_id: str
    status: str
    mode: str
    summary: dict[str, Any]


class EvidenceResponse(BaseModel):
    model_config = ConfigDict(from_attributes=True)

    id: str
    org_id: str
    entity_id: str
    plugin_instance_id: str | None
    schema_version: str
    source_plugin_id: str
    evidence_type: str
    resource_id: str
    resource_name: str
    collection_status: str
    collection_error: str | None
    raw: dict[str, Any]
    normalized: dict[str, Any]
    content_hash: str
    supersedes_id: str | None
    collected_at: datetime


class ManualEvidenceCreateRequest(BaseModel):
    control_id: str = Field(..., min_length=2, max_length=64)
    title: str = Field(..., min_length=3, max_length=200)
    document_ref: str = Field(..., min_length=3, max_length=500)
    file_type: str = Field(default="pdf", min_length=2, max_length=32)
    summary: str = Field(default="", max_length=2000)
    expires_at: datetime | None = None


class ManualEvidenceResponse(BaseModel):
    model_config = ConfigDict(from_attributes=True)

    id: str
    control_id: str
    title: str
    document_ref: str
    file_type: str
    summary: str
    content_hash: str
    submitted_by: str
    expires_at: datetime | None
    storage_key: str | None = None
    original_filename: str | None = None
    mime_type: str | None = None
    size_bytes: int | None = None
    created_at: datetime


class FindingHistoryResponse(BaseModel):
    model_config = ConfigDict(from_attributes=True)

    id: str
    previous_status: str | None
    new_status: str
    reason: str
    evidence_ids: list[str]
    actor_id: str | None
    created_at: datetime


class FindingResponse(BaseModel):
    model_config = ConfigDict(from_attributes=True)

    id: str
    org_id: str
    entity_id: str
    framework: str
    framework_version: str
    control_id: str
    control_title: str
    severity: str
    resource_id: str
    status: str
    reason: str
    remediation: str
    evidence_ids: list[str]
    details: dict[str, Any]
    owner_user_id: str | None
    triage_note: str
    first_seen: datetime
    last_seen: datetime


class FindingDetailResponse(FindingResponse):
    history: list[FindingHistoryResponse] = Field(default_factory=list)
    evidence: list[EvidenceResponse] = Field(default_factory=list)
    citations: list[dict[str, Any]] = Field(default_factory=list)


class FindingUpdateRequest(BaseModel):
    owner_user_id: str | None = None
    triage_note: str | None = Field(default=None, max_length=2000)


class ExportCreateRequest(BaseModel):
    format: Literal["csv", "json"] = "json"
    framework: str | None = None
    status: str | None = None


class ExportResponse(BaseModel):
    model_config = ConfigDict(from_attributes=True)

    id: str
    scope: dict[str, Any]
    format: str
    status: str
    created_by: str
    checksum: str
    row_count: int
    created_at: datetime


class JobRunResponse(BaseModel):
    model_config = ConfigDict(from_attributes=True)

    id: str
    job_type: str
    target_id: str | None
    idempotency_key: str
    status: str
    attempts: int
    result_summary: dict[str, Any]
    error_message: str | None
    started_at: datetime | None
    finished_at: datetime | None
    created_at: datetime


class AuditEventResponse(BaseModel):
    model_config = ConfigDict(from_attributes=True)

    id: str
    org_id: str
    entity_id: str | None
    actor: str
    action: str
    target: str
    metadata_json: dict[str, Any]
    at: datetime


class AIStatusResponse(BaseModel):
    configured: bool
    source: str = "env"
    provider: str
    model: str
    base_url: str = ""
    has_api_key: bool = False
    enabled: bool = False
    assistive_only: bool = True
    local_model_supported: bool = True


class AIConfigUpdateRequest(BaseModel):
    provider: Literal["none", "openai", "anthropic", "ollama"]
    model: str = Field(default="", max_length=120)
    base_url: str = Field(default="", max_length=300)
    api_key: str | None = Field(default=None, max_length=4000)
    enabled: bool = True


class RedactPreviewRequest(BaseModel):
    text: str = Field(..., min_length=1, max_length=10000)


class RedactPreviewResponse(BaseModel):
    redacted_text: str
    counts: dict[str, int]


class SuggestMappingsRequest(BaseModel):
    policy_text: str = Field(..., min_length=5, max_length=10000)
    framework: str | None = None
    limit: int = Field(default=5, ge=1, le=20)


OverviewResponse.model_rebuild()
