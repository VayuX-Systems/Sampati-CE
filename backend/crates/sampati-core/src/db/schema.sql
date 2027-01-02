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
    decision_review_date TEXT,
    remediation_status TEXT NOT NULL DEFAULT 'open',
    remediation_reason TEXT NOT NULL DEFAULT '',
    evidence_expires_at TEXT,
    stale_at TEXT,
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
-- Note: ix_findings_tenant_remediation, ix_findings_tenant_due (v11) and
-- ix_findings_tenant_expiry (v14) depend on columns added in migrations and
-- are created in their respective migration steps in db/mod.rs (#212).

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
    decision_review_date TEXT,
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

-- Append-only: trg_audit_events_no_update references v9 hash-chain columns
-- and is created by migrate_audit_hash_chain (AUDIT_NO_UPDATE_TRIGGER_SQL in
-- db/mod.rs) after those columns exist, so upgrading pre-v9 databases cannot
-- fail during base schema initialization (#212).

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
    evidence_expires_at TEXT,
    stale_at TEXT,
    first_seen TEXT NOT NULL,
    last_seen TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(org_id, entity_id, common_control_id, resource_id)
);
CREATE INDEX IF NOT EXISTS ix_cc_findings_tenant_status ON common_control_findings(org_id, entity_id, status);
-- Note: ix_cc_findings_tenant_expiry depends on v14 columns and is created in
-- migrate_evidence_expiry_v14 in db/mod.rs (#212).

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

-- Active resource inventory per platform plugin instance and evidence type
-- (issue #216). Updated only on Complete collections so disappeared resources
-- can be reconciled without mutating the immutable evidence ledger.
CREATE TABLE IF NOT EXISTS collected_resource_inventory (
    org_id TEXT NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
    plugin_instance_id TEXT NOT NULL,
    evidence_type TEXT NOT NULL,
    resource_id TEXT NOT NULL,
    last_seen_at TEXT NOT NULL,
    active INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY(org_id, entity_id, plugin_instance_id, evidence_type, resource_id)
);
CREATE INDEX IF NOT EXISTS ix_collected_resource_inventory_active
    ON collected_resource_inventory(org_id, entity_id, evidence_type, resource_id, active);
