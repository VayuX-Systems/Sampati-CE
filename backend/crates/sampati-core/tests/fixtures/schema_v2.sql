-- Authentic historical SQLite schema fixture: v2 (with integration_v2, before common controls)
-- Source Git commit: 18c03165dea7f89133bc43d27a6ab1b0aed55b04
-- Generated verbatim from schema.sql + integration_v2.sql at that revision.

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

-- Historical v2 migration: integration_v2.sql
CREATE TABLE api_keys (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES organizations(id),
    entity_id TEXT NOT NULL REFERENCES entities(id),
    name TEXT NOT NULL,
    secret_digest BLOB NOT NULL,
    scopes_json TEXT NOT NULL,
    expires_at TEXT,
    revoked_at TEXT,
    created_at TEXT NOT NULL,
    created_by TEXT NOT NULL
);
CREATE INDEX ix_api_keys_tenant ON api_keys(org_id, entity_id, created_at);

CREATE TABLE webhook_subscriptions (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES organizations(id),
    entity_id TEXT NOT NULL REFERENCES entities(id),
    destination_url TEXT NOT NULL,
    secret_id TEXT NOT NULL REFERENCES encrypted_secrets(id),
    events_json TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1 CHECK(enabled IN (0, 1)),
    created_at TEXT NOT NULL
);
CREATE INDEX ix_webhook_subscriptions_tenant ON webhook_subscriptions(org_id, entity_id, enabled);

