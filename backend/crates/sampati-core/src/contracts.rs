use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use chrono::{DateTime, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

pub const V1_SCHEMA_VERSION: &str = "1.0.0";
pub const PROTOCOL_VERSION: &str = "1.0.0";

const MANIFEST_SCHEMA_JSON: &str = include_str!("../schemas/plugin-manifest.v1.schema.json");
const EVIDENCE_SCHEMA_JSON: &str = include_str!("../schemas/evidence-record.v1.schema.json");
const CONTROL_SCHEMA_JSON: &str = include_str!("../schemas/control-definition.v1.schema.json");

pub type MapValue = BTreeMap<String, Value>;

const SENSITIVE_KEY_WORDS: &[&str] = &[
    "token",
    "secret",
    "password",
    "passwd",
    "api_key",
    "apikey",
    "private_key",
    "access_key",
    "client_secret",
    "authorization",
    "cookie",
    "credential",
    "bearer",
];

static SECRET_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    vec![
        Regex::new(r"AKIA[0-9A-Z]{16}").unwrap(),
        Regex::new(r"gh[pousr]_[A-Za-z0-9_]{20,}").unwrap(),
        Regex::new(r"github_pat_[A-Za-z0-9_]{20,}").unwrap(),
        Regex::new(r"xox[baprs]-[A-Za-z0-9-]{10,}").unwrap(),
        Regex::new(r"sk-[A-Za-z0-9_-]{20,}").unwrap(),
        Regex::new(r"AIza[0-9A-Za-z\-_]{30,}").unwrap(),
        Regex::new(r"-----BEGIN [A-Z ]*PRIVATE KEY-----").unwrap(),
        Regex::new(r"(?i)Bearer\s+[A-Za-z0-9\-._~+/]+=*").unwrap(),
    ]
});

fn is_sensitive_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    SENSITIVE_KEY_WORDS.iter().any(|word| lower.contains(word))
}

pub fn redact_string(value: &str, known_secrets: &[&str]) -> String {
    let mut out = value.to_string();
    for secret in known_secrets {
        if secret.len() >= 4 {
            out = out.replace(secret, "[REDACTED]");
        }
    }
    for pat in SECRET_PATTERNS.iter() {
        out = pat.replace_all(&out, "[REDACTED]").to_string();
    }
    out
}

pub fn redact_secrets_value(payload: &Value, known_secrets: &[&str]) -> Value {
    match payload {
        Value::String(s) => Value::String(redact_string(s, known_secrets)),
        Value::Array(arr) => Value::Array(
            arr.iter()
                .map(|item| redact_secrets_value(item, known_secrets))
                .collect(),
        ),
        Value::Object(map) => {
            let mut clean = Map::new();
            for (k, v) in map {
                if is_sensitive_key(k) {
                    clean.insert(k.clone(), Value::String("[REDACTED]".to_string()));
                } else {
                    clean.insert(k.clone(), redact_secrets_value(v, known_secrets));
                }
            }
            Value::Object(clean)
        }
        other => other.clone(),
    }
}

