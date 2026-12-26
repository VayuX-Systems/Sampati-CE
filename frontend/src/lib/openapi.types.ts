/**
 * Typed REST client DTOs aligned to Sampati CE /v1 OpenAPI contract.
 * Kept strictly in sync with `docs/openapi.json` (generated from sampati-ce).
 */

export type EvaluationStatus = "pass" | "fail" | "partial" | "unknown";
export type Severity = "critical" | "high" | "medium" | "low";
export type Role = "admin" | "editor" | "viewer";

export interface User {
  id: string;
  org_id: string;
  default_entity_id: string;
  email: string;
  full_name: string;
  role: Role;
  is_active: boolean;
  last_login_at: string | null;
  created_at: string;
}

export interface AuthStatus {
  bootstrapped: boolean;
  edition: string;
  capabilities?: Record<string, unknown>;
}

export interface LoginResponse {
  access_token: string;
  token_type: string;
  user: User;
}

export interface AuditEvent {
  id: string;
  org_id: string;
  entity_id: string | null;
  actor: string;
  action: string;
  target: string;
  metadata_json: Record<string, unknown>;
  at: string;
}

export interface FrameworkSummary {
  framework: string;
  framework_version: string;
  control_count: number;
  pass_count: number;
  fail_count: number;
  partial_count: number;
  unknown_count: number;
  posture_score: number;
}

export interface Overview {
  organization_name: string;
  entity_name: string;
  edition: string;
  overall_posture_score: number;
  total_controls: number;
  total_findings: number;
  status_counts: Record<string, number>;
  severity_counts: Record<string, number>;
  plugin_counts: Record<string, number>;
  frameworks: FrameworkSummary[];
  recent_audit_events: AuditEvent[];
}

export interface ConfigField {
  name: string;
  label: string;
  type: "string" | "integer" | "boolean" | "select" | "secret" | "url" | "textarea";
  description: string;
  required: boolean;
  secret: boolean;
  default: unknown;
  placeholder: string | null;
  options: string[];
  min_value: number | null;
  max_value: number | null;
}

export interface PermissionDecl {
  scope: string;
  reason: string;
  read_only: boolean;
}

export interface PluginManifest {
  schema_version: string;
  id: string;
  name: string;
  version: string;
  plugin_type: "platform" | "compliance";
  sdk_version: string;
  entrypoint: string;
  description: string;
  author: string;
  license: string;
  is_reference_fixture: boolean;
  permissions: PermissionDecl[];
  provides_evidence_types: string[];
  requires_evidence_types: string[];
  framework: string | null;
  framework_version: string | null;
  config_schema: ConfigField[];
}

export interface PluginInstance {
  id: string;
  org_id: string;
  entity_id: string;
  plugin_id: string;
  plugin_version: string;
  display_name: string;
  config: Record<string, unknown>;
  configured_secret_fields: string[];
  schedule_cron: string | null;
  status: string;
  last_error: string | null;
  last_health_check_at: string | null;
  last_collected_at: string | null;
  enabled: boolean;
  created_at: string;
  updated_at: string;
}

export interface Control {
  id: string;
  plugin_id: string;
  control_id: string;
  framework: string;
  framework_version: string;
  title: string;
  description: string;
  category: string;
  severity: Severity;
  requires: string[];
  max_evidence_age_hours: number;
  rule: Record<string, unknown>;
  manual_evidence: { accepted_types: string[]; guidance: string; review_interval_days: number } | null;
  citations: Array<{ source: string; clause: string; excerpt?: string; reviewed_by?: string; reviewed_at?: string }>;
  remediation: string;
  owner_role_hint: string;
}

export interface EvidenceRecord {
  id: string;
  org_id: string;
  entity_id: string;
  plugin_instance_id: string | null;
  schema_version: string;
  source_plugin_id: string;
  evidence_type: string;
  resource_id: string;
  resource_name: string;
  collection_status: string;
  collection_error: string | null;
  raw: Record<string, unknown>;
  normalized: Record<string, unknown>;
  content_hash: string;
  supersedes_id: string | null;
  collected_at: string;
}

export interface ManualEvidence {
  id: string;
  control_id: string;
  title: string;
  document_ref: string;
  file_type: string;
  summary: string;
  content_hash: string;
  submitted_by: string;
  expires_at: string | null;
  storage_key: string | null;
  original_filename: string | null;
  mime_type: string | null;
  size_bytes: number | null;
  created_at: string;
}

