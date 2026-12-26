use serde_json::Value;

use crate::contracts::{
    EvidenceRecord, MapValue, V1_SCHEMA_VERSION, compute_evidence_hash, redact_map, redact_string,
};

fn insert_if_absent(normalized: &mut MapValue, raw: &MapValue, key: &str) {
    if !normalized.contains_key(key)
        && let Some(val) = raw.get(key)
    {
        normalized.insert(key.to_string(), val.clone());
    }
}

pub fn normalize_evidence_record(
    mut record: EvidenceRecord,
    source_plugin_id: &str,
    known_secrets: &[&str],
) -> EvidenceRecord {
    record.schema_version = V1_SCHEMA_VERSION.to_string();
    record.source_plugin_id = source_plugin_id.to_string();
    record.raw = redact_map(&record.raw, known_secrets);
    record.normalized = redact_map(&record.normalized, known_secrets);
    record.collection_error = record
        .collection_error
        .take()
        .map(|err| redact_string(&err, known_secrets));

    if record.resource_name.trim().is_empty() {
        record.resource_name = record.resource_id.clone();
    }

    match record.evidence_type.as_str() {
        "iam_user" => {
            insert_if_absent(&mut record.normalized, &record.raw, "mfa_enabled");
            insert_if_absent(&mut record.normalized, &record.raw, "role");
            insert_if_absent(&mut record.normalized, &record.raw, "last_login_days");
        }
        "cloud_storage" => {
            insert_if_absent(&mut record.normalized, &record.raw, "encryption_at_rest");
            insert_if_absent(&mut record.normalized, &record.raw, "public_access");
            insert_if_absent(&mut record.normalized, &record.raw, "region");
        }
        "audit_log" => {
            insert_if_absent(&mut record.normalized, &record.raw, "enabled");
            insert_if_absent(&mut record.normalized, &record.raw, "retention_days");
            insert_if_absent(&mut record.normalized, &record.raw, "immutable");
        }
        _ => {
            for (k, v) in &record.raw {
                if !record.normalized.contains_key(k)
                    && matches!(v, Value::Bool(_) | Value::Number(_) | Value::String(_))
                {
                    record.normalized.insert(k.clone(), v.clone());
                }
            }
        }
    }

    let hash = compute_evidence_hash(
        &record.evidence_type,
        &record.resource_id,
        &record.source_plugin_id,
        record.collection_status.as_str(),
        &record.raw,
        &record.normalized,
    );
    record.content_hash = Some(hash);
    record
}
