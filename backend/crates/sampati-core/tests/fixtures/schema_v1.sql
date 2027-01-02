-- Authentic historical SQLite schema fixture: v1 (before integration_v2 and common controls)
-- Source Git commit: 58eda0013210454764ed5f057808e667371be529
-- Generated verbatim from schema.sql at that revision.

-- Embedded local SQLite schema for Sampati Community Edition
-- Mirrors the 16-table multi-tenant & immutable data model with WAL and immutability triggers.

CREATE TABLE IF NOT EXISTS organizations (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    slug TEXT NOT NULL UNIQUE,
    plan TEXT NOT NULL DEFAULT 'community',
    edition TEXT NOT NULL DEFAULT 'ce',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS entities (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    slug TEXT NOT NULL,
    industry TEXT NOT NULL DEFAULT 'Technology',
    country TEXT NOT NULL DEFAULT 'IN',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(org_id, slug)
);
CREATE INDEX IF NOT EXISTS ix_entities_org_id ON entities(org_id);

CREATE TABLE IF NOT EXISTS users (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    default_entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
    email TEXT NOT NULL UNIQUE,
    full_name TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    role TEXT NOT NULL DEFAULT 'viewer',
    is_active INTEGER NOT NULL DEFAULT 1,
    sso_subject TEXT,
    last_login_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_users_org_id ON users(org_id);

CREATE TABLE IF NOT EXISTS encrypted_secrets (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
    key_version TEXT NOT NULL,
    ciphertext TEXT NOT NULL,
    rotated_at TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_encrypted_secrets_tenant ON encrypted_secrets(org_id, entity_id);

CREATE TABLE IF NOT EXISTS plugin_instances (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
    plugin_id TEXT NOT NULL,
    plugin_version TEXT NOT NULL,
    display_name TEXT NOT NULL,
    config TEXT NOT NULL DEFAULT '{}',
    secret_refs TEXT NOT NULL DEFAULT '{}',
    schedule_cron TEXT,
    status TEXT NOT NULL DEFAULT 'configured',
    last_error TEXT,
    last_health_check_at TEXT,
    last_collected_at TEXT,
    enabled INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_plugin_instances_tenant ON plugin_instances(org_id, entity_id);
CREATE INDEX IF NOT EXISTS ix_plugin_instances_plugin_id ON plugin_instances(plugin_id);

-- Immutable append-only evidence table (no ON DELETE SET NULL FK so PluginInstance deletes never trigger UPDATE).
CREATE TABLE IF NOT EXISTS evidence (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
    plugin_instance_id TEXT,
    schema_version TEXT NOT NULL DEFAULT '1.0.0',
    source_plugin_id TEXT NOT NULL,
    evidence_type TEXT NOT NULL,
    resource_id TEXT NOT NULL,
    resource_name TEXT NOT NULL,
    collection_status TEXT NOT NULL DEFAULT 'complete',
    collection_error TEXT,
    raw TEXT NOT NULL DEFAULT '{}',
    normalized TEXT NOT NULL DEFAULT '{}',
    content_hash TEXT NOT NULL,
    supersedes_id TEXT REFERENCES evidence(id) ON DELETE SET NULL,
    collected_at TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_evidence_tenant_type ON evidence(org_id, entity_id, evidence_type);
CREATE INDEX IF NOT EXISTS ix_evidence_resource ON evidence(org_id, entity_id, resource_id);
CREATE INDEX IF NOT EXISTS ix_evidence_collected_at ON evidence(collected_at);

CREATE TRIGGER IF NOT EXISTS trg_evidence_no_update
BEFORE UPDATE ON evidence
BEGIN
    SELECT RAISE(ABORT, 'evidence table is immutable and append-only');
END;

CREATE TRIGGER IF NOT EXISTS trg_evidence_no_delete
BEFORE DELETE ON evidence
BEGIN
    SELECT RAISE(ABORT, 'evidence table is immutable and append-only');
END;

CREATE TABLE IF NOT EXISTS manual_evidence_uploads (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
    control_id TEXT NOT NULL,
    title TEXT NOT NULL,
    document_ref TEXT NOT NULL,
    file_type TEXT NOT NULL DEFAULT 'pdf',
    summary TEXT NOT NULL DEFAULT '',
    content_hash TEXT NOT NULL,
    submitted_by TEXT NOT NULL,
    expires_at TEXT,
    storage_key TEXT,
    original_filename TEXT,
    mime_type TEXT,
    size_bytes INTEGER,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_manual_evidence_tenant_control ON manual_evidence_uploads(org_id, entity_id, control_id);

CREATE TABLE IF NOT EXISTS controls (
    id TEXT PRIMARY KEY,
    plugin_id TEXT NOT NULL,
    control_id TEXT NOT NULL,
    framework TEXT NOT NULL,
    framework_version TEXT NOT NULL,
    title TEXT NOT NULL,
    description TEXT NOT NULL,
    category TEXT NOT NULL DEFAULT 'general',
    severity TEXT NOT NULL DEFAULT 'medium',
    requires TEXT NOT NULL DEFAULT '[]',
    max_evidence_age_hours INTEGER NOT NULL DEFAULT 168,
    rule TEXT NOT NULL DEFAULT '{}',
    manual_evidence TEXT,
    citations TEXT NOT NULL DEFAULT '[]',
    remediation TEXT NOT NULL,
    owner_role_hint TEXT NOT NULL DEFAULT 'admin',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(framework, framework_version, control_id)
);
CREATE INDEX IF NOT EXISTS ix_controls_framework ON controls(framework);

CREATE TABLE IF NOT EXISTS findings (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
    framework TEXT NOT NULL,
    framework_version TEXT NOT NULL,
    control_id TEXT NOT NULL,
    control_title TEXT NOT NULL,
    severity TEXT NOT NULL,
    resource_id TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'unknown',
    reason TEXT NOT NULL,
    remediation TEXT NOT NULL,
    evidence_ids TEXT NOT NULL DEFAULT '[]',
    details TEXT NOT NULL DEFAULT '{}',
    owner_user_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    triage_note TEXT NOT NULL DEFAULT '',
    first_seen TEXT NOT NULL,
    last_seen TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(org_id, entity_id, framework, control_id, resource_id)
);
CREATE INDEX IF NOT EXISTS ix_findings_tenant_status ON findings(org_id, entity_id, status);
CREATE INDEX IF NOT EXISTS ix_findings_tenant_framework ON findings(org_id, entity_id, framework);

CREATE TABLE IF NOT EXISTS finding_history (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
    finding_id TEXT NOT NULL REFERENCES findings(id) ON DELETE CASCADE,
    previous_status TEXT,
    new_status TEXT NOT NULL,
    reason TEXT NOT NULL,
    evidence_ids TEXT NOT NULL DEFAULT '[]',
    actor_id TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_finding_history_finding ON finding_history(org_id, entity_id, finding_id);

-- Daily per-framework posture, written after each evaluation. One row per tenant,
-- framework and UTC day; a later evaluation on the same day replaces the row.
CREATE TABLE IF NOT EXISTS posture_snapshots (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
    snapshot_date TEXT NOT NULL,
    framework TEXT NOT NULL,
    framework_version TEXT NOT NULL,
    control_count INTEGER NOT NULL DEFAULT 0,
    pass_count INTEGER NOT NULL DEFAULT 0,
    fail_count INTEGER NOT NULL DEFAULT 0,
    partial_count INTEGER NOT NULL DEFAULT 0,
    unknown_count INTEGER NOT NULL DEFAULT 0,
    posture_score REAL NOT NULL DEFAULT 0,
    recorded_at TEXT NOT NULL,
    UNIQUE(org_id, entity_id, framework, framework_version, snapshot_date)
);
CREATE INDEX IF NOT EXISTS ix_posture_snapshots_tenant_date ON posture_snapshots(org_id, entity_id, snapshot_date);

CREATE TABLE IF NOT EXISTS audit_events (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    entity_id TEXT,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    target TEXT NOT NULL,
    metadata_json TEXT NOT NULL DEFAULT '{}',
    at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_audit_events_org_at ON audit_events(org_id, at);
CREATE INDEX IF NOT EXISTS ix_audit_events_action ON audit_events(action);

CREATE TRIGGER IF NOT EXISTS trg_audit_events_no_update
BEFORE UPDATE ON audit_events
BEGIN
    SELECT RAISE(ABORT, 'audit_events table is immutable and append-only');
END;

CREATE TRIGGER IF NOT EXISTS trg_audit_events_no_delete
BEFORE DELETE ON audit_events
BEGIN
    SELECT RAISE(ABORT, 'audit_events table is immutable and append-only');
END;

CREATE TABLE IF NOT EXISTS exports (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
    scope TEXT NOT NULL DEFAULT '{}',
    format TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'ready',
    created_by TEXT NOT NULL,
    checksum TEXT NOT NULL,
    row_count INTEGER NOT NULL DEFAULT 0,
    content TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_exports_tenant ON exports(org_id, entity_id);

CREATE TABLE IF NOT EXISTS job_runs (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
    job_type TEXT NOT NULL,
    target_id TEXT,
    idempotency_key TEXT NOT NULL UNIQUE,
    status TEXT NOT NULL DEFAULT 'queued',
    attempts INTEGER NOT NULL DEFAULT 0,
    result_summary TEXT NOT NULL DEFAULT '{}',
    error_message TEXT,
    started_at TEXT,
    finished_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_job_runs_tenant_status ON job_runs(org_id, entity_id, status);

CREATE TABLE IF NOT EXISTS framework_chunks (
    id TEXT PRIMARY KEY,
    framework TEXT NOT NULL,
    source TEXT NOT NULL,
    clause TEXT NOT NULL,
    text TEXT NOT NULL,
    embedding_json TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_framework_chunks_framework ON framework_chunks(framework);

CREATE TABLE IF NOT EXISTS revoked_tokens (
    jti TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at TEXT NOT NULL,
    revoked_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_revoked_tokens_org_id ON revoked_tokens(org_id);
CREATE INDEX IF NOT EXISTS ix_revoked_tokens_expires_at ON revoked_tokens(expires_at);

CREATE TABLE IF NOT EXISTS ai_provider_configs (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL UNIQUE REFERENCES organizations(id) ON DELETE CASCADE,
    provider TEXT NOT NULL DEFAULT 'none',
    model TEXT NOT NULL DEFAULT '',
    base_url TEXT NOT NULL DEFAULT '',
    api_key_secret_id TEXT REFERENCES encrypted_secrets(id) ON DELETE SET NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS installed_plugins (
    plugin_id TEXT PRIMARY KEY,
    plugin_type TEXT NOT NULL,
    dir_name TEXT NOT NULL UNIQUE,
    source TEXT NOT NULL DEFAULT 'filesystem',
    enabled INTEGER NOT NULL DEFAULT 1,
    version TEXT NOT NULL,
    name TEXT NOT NULL,
    installed_by TEXT NOT NULL,
    installed_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    repository_url TEXT,
    commit_sha TEXT,
    artifact_sha256 TEXT,
    manifest_sha256 TEXT,
    verified_by TEXT,
    verified_at TEXT
);

PRAGMA user_version = 1;