pub fn redact_map(map: &MapValue, known_secrets: &[&str]) -> MapValue {
    let val = Value::Object(map.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
    match redact_secrets_value(&val, known_secrets) {
        Value::Object(clean) => clean.into_iter().collect(),
        _ => MapValue::new(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PluginType {
    Platform,
    Compliance,
}

impl PluginType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Platform => "platform",
            Self::Compliance => "compliance",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeKind {
    Node,
    Binary,
    Yaml,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConfigFieldType {
    String,
    Integer,
    Boolean,
    Select,
    Secret,
    Url,
    Textarea,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConfigField {
    pub name: String,
    pub label: String,
    #[serde(rename = "type")]
    pub field_type: ConfigFieldType,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub secret: bool,
    #[serde(default)]
    pub default: Option<Value>,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub min_value: Option<i64>,
    #[serde(default)]
    pub max_value: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PermissionDecl {
    pub scope: String,
    pub reason: String,
    #[serde(default = "default_true")]
    pub read_only: bool,
}

fn default_true() -> bool {
    true
}
fn default_schema_version() -> String {
    V1_SCHEMA_VERSION.to_string()
}
fn default_sdk_version() -> String {
    ">=0.1.0,<0.2.0".to_string()
}
fn default_author() -> String {
    "Community".to_string()
}
fn default_license() -> String {
    "MIT".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PluginManifest {
    #[serde(default = "default_schema_version")]
    pub schema_version: String,
    pub id: String,
    pub name: String,
    pub version: String,
    pub plugin_type: PluginType,
    #[serde(default = "default_sdk_version")]
    pub sdk_version: String,
    pub entrypoint: String,
    #[serde(default)]
    pub command: Vec<String>,
    #[serde(default)]
    pub runtime: Option<RuntimeKind>,
    pub description: String,
    #[serde(default = "default_author")]
    pub author: String,
    #[serde(default = "default_license")]
    pub license: String,
    #[serde(default)]
    pub homepage: Option<String>,
    #[serde(default)]
    pub is_reference_fixture: bool,
    #[serde(default)]
    pub permissions: Vec<PermissionDecl>,
    #[serde(default)]
    pub provides_evidence_types: Vec<String>,
    #[serde(default)]
    pub requires_evidence_types: Vec<String>,
    #[serde(default)]
    pub framework: Option<String>,
    #[serde(default)]
    pub framework_version: Option<String>,
    #[serde(default)]
    pub config_schema: Vec<ConfigField>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CollectionStatus {
    Complete,
    Partial,
    Error,
}

impl CollectionStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Partial => "partial",
            Self::Error => "error",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "complete" => Self::Complete,
            "partial" => Self::Partial,
            _ => Self::Error,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EvaluationStatus {
    Pass,
    Fail,
    Partial,
    Unknown,
}

impl EvaluationStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::Partial => "partial",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Critical,
    High,
    Medium,
    Low,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Critical => "critical",
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EvidenceRecord {
    #[serde(default = "default_schema_version")]
    pub schema_version: String,
    pub evidence_type: String,
    pub resource_id: String,
    pub resource_name: String,
    pub source_plugin_id: String,
    #[serde(default = "default_collection_status")]
    pub collection_status: CollectionStatus,
    #[serde(default = "Utc::now")]
    pub collected_at: DateTime<Utc>,
    #[serde(default)]
    pub raw: MapValue,
    #[serde(default)]
    pub normalized: MapValue,
    #[serde(default)]
    pub collection_error: Option<String>,
    #[serde(default)]
    pub content_hash: Option<String>,
}

fn default_collection_status() -> CollectionStatus {
    CollectionStatus::Complete
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EvidenceBatch {
    #[serde(default = "default_collection_status")]
    pub status: CollectionStatus,
    #[serde(default)]
    pub records: Vec<EvidenceRecord>,
    #[serde(default)]
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HealthCheckResult {
    pub ok: bool,
    pub message: String,
    #[serde(default)]
    pub details: MapValue,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CollectContext {
    pub instance_id: String,
    pub org_id: String,
    pub entity_id: String,
    #[serde(default)]
    pub config: MapValue,
    #[serde(default)]
    pub secrets: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RuleClause {
    pub field: String,
    pub op: String,
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RuleEngine {
    Yaml,
    Manual,
    Subprocess,
}

fn default_quantifier() -> String {
    "all".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RuleSpec {
    pub engine: RuleEngine,
    #[serde(default = "default_quantifier")]
    pub quantifier: String,
    #[serde(default)]
    pub all_of: Vec<RuleClause>,
    #[serde(default)]
    pub any_of: Vec<RuleClause>,
    #[serde(default)]
    pub none_of: Vec<RuleClause>,
    #[serde(default)]
    pub check_function: Option<String>,
    #[serde(default)]
    pub params: MapValue,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManualEvidenceSpec {
    #[serde(default = "default_accepted_types")]
    pub accepted_types: Vec<String>,
    pub guidance: String,
    #[serde(default = "default_review_days")]
    pub review_interval_days: u32,
}

fn default_accepted_types() -> Vec<String> {
    vec![
        "pdf".to_string(),
        "md".to_string(),
        "docx".to_string(),
        "txt".to_string(),
    ]
}
fn default_review_days() -> u32 {
    365
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LegalCitation {
    pub source: String,
    pub clause: String,
    #[serde(default)]
    pub excerpt: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub reviewed_by: Option<String>,
    #[serde(default)]
    pub reviewed_at: Option<String>,
}

fn default_max_age_hours() -> u32 {
    168
}
fn default_severity() -> Severity {
    Severity::Medium
}
fn default_category() -> String {
    "general".to_string()
}
fn default_owner_role() -> String {
    "admin".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ControlDefinition {
    #[serde(default = "default_schema_version")]
    pub schema_version: String,
    pub control_id: String,
    pub framework: String,
    pub framework_version: String,
    pub title: String,
    pub description: String,
    #[serde(default = "default_category")]
    pub category: String,
    #[serde(default = "default_severity")]
    pub severity: Severity,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default = "default_max_age_hours")]
    pub max_evidence_age_hours: u32,
    pub rule: RuleSpec,
    #[serde(default)]
    pub manual_evidence: Option<ManualEvidenceSpec>,
    #[serde(default)]
    pub citations: Vec<LegalCitation>,
    pub remediation: String,
    #[serde(default = "default_owner_role")]
    pub owner_role_hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControlsFile {
    #[serde(default)]
    pub controls: Vec<ControlDefinition>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckContext {
    pub control: ControlDefinition,
    #[serde(default)]
    pub evidence_by_type: HashMap<String, Vec<EvidenceRecord>>,
    #[serde(default)]
    pub params: MapValue,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CheckResult {
    pub control_id: String,
    pub resource_id: String,
    pub status: EvaluationStatus,
    pub reason: String,
    #[serde(default)]
    pub evidence_ids: Vec<String>,
    #[serde(default)]
    pub details: MapValue,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProtocolMethod {
    Manifest,
    HealthCheck,
    Collect,
    EvaluateCheck,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProtocolRequest {
    pub protocol_version: String,
    pub method: ProtocolMethod,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<CollectContext>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check_request: Option<CheckContext>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProtocolResponse {
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub result: Option<Value>,
}

fn canonicalize_json(val: &Value) -> Value {
    match val {
        Value::Object(map) => {
            let mut ordered = Map::new();
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for k in keys {
                ordered.insert(k.clone(), canonicalize_json(&map[k]));
            }
            Value::Object(ordered)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(canonicalize_json).collect()),
        other => other.clone(),
    }
}

pub fn compute_evidence_hash(
    evidence_type: &str,
    resource_id: &str,
    source_plugin_id: &str,
    collection_status: &str,
    raw: &MapValue,
    normalized: &MapValue,
) -> String {
    let payload = serde_json::json!({
        "collection_status": collection_status,
        "evidence_type": evidence_type,
        "normalized": canonicalize_json(&Value::Object(normalized.iter().map(|(k, v)| (k.clone(), v.clone())).collect())),
        "raw": canonicalize_json(&Value::Object(raw.iter().map(|(k, v)| (k.clone(), v.clone())).collect())),
        "resource_id": resource_id,
        "source_plugin_id": source_plugin_id,
    });
    let serialized = serde_json::to_string(&canonicalize_json(&payload)).unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(serialized.as_bytes());
    hex::encode(hasher.finalize())
}

fn validate_schema(schema_raw: &str, val: &Value) -> Result<(), String> {
    let schema: Value = serde_json::from_str(schema_raw).expect("embedded schema valid");
    let validator = jsonschema::validator_for(&schema).expect("valid JSON schema");
    let errors: Vec<String> = validator
        .iter_errors(val)
        .map(|e| format!("{}: {}", e.instance_path(), e))
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

pub fn validate_manifest(val: &Value) -> Result<PluginManifest, String> {
    validate_schema(MANIFEST_SCHEMA_JSON, val)?;
    let manifest: PluginManifest =
        serde_json::from_value(val.clone()).map_err(|e| format!("Invalid manifest: {e}"))?;
    for f in &manifest.config_schema {
        if f.secret && f.default.is_some() {
            return Err(format!("Secret field '{}' must not have a default", f.name));
        }
    }
    if manifest.plugin_type == PluginType::Compliance && manifest.framework.is_none() {
        return Err("Compliance plugin manifest must declare 'framework'".to_string());
    }
    Ok(manifest)
}

pub fn validate_control(val: &Value) -> Result<ControlDefinition, String> {
    validate_schema(CONTROL_SCHEMA_JSON, val)?;
    serde_json::from_value(val.clone()).map_err(|e| format!("Invalid control: {e}"))
}

pub fn validate_evidence(val: &Value) -> Result<EvidenceRecord, String> {
    validate_schema(EVIDENCE_SCHEMA_JSON, val)?;
    serde_json::from_value(val.clone()).map_err(|e| format!("Invalid evidence record: {e}"))
}