CREATE TABLE webhook_events (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES organizations(id),
    entity_id TEXT NOT NULL REFERENCES entities(id),
    event_type TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TRIGGER trg_webhook_event_no_update BEFORE UPDATE ON webhook_events
BEGIN
    SELECT RAISE(ABORT, 'webhook event payload is immutable');
END;

CREATE TABLE webhook_deliveries (
    id TEXT PRIMARY KEY,
    event_id TEXT NOT NULL REFERENCES webhook_events(id),
    subscription_id TEXT NOT NULL REFERENCES webhook_subscriptions(id),
    status TEXT NOT NULL CHECK(status IN ('pending', 'leased', 'succeeded', 'failed', 'disabled')),
    attempts INTEGER NOT NULL DEFAULT 0,
    next_attempt_at TEXT NOT NULL,
    lease_token TEXT,
    lease_until TEXT,
    finished_at TEXT,
    UNIQUE(event_id, subscription_id)
);
CREATE INDEX ix_webhook_deliveries_due ON webhook_deliveries(status, next_attempt_at, lease_until);

CREATE TABLE webhook_attempts (
    id TEXT PRIMARY KEY,
    delivery_id TEXT NOT NULL REFERENCES webhook_deliveries(id),
    attempt_number INTEGER NOT NULL,
    attempted_at TEXT NOT NULL,
    http_status INTEGER,
    outcome TEXT NOT NULL,
    UNIQUE(delivery_id, attempt_number)
);
CREATE INDEX ix_webhook_attempts_delivery ON webhook_attempts(delivery_id, attempt_number);

CREATE TRIGGER trg_webhook_event_fanout AFTER INSERT ON webhook_events
BEGIN
    INSERT INTO webhook_deliveries (id, event_id, subscription_id, status, next_attempt_at)
    SELECT lower(hex(randomblob(16))), NEW.id, s.id, 'pending', NEW.created_at
    FROM webhook_subscriptions AS s
    WHERE s.org_id = NEW.org_id AND s.entity_id = NEW.entity_id AND s.enabled = 1
      AND EXISTS (SELECT 1 FROM json_each(s.events_json) WHERE value = NEW.event_type);
END;

CREATE TRIGGER trg_webhook_evidence AFTER INSERT ON evidence
BEGIN
    INSERT INTO webhook_events (id, org_id, entity_id, event_type, payload_json, created_at)
    SELECT x.id, NEW.org_id, NEW.entity_id, 'evidence.collected',
        json_object('id', x.id, 'type', 'evidence.collected', 'created_at', NEW.created_at, 'data', json_object('evidence_id', NEW.id, 'evidence_type', NEW.evidence_type, 'collection_status', NEW.collection_status, 'collected_at', NEW.collected_at)), NEW.created_at
    FROM (SELECT lower(hex(randomblob(16))) AS id) AS x;
END;

CREATE TRIGGER trg_webhook_finding AFTER INSERT ON findings
BEGIN
    INSERT INTO webhook_events (id, org_id, entity_id, event_type, payload_json, created_at)
    SELECT x.id, NEW.org_id, NEW.entity_id, 'finding.created',
        json_object('id', x.id, 'type', 'finding.created', 'created_at', NEW.created_at, 'data', json_object('finding_id', NEW.id, 'framework', NEW.framework, 'control_id', NEW.control_id, 'status', NEW.status, 'severity', NEW.severity)), NEW.created_at
    FROM (SELECT lower(hex(randomblob(16))) AS id) AS x;
END;

CREATE TRIGGER trg_webhook_posture_insert AFTER INSERT ON posture_snapshots
WHEN COALESCE((SELECT json_array(control_count, pass_count, fail_count, partial_count, unknown_count)
    FROM posture_snapshots WHERE org_id = NEW.org_id AND entity_id = NEW.entity_id
      AND framework = NEW.framework AND framework_version = NEW.framework_version
      AND snapshot_date < NEW.snapshot_date ORDER BY snapshot_date DESC LIMIT 1), '')
    != json_array(NEW.control_count, NEW.pass_count, NEW.fail_count, NEW.partial_count, NEW.unknown_count)
BEGIN
    INSERT INTO webhook_events (id, org_id, entity_id, event_type, payload_json, created_at)
    SELECT x.id, NEW.org_id, NEW.entity_id, 'posture.changed',
        json_object('id', x.id, 'type', 'posture.changed', 'created_at', NEW.recorded_at, 'data', json_object('framework', NEW.framework, 'framework_version', NEW.framework_version, 'control_count', NEW.control_count, 'pass_count', NEW.pass_count, 'fail_count', NEW.fail_count, 'partial_count', NEW.partial_count, 'unknown_count', NEW.unknown_count, 'posture_score', NEW.posture_score)), NEW.recorded_at
    FROM (SELECT lower(hex(randomblob(16))) AS id) AS x;
END;

CREATE TRIGGER trg_webhook_posture_update AFTER UPDATE ON posture_snapshots
WHEN OLD.control_count != NEW.control_count OR OLD.pass_count != NEW.pass_count
  OR OLD.fail_count != NEW.fail_count OR OLD.partial_count != NEW.partial_count
  OR OLD.unknown_count != NEW.unknown_count
BEGIN
    INSERT INTO webhook_events (id, org_id, entity_id, event_type, payload_json, created_at)
    SELECT x.id, NEW.org_id, NEW.entity_id, 'posture.changed',
        json_object('id', x.id, 'type', 'posture.changed', 'created_at', NEW.recorded_at, 'data', json_object('framework', NEW.framework, 'framework_version', NEW.framework_version, 'control_count', NEW.control_count, 'pass_count', NEW.pass_count, 'fail_count', NEW.fail_count, 'partial_count', NEW.partial_count, 'unknown_count', NEW.unknown_count, 'posture_score', NEW.posture_score)), NEW.recorded_at
    FROM (SELECT lower(hex(randomblob(16))) AS id) AS x;
END;

CREATE TRIGGER trg_webhook_posture_delete AFTER DELETE ON posture_snapshots
BEGIN
    INSERT INTO webhook_events (id, org_id, entity_id, event_type, payload_json, created_at)
    SELECT x.id, OLD.org_id, OLD.entity_id, 'posture.changed',
        json_object('id', x.id, 'type', 'posture.changed', 'created_at', x.at,
            'data', json_object('framework', OLD.framework,
                'framework_version', OLD.framework_version, 'removed', 1)), x.at
    FROM (SELECT lower(hex(randomblob(16))) AS id,
        strftime('%Y-%m-%dT%H:%M:%fZ', 'now') AS at) AS x;
END;

PRAGMA user_version = 2;