export interface FindingHistory {
  id: string;
  previous_status: string | null;
  new_status: string;
  reason: string;
  evidence_ids: string[];
  actor_id: string | null;
  created_at: string;
}

export interface Finding {
  id: string;
  org_id: string;
  entity_id: string;
  framework: string;
  framework_version: string;
  control_id: string;
  control_title: string;
  severity: Severity;
  resource_id: string;
  status: EvaluationStatus;
  reason: string;
  remediation: string;
  evidence_ids: string[];
  details: Record<string, unknown>;
  owner_user_id: string | null;
  triage_note: string;
  first_seen: string;
  last_seen: string;
}

export interface FindingDetail extends Finding {
  history: FindingHistory[];
  evidence: EvidenceRecord[];
  citations: Array<{ source: string; clause: string; excerpt?: string }>;
}

export interface ExportRecord {
  id: string;
  scope: Record<string, unknown>;
  format: "csv" | "json";
  status: string;
  created_by: string;
  checksum: string;
  row_count: number;
  created_at: string;
}

export interface JobRun {
  id: string;
  job_type: string;
  target_id: string | null;
  idempotency_key: string;
  status: string;
  attempts: number;
  result_summary: Record<string, unknown>;
  error_message: string | null;
  started_at: string | null;
  finished_at: string | null;
  created_at: string;
}

export interface AIStatus {
  configured: boolean;
  source: string;
  provider: string;
  model: string;
  base_url: string;
  has_api_key: boolean;
  enabled: boolean;
  assistive_only: boolean;
  local_model_supported: boolean;
}

export interface MappingSuggestionResponse {
  assistive_only: boolean;
  requires_human_confirmation: boolean;
  mode: string;
  model: string | null;
  note: string;
  suggestions: Array<{
    control_id: string;
    framework: string;
    title: string;
    score: number;
    citations: Array<{ source: string; clause: string; excerpt?: string }>;
    requires_human_confirmation: boolean;
  }>;
  retrieved_clauses: Array<{ source: string; clause: string; text: string; score: number }>;
  pii_redacted_counts: Record<string, number>;
}

export interface ExplainFindingResponse {
  assistive_only: boolean;
  mode: string;
  provider: string;
  model?: string;
  explanation: string;
  citations: Array<{ source: string; clause: string; excerpt?: string }>;
  pii_redacted_counts: Record<string, number>;
}

export interface InstalledPluginRecord {
  plugin_id: string;
  plugin_type: "platform" | "compliance";
  dir_name: string;
  source: "marketplace" | "marketplace_unverified" | "ui_archive" | "ui_yaml" | "filesystem";
  enabled: boolean;
  version: string;
  name: string;
  installed_by: string;
  installed_at: string;
  updated_at: string;
  control_count: number;
  removable: boolean;
  repository_url?: string | null;
  commit_sha?: string | null;
  artifact_sha256?: string | null;
  manifest_sha256?: string | null;
  verified_by?: string | null;
  verified_at?: string | null;
}

export interface MarketplaceAuthor {
  name: string;
  url?: string | null;
  contact?: string | null;
}

export interface MarketplaceVerification {
  status: "pending" | "verified" | "revoked";
  reviewed_by?: string | null;
  reviewed_at?: string | null;
  notes?: string | null;
}

export interface MarketplaceVersionEntry {
  version: string;
  commit_sha: string;
  archive_url: string;
  artifact_sha256: string;
  manifest_sha256: string;
  sdk_version: string;
  runtime?: "node" | "binary" | "yaml" | null;
  release_notes: string;
  published_at: string;
  verification: MarketplaceVerification;
}

export interface MarketplaceListing {
  schema_version: string;
  plugin_id: string;
  name: string;
  description: string;
  plugin_type: "platform" | "compliance";
  license: string;
  repository: string;
  homepage?: string | null;
  author: MarketplaceAuthor;
  latest_verified_version: string | null;
  permissions: PermissionDecl[];
  provides_evidence_types: string[];
  requires_evidence_types: string[];
  framework?: string | null;
  framework_version?: string | null;
  versions: MarketplaceVersionEntry[];
}

export interface MarketplaceSecurityPolicy {
  requires_maintainer_review: boolean;
  requires_commit_sha_pin: boolean;
  requires_sha256_integrity: boolean;
  update_policy: string;
}

export interface MarketplaceFetchResponse {
  enabled?: boolean;
  index_url: string;
  generated_at: string | null;
  security_policy: MarketplaceSecurityPolicy | null;
  plugins: MarketplaceListing[];
  fetch_error: string | null;
}
