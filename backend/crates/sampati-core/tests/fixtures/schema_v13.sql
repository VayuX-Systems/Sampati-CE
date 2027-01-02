-- Authentic historical SQLite schema fixture: v13 (FTS5 & scale, before v14 evidence expiry)
-- Source Git commit: 74c3bdc7bf43d063b9c1404baf2a38a26fcbc8f8
-- Generated verbatim from schema.sql + integration_v2.sql + applied migrations at that revision.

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
    focus_framework TEXT,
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
    token_version INTEGER NOT NULL DEFAULT 0,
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
CREATE INDEX IF NOT EXISTS ix_evidence_tenant_collected ON evidence(org_id, entity_id, collected_at DESC, id DESC);
-- Latest-per-type/resource evaluation and prior-evidence lookups (#145).
CREATE INDEX IF NOT EXISTS ix_evidence_tenant_type_resource_latest ON evidence(org_id, entity_id, evidence_type, resource_id, collected_at DESC, created_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS ix_evidence_tenant_status_collected ON evidence(org_id, entity_id, collection_status, collected_at DESC, id DESC);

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
    attestation TEXT NOT NULL DEFAULT '',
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
CREATE INDEX IF NOT EXISTS ix_manual_evidence_tenant_created ON manual_evidence_uploads(org_id, entity_id, created_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS ix_manual_evidence_tenant_control_latest ON manual_evidence_uploads(org_id, entity_id, control_id, created_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS ix_manual_evidence_tenant_expires ON manual_evidence_uploads(org_id, entity_id, expires_at);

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
CREATE INDEX IF NOT EXISTS ix_controls_framework_control ON controls(framework, control_id, id);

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
    due_date TEXT,
    remediation_status TEXT NOT NULL DEFAULT 'open',
    remediation_reason TEXT NOT NULL DEFAULT '',
    first_seen TEXT NOT NULL,
    last_seen TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(org_id, entity_id, framework, control_id, resource_id)
);
CREATE INDEX IF NOT EXISTS ix_findings_tenant_status ON findings(org_id, entity_id, status);
CREATE INDEX IF NOT EXISTS ix_findings_tenant_framework ON findings(org_id, entity_id, framework);
CREATE INDEX IF NOT EXISTS ix_findings_tenant_severity ON findings(org_id, entity_id, severity, control_id);
CREATE INDEX IF NOT EXISTS ix_findings_tenant_last_seen ON findings(org_id, entity_id, last_seen DESC, id DESC);
-- Posture aggregates group findings by framework/control/status (#145).
CREATE INDEX IF NOT EXISTS ix_findings_tenant_framework_control_status ON findings(org_id, entity_id, framework, control_id, status);
CREATE INDEX IF NOT EXISTS ix_findings_tenant_status_severity ON findings(org_id, entity_id, status, severity);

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
    note TEXT NOT NULL DEFAULT '',
    remediation_status TEXT,
    due_date TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_finding_history_finding ON finding_history(org_id, entity_id, finding_id);
CREATE INDEX IF NOT EXISTS ix_finding_history_tenant_created ON finding_history(org_id, entity_id, created_at);
CREATE INDEX IF NOT EXISTS ix_finding_history_finding_created ON finding_history(finding_id, created_at DESC, id DESC);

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
    at TEXT NOT NULL,
    -- Hash chain (schema v9, issue #151): prev/entry link each event
    -- to its predecessor per organisation; salted commitments let
    -- lawful erasure scrub actor/metadata without breaking the chain.
    prev_hash TEXT,
    entry_hash TEXT,
    actor_commitment TEXT,
    actor_salt TEXT,
    metadata_commitment TEXT,
    metadata_salt TEXT
);

-- One row per automatic schema upgrade of an existing installation,
-- including the pre-migration backup taken before it ran.
CREATE TABLE IF NOT EXISTS migration_history (
    id TEXT PRIMARY KEY,
    from_version INTEGER NOT NULL,
    to_version INTEGER NOT NULL,
    backup_file TEXT,
    applied_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_audit_events_org_at ON audit_events(org_id, at);
CREATE INDEX IF NOT EXISTS ix_audit_events_org_entity_at ON audit_events(org_id, entity_id, at DESC, id DESC);
CREATE INDEX IF NOT EXISTS ix_audit_events_action ON audit_events(action);

-- Append-only, with one narrow exception: a lawful erasure redaction
-- (actor scrubbed to 'erased:<id>' and/or metadata scrubbed, salts
-- destroyed, every chain field identical). Keep in sync with
-- AUDIT_NO_UPDATE_TRIGGER_SQL in db/mod.rs.
CREATE TRIGGER IF NOT EXISTS trg_audit_events_no_update
BEFORE UPDATE ON audit_events
WHEN NOT (
    NEW.id = OLD.id AND NEW.org_id = OLD.org_id
    AND NEW.entity_id IS OLD.entity_id
    AND NEW.action = OLD.action AND NEW.target = OLD.target
    AND NEW.at = OLD.at
    AND NEW.prev_hash IS OLD.prev_hash
    AND NEW.entry_hash IS OLD.entry_hash
    AND NEW.actor_commitment IS OLD.actor_commitment
    AND NEW.metadata_commitment IS OLD.metadata_commitment
    AND (
        (NEW.actor LIKE 'erased:%' AND NEW.actor_salt IS NULL
            AND (NEW.metadata_salt IS OLD.metadata_salt OR NEW.metadata_salt IS NULL))
        OR (NEW.actor = OLD.actor AND NEW.actor_salt IS OLD.actor_salt
            AND NEW.metadata_salt IS NULL AND OLD.metadata_salt IS NOT NULL)
    )
)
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
CREATE INDEX IF NOT EXISTS ix_exports_tenant_created ON exports(org_id, entity_id, created_at DESC, id DESC);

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
    updated_at TEXT NOT NULL,
    -- Worker retry/recovery (#145): when a queued job becomes due, and
    -- the last heartbeat of a running one. Older databases gain these
    -- columns in the v13 migration.
    next_attempt_at TEXT,
    heartbeat_at TEXT
);
CREATE INDEX IF NOT EXISTS ix_job_runs_tenant_status ON job_runs(org_id, entity_id, status);
CREATE INDEX IF NOT EXISTS ix_job_runs_tenant_created ON job_runs(org_id, entity_id, created_at DESC, id DESC);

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

-- Recorded sessions (schema v10, issue #146). One row per issued session token, so a user can see where they are
-- signed in and revoke a single session (or all of them) instead of
-- waiting for expiry. Tokens issued before this table existed have no
-- row; they still authenticate, and sign-out-everywhere (which bumps
-- users.token_version) still kills them.
CREATE TABLE IF NOT EXISTS user_sessions (
    jti TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_version INTEGER NOT NULL DEFAULT 0,
    client_ip TEXT,
    user_agent TEXT,
    created_at TEXT NOT NULL,
    last_seen_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    revoked_at TEXT
);
CREATE INDEX IF NOT EXISTS ix_user_sessions_user_id ON user_sessions(user_id);
CREATE INDEX IF NOT EXISTS ix_user_sessions_expires_at ON user_sessions(expires_at);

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
    tree_sha256 TEXT,
    verified_by TEXT,
    verified_at TEXT
);

-- Marketplace versions revoked in the registry. Synced on every successful
-- registry fetch and checked before collection, so an already-installed
-- revoked version stops running, not just stops installing.
CREATE TABLE IF NOT EXISTS revoked_plugin_versions (
    plugin_id TEXT NOT NULL,
    version TEXT NOT NULL,
    notes TEXT,
    synced_at TEXT NOT NULL,
    PRIMARY KEY (plugin_id, version)
);

-- Common control layer: real controls defined once, framework requirements
-- mapped to them. Additive only; framework rows in `controls`/`findings`
-- remain the audit truth and keep their shape. Definitions and mappings are
-- reference data synced from the bundled data files (source_bundle).
CREATE TABLE IF NOT EXISTS common_controls (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    category TEXT NOT NULL DEFAULT 'general',
    description TEXT NOT NULL,
    evidence_types TEXT NOT NULL DEFAULT '[]',
    test TEXT NOT NULL DEFAULT '{}',
    manual_evidence TEXT,
    owner_role_hint TEXT NOT NULL DEFAULT 'admin',
    review_interval_days INTEGER NOT NULL DEFAULT 365,
    version INTEGER NOT NULL DEFAULT 1,
    status TEXT NOT NULL DEFAULT 'active',
    source_bundle TEXT NOT NULL DEFAULT 'ce-bundled',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_common_controls_category ON common_controls(category);

CREATE TABLE IF NOT EXISTS control_mappings (
    id TEXT PRIMARY KEY,
    pack TEXT NOT NULL DEFAULT '',
    framework TEXT NOT NULL,
    framework_version TEXT NOT NULL DEFAULT '',
    control_id TEXT NOT NULL,
    common_control_id TEXT NOT NULL REFERENCES common_controls(id) ON DELETE CASCADE,
    mapping_type TEXT NOT NULL DEFAULT 'related',
    delta TEXT,
    confidence TEXT NOT NULL DEFAULT 'low',
    review_status TEXT NOT NULL DEFAULT 'final',
    source TEXT NOT NULL DEFAULT '',
    source_bundle TEXT NOT NULL DEFAULT 'ce-bundled',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(framework, framework_version, control_id, common_control_id)
);
CREATE INDEX IF NOT EXISTS ix_control_mappings_control ON control_mappings(framework, control_id);
CREATE INDEX IF NOT EXISTS ix_control_mappings_common ON control_mappings(common_control_id);

-- One finding per tenant, common control and resource, mirroring `findings`
-- but keyed by common control. Framework-row status derived from these is
-- still materialised into `findings` so posture/exports keep working.
CREATE TABLE IF NOT EXISTS common_control_findings (
    id TEXT PRIMARY KEY,
    org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
    common_control_id TEXT NOT NULL,
    title TEXT NOT NULL,
    resource_id TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'unknown',
    reason TEXT NOT NULL,
    evidence_ids TEXT NOT NULL DEFAULT '[]',
    details TEXT NOT NULL DEFAULT '{}',
    first_seen TEXT NOT NULL,
    last_seen TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(org_id, entity_id, common_control_id, resource_id)
);
CREATE INDEX IF NOT EXISTS ix_cc_findings_tenant_status ON common_control_findings(org_id, entity_id, status);

-- Plugin auto-mapping review queue: incoming plugin controls whose match
-- against the common control catalogue is uncertain. Strong text matches
-- also get a suggested `related` mapping (never auto-pass); weak/ambiguous
-- matches get no mapping at all until a human resolves the queue entry.
CREATE TABLE IF NOT EXISTS common_control_review_queue (
    id TEXT PRIMARY KEY,
    plugin_id TEXT NOT NULL,
    pack TEXT NOT NULL DEFAULT '',
    framework TEXT NOT NULL,
    framework_version TEXT NOT NULL DEFAULT '',
    control_id TEXT NOT NULL,
    title TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    category TEXT NOT NULL DEFAULT '',
    keywords TEXT NOT NULL DEFAULT '[]',
    evidence_types TEXT NOT NULL DEFAULT '[]',
    declared_common_control_id TEXT,
    candidates TEXT NOT NULL DEFAULT '[]',
    best_score REAL NOT NULL DEFAULT 0,
    reason TEXT NOT NULL DEFAULT 'weak_match',
    status TEXT NOT NULL DEFAULT 'pending',
    resolved_common_control_id TEXT,
    resolved_by TEXT,
    resolved_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(plugin_id, framework, framework_version, control_id)
);
CREATE INDEX IF NOT EXISTS ix_cc_review_queue_status ON common_control_review_queue(status);

-- Provenance/reuse ledger: which plugin brought (or later reused) each
-- catalogue control, so a plugin's contributions can be audited and a
-- second plugin needing the same control reuses it instead of duplicating.
CREATE TABLE IF NOT EXISTS common_control_plugin_sources (
    common_control_id TEXT NOT NULL REFERENCES common_controls(id) ON DELETE CASCADE,
    plugin_id TEXT NOT NULL,
    source_control_id TEXT NOT NULL,
    first_seen_at TEXT NOT NULL,
    last_seen_at TEXT NOT NULL,
    PRIMARY KEY(common_control_id, plugin_id, source_control_id)
);
CREATE INDEX IF NOT EXISTS ix_cc_plugin_sources_plugin ON common_control_plugin_sources(plugin_id);

-- Citation architecture: framework metadata + clause citations.
-- Sampati ships its own common-control wording plus factual citation IDs
-- (for example ISO/IEC 27001:2022 A.5.15). verbatim_text is allowed only
-- for public-domain / verified open-licence frameworks and is enforced in
-- code (core::citation::validate_clause_text); proprietary frameworks are
-- citation-only and customers use their own licensed copy.
CREATE TABLE IF NOT EXISTS framework_metadata (
    framework TEXT PRIMARY KEY,
    pack TEXT,
    standard_version TEXT NOT NULL,
    last_reviewed_at TEXT,
    official_source_url TEXT,
    is_public_domain INTEGER NOT NULL DEFAULT 0,
    license_type TEXT NOT NULL DEFAULT 'pending_verification',
    tier TEXT NOT NULL DEFAULT 'ee',
    source_bundle TEXT NOT NULL DEFAULT 'ce-bundled',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS framework_clauses (
    framework TEXT NOT NULL,
    standard_version TEXT NOT NULL DEFAULT '',
    clause_id TEXT NOT NULL,
    verbatim_text TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY(framework, standard_version, clause_id)
);
CREATE INDEX IF NOT EXISTS ix_framework_clauses_framework ON framework_clauses(framework);

-- Logical control_clause_mappings: common_controls <-> framework clauses.
-- Physically this is the existing control_mappings table (its control_id
-- is the pack's clause citation); the view gives EE and future code one
-- vocabulary without duplicating mapping data.
CREATE VIEW IF NOT EXISTS control_clause_mappings AS
SELECT
    id,
    pack,
    framework,
    framework_version,
    control_id AS clause_id,
    common_control_id,
    mapping_type,
    delta,
    confidence,
    source,
    source_bundle,
    created_at,
    updated_at
FROM control_mappings;

-- Applicability answers the workspace explicitly applied to posture
-- (issue #143). One row per tenant: the answers, the per-pack verdicts
-- computed from each pack's declared scope, and the frameworks judged
-- unlikely to apply, which posture excludes from its denominator.
CREATE TABLE IF NOT EXISTS applicability_answers (
    org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
    answers_json TEXT NOT NULL,
    verdicts_json TEXT NOT NULL DEFAULT '{}',
    excluded_frameworks_json TEXT NOT NULL DEFAULT '[]',
    updated_by TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL,
    PRIMARY KEY (org_id, entity_id)
);
CREATE INDEX IF NOT EXISTS ix_findings_tenant_remediation ON findings(org_id, entity_id, remediation_status);
CREATE INDEX IF NOT EXISTS ix_findings_tenant_due ON findings(org_id, entity_id, due_date);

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

-- Historical v3 migration: manual_evidence_uploads.common_control_id
ALTER TABLE manual_evidence_uploads ADD COLUMN common_control_id TEXT;
CREATE INDEX IF NOT EXISTS ix_manual_evidence_tenant_common
    ON manual_evidence_uploads(org_id, entity_id, common_control_id);

-- Historical v9 migration: audit hash-chain unique indexes
CREATE UNIQUE INDEX IF NOT EXISTS ix_audit_events_entry_hash
    ON audit_events(entry_hash) WHERE entry_hash IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS ix_audit_events_org_prev
    ON audit_events(org_id, prev_hash) WHERE prev_hash IS NOT NULL;

-- Historical v13 migration: scale_v13.sql
-- Schema v13 (issue #145): search indexes, worker queue indexes and
-- webhook recording only when somebody subscribes. v11 is the finding
-- remediation workflow (issue #143) and v12 the plugin integrity hash
-- (issue #147), which reached Development first.
--
-- Search: standalone FTS5 trigram tables mirror the fields each list
-- endpoint searches, so a substring search is an index lookup instead
-- of a LIKE '%term%' scan over the whole table. Trigram matching keeps
-- the old substring semantics (including punctuation) for terms of
-- three or more characters; shorter terms keep the LIKE path in code.
-- The rowid of an FTS row is the rowid of the source row. Triggers
-- keep the mirrors in sync; the backfill at the end of each section
-- rebuilds the mirror from the source table, which also makes this
-- script safe to re-run.

CREATE VIRTUAL TABLE IF NOT EXISTS controls_fts USING fts5(
    control_id, title, description, category, framework, requires, citations,
    tokenize = 'trigram'
);
DROP TRIGGER IF EXISTS trg_controls_fts_insert;
CREATE TRIGGER trg_controls_fts_insert AFTER INSERT ON controls BEGIN
    INSERT INTO controls_fts(rowid, control_id, title, description, category, framework, requires, citations)
    VALUES (NEW.rowid,
        REPLACE(REPLACE(NEW.control_id, '_', ' '), '-', ' '),
        REPLACE(REPLACE(NEW.title, '_', ' '), '-', ' '),
        REPLACE(REPLACE(NEW.description, '_', ' '), '-', ' '),
        REPLACE(REPLACE(NEW.category, '_', ' '), '-', ' '),
        REPLACE(REPLACE(NEW.framework, '_', ' '), '-', ' '),
        REPLACE(REPLACE(NEW.requires, '_', ' '), '-', ' '),
        REPLACE(REPLACE(NEW.citations, '_', ' '), '-', ' '));
END;
DROP TRIGGER IF EXISTS trg_controls_fts_update;
CREATE TRIGGER trg_controls_fts_update AFTER UPDATE ON controls
WHEN OLD.control_id IS NOT NEW.control_id OR OLD.title IS NOT NEW.title
  OR OLD.description IS NOT NEW.description OR OLD.category IS NOT NEW.category
  OR OLD.framework IS NOT NEW.framework OR OLD.requires IS NOT NEW.requires
  OR OLD.citations IS NOT NEW.citations
BEGIN
    DELETE FROM controls_fts WHERE rowid = OLD.rowid;
    INSERT INTO controls_fts(rowid, control_id, title, description, category, framework, requires, citations)
    VALUES (NEW.rowid,
        REPLACE(REPLACE(NEW.control_id, '_', ' '), '-', ' '),
        REPLACE(REPLACE(NEW.title, '_', ' '), '-', ' '),
        REPLACE(REPLACE(NEW.description, '_', ' '), '-', ' '),
        REPLACE(REPLACE(NEW.category, '_', ' '), '-', ' '),
        REPLACE(REPLACE(NEW.framework, '_', ' '), '-', ' '),
        REPLACE(REPLACE(NEW.requires, '_', ' '), '-', ' '),
        REPLACE(REPLACE(NEW.citations, '_', ' '), '-', ' '));
END;
DROP TRIGGER IF EXISTS trg_controls_fts_delete;
CREATE TRIGGER trg_controls_fts_delete AFTER DELETE ON controls BEGIN
    DELETE FROM controls_fts WHERE rowid = OLD.rowid;
END;
DELETE FROM controls_fts;
INSERT INTO controls_fts(rowid, control_id, title, description, category, framework, requires, citations)
SELECT rowid,
    REPLACE(REPLACE(control_id, '_', ' '), '-', ' '),
    REPLACE(REPLACE(title, '_', ' '), '-', ' '),
    REPLACE(REPLACE(description, '_', ' '), '-', ' '),
    REPLACE(REPLACE(category, '_', ' '), '-', ' '),
    REPLACE(REPLACE(framework, '_', ' '), '-', ' '),
    REPLACE(REPLACE(requires, '_', ' '), '-', ' '),
    REPLACE(REPLACE(citations, '_', ' '), '-', ' ')
FROM controls;

CREATE VIRTUAL TABLE IF NOT EXISTS evidence_fts USING fts5(
    evidence_type, resource_id, resource_name, source_plugin_id,
    tokenize = 'trigram'
);
DROP TRIGGER IF EXISTS trg_evidence_fts_insert;
CREATE TRIGGER trg_evidence_fts_insert AFTER INSERT ON evidence BEGIN
    INSERT INTO evidence_fts(rowid, evidence_type, resource_id, resource_name, source_plugin_id)
    VALUES (NEW.rowid, NEW.evidence_type, NEW.resource_id, NEW.resource_name, NEW.source_plugin_id);
END;
DROP TRIGGER IF EXISTS trg_evidence_fts_delete;
CREATE TRIGGER trg_evidence_fts_delete AFTER DELETE ON evidence BEGIN
    DELETE FROM evidence_fts WHERE rowid = OLD.rowid;
END;
DELETE FROM evidence_fts;
INSERT INTO evidence_fts(rowid, evidence_type, resource_id, resource_name, source_plugin_id)
SELECT rowid, evidence_type, resource_id, resource_name, source_plugin_id FROM evidence;

CREATE VIRTUAL TABLE IF NOT EXISTS manual_evidence_fts USING fts5(
    title, control_id, document_ref, summary,
    tokenize = 'trigram'
);
DROP TRIGGER IF EXISTS trg_manual_evidence_fts_insert;
CREATE TRIGGER trg_manual_evidence_fts_insert AFTER INSERT ON manual_evidence_uploads BEGIN
    INSERT INTO manual_evidence_fts(rowid, title, control_id, document_ref, summary)
    VALUES (NEW.rowid, NEW.title, NEW.control_id, NEW.document_ref, NEW.summary);
END;
DROP TRIGGER IF EXISTS trg_manual_evidence_fts_update;
CREATE TRIGGER trg_manual_evidence_fts_update AFTER UPDATE ON manual_evidence_uploads
WHEN OLD.title IS NOT NEW.title OR OLD.control_id IS NOT NEW.control_id
  OR OLD.document_ref IS NOT NEW.document_ref OR OLD.summary IS NOT NEW.summary
BEGIN
    DELETE FROM manual_evidence_fts WHERE rowid = OLD.rowid;
    INSERT INTO manual_evidence_fts(rowid, title, control_id, document_ref, summary)
    VALUES (NEW.rowid, NEW.title, NEW.control_id, NEW.document_ref, NEW.summary);
END;
DROP TRIGGER IF EXISTS trg_manual_evidence_fts_delete;
CREATE TRIGGER trg_manual_evidence_fts_delete AFTER DELETE ON manual_evidence_uploads BEGIN
    DELETE FROM manual_evidence_fts WHERE rowid = OLD.rowid;
END;
DELETE FROM manual_evidence_fts;
INSERT INTO manual_evidence_fts(rowid, title, control_id, document_ref, summary)
SELECT rowid, title, control_id, document_ref, summary FROM manual_evidence_uploads;

CREATE VIRTUAL TABLE IF NOT EXISTS findings_fts USING fts5(
    control_id, control_title, resource_id, reason, framework,
    tokenize = 'trigram'
);
DROP TRIGGER IF EXISTS trg_findings_fts_insert;
CREATE TRIGGER trg_findings_fts_insert AFTER INSERT ON findings BEGIN
    INSERT INTO findings_fts(rowid, control_id, control_title, resource_id, reason, framework)
    VALUES (NEW.rowid, NEW.control_id, NEW.control_title, NEW.resource_id, NEW.reason, NEW.framework);
END;
DROP TRIGGER IF EXISTS trg_findings_fts_update;
CREATE TRIGGER trg_findings_fts_update AFTER UPDATE ON findings
WHEN OLD.control_id IS NOT NEW.control_id OR OLD.control_title IS NOT NEW.control_title
  OR OLD.resource_id IS NOT NEW.resource_id OR OLD.reason IS NOT NEW.reason
  OR OLD.framework IS NOT NEW.framework
BEGIN
    DELETE FROM findings_fts WHERE rowid = OLD.rowid;
    INSERT INTO findings_fts(rowid, control_id, control_title, resource_id, reason, framework)
    VALUES (NEW.rowid, NEW.control_id, NEW.control_title, NEW.resource_id, NEW.reason, NEW.framework);
END;
DROP TRIGGER IF EXISTS trg_findings_fts_delete;
CREATE TRIGGER trg_findings_fts_delete AFTER DELETE ON findings BEGIN
    DELETE FROM findings_fts WHERE rowid = OLD.rowid;
END;
DELETE FROM findings_fts;
INSERT INTO findings_fts(rowid, control_id, control_title, resource_id, reason, framework)
SELECT rowid, control_id, control_title, resource_id, reason, framework FROM findings;

-- Worker queue: due-job claim, stuck-job recovery and retention.
CREATE INDEX IF NOT EXISTS ix_manual_evidence_tenant_common_latest
    ON manual_evidence_uploads(org_id, entity_id, common_control_id, created_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS ix_job_runs_due ON job_runs(status, next_attempt_at, created_at);
CREATE INDEX IF NOT EXISTS ix_job_runs_running_heartbeat ON job_runs(status, heartbeat_at);
CREATE INDEX IF NOT EXISTS ix_job_runs_finished ON job_runs(status, finished_at);
CREATE INDEX IF NOT EXISTS ix_plugin_instances_scheduled ON plugin_instances(enabled, schedule_cron);
CREATE INDEX IF NOT EXISTS ix_controls_category ON controls(category);
CREATE INDEX IF NOT EXISTS ix_controls_severity ON controls(severity);
CREATE INDEX IF NOT EXISTS ix_cc_findings_tenant_control_status
    ON common_control_findings(org_id, entity_id, common_control_id, status);
CREATE INDEX IF NOT EXISTS ix_webhook_events_created ON webhook_events(created_at);
CREATE INDEX IF NOT EXISTS ix_webhook_events_tenant_created
    ON webhook_events(org_id, entity_id, created_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS ix_webhook_deliveries_subscription
    ON webhook_deliveries(subscription_id, event_id);

-- Webhook events are only recorded when an enabled subscription for
-- that tenant actually wants the event type (#145). Before this, every
-- evidence record, finding and posture change wrote an event row even
-- on instances with no webhook subscribers at all, so the table grew
-- with collection history and nobody ever read it. The fan-out trigger
-- on webhook_events is unchanged.
DROP TRIGGER IF EXISTS trg_webhook_evidence;
CREATE TRIGGER trg_webhook_evidence AFTER INSERT ON evidence
WHEN EXISTS (
    SELECT 1 FROM webhook_subscriptions AS s
    WHERE s.org_id = NEW.org_id AND s.entity_id = NEW.entity_id AND s.enabled = 1
      AND EXISTS (SELECT 1 FROM json_each(s.events_json) WHERE value = 'evidence.collected')
)
BEGIN
    INSERT INTO webhook_events (id, org_id, entity_id, event_type, payload_json, created_at)
    SELECT x.id, NEW.org_id, NEW.entity_id, 'evidence.collected',
        json_object('id', x.id, 'type', 'evidence.collected', 'created_at', NEW.created_at, 'data', json_object('evidence_id', NEW.id, 'evidence_type', NEW.evidence_type, 'collection_status', NEW.collection_status, 'collected_at', NEW.collected_at)), NEW.created_at
    FROM (SELECT lower(hex(randomblob(16))) AS id) AS x;
END;

DROP TRIGGER IF EXISTS trg_webhook_finding;
CREATE TRIGGER trg_webhook_finding AFTER INSERT ON findings
WHEN EXISTS (
    SELECT 1 FROM webhook_subscriptions AS s
    WHERE s.org_id = NEW.org_id AND s.entity_id = NEW.entity_id AND s.enabled = 1
      AND EXISTS (SELECT 1 FROM json_each(s.events_json) WHERE value = 'finding.created')
)
BEGIN
    INSERT INTO webhook_events (id, org_id, entity_id, event_type, payload_json, created_at)
    SELECT x.id, NEW.org_id, NEW.entity_id, 'finding.created',
        json_object('id', x.id, 'type', 'finding.created', 'created_at', NEW.created_at, 'data', json_object('finding_id', NEW.id, 'framework', NEW.framework, 'control_id', NEW.control_id, 'status', NEW.status, 'severity', NEW.severity)), NEW.created_at
    FROM (SELECT lower(hex(randomblob(16))) AS id) AS x;
END;

DROP TRIGGER IF EXISTS trg_webhook_posture_insert;
CREATE TRIGGER trg_webhook_posture_insert AFTER INSERT ON posture_snapshots
WHEN EXISTS (
    SELECT 1 FROM webhook_subscriptions AS s
    WHERE s.org_id = NEW.org_id AND s.entity_id = NEW.entity_id AND s.enabled = 1
      AND EXISTS (SELECT 1 FROM json_each(s.events_json) WHERE value = 'posture.changed')
)
AND COALESCE((SELECT json_array(control_count, pass_count, fail_count, partial_count, unknown_count)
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

DROP TRIGGER IF EXISTS trg_webhook_posture_update;
CREATE TRIGGER trg_webhook_posture_update AFTER UPDATE ON posture_snapshots
WHEN EXISTS (
    SELECT 1 FROM webhook_subscriptions AS s
    WHERE s.org_id = NEW.org_id AND s.entity_id = NEW.entity_id AND s.enabled = 1
      AND EXISTS (SELECT 1 FROM json_each(s.events_json) WHERE value = 'posture.changed')
)
AND (OLD.control_count != NEW.control_count OR OLD.pass_count != NEW.pass_count
  OR OLD.fail_count != NEW.fail_count OR OLD.partial_count != NEW.partial_count
  OR OLD.unknown_count != NEW.unknown_count)
BEGIN
    INSERT INTO webhook_events (id, org_id, entity_id, event_type, payload_json, created_at)
    SELECT x.id, NEW.org_id, NEW.entity_id, 'posture.changed',
        json_object('id', x.id, 'type', 'posture.changed', 'created_at', NEW.recorded_at, 'data', json_object('framework', NEW.framework, 'framework_version', NEW.framework_version, 'control_count', NEW.control_count, 'pass_count', NEW.pass_count, 'fail_count', NEW.fail_count, 'partial_count', NEW.partial_count, 'unknown_count', NEW.unknown_count, 'posture_score', NEW.posture_score)), NEW.recorded_at
    FROM (SELECT lower(hex(randomblob(16))) AS id) AS x;
END;

DROP TRIGGER IF EXISTS trg_webhook_posture_delete;
CREATE TRIGGER trg_webhook_posture_delete AFTER DELETE ON posture_snapshots
WHEN EXISTS (
    SELECT 1 FROM webhook_subscriptions AS s
    WHERE s.org_id = OLD.org_id AND s.entity_id = OLD.entity_id AND s.enabled = 1
      AND EXISTS (SELECT 1 FROM json_each(s.events_json) WHERE value = 'posture.changed')
)
BEGIN
    INSERT INTO webhook_events (id, org_id, entity_id, event_type, payload_json, created_at)
    SELECT x.id, OLD.org_id, OLD.entity_id, 'posture.changed',
        json_object('id', x.id, 'type', 'posture.changed', 'created_at', x.at,
            'data', json_object('framework', OLD.framework,
                'framework_version', OLD.framework_version, 'removed', 1)), x.at
    FROM (SELECT lower(hex(randomblob(16))) AS id,
        strftime('%Y-%m-%dT%H:%M:%fZ', 'now') AS at) AS x;
END;

PRAGMA user_version = 13;
