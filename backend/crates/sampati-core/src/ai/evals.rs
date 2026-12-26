use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::ai::pii_redactor::redact_indian_pii;
use crate::ai::retrieval::search_controls;
use crate::core::plugin_loader::{discover_plugins, reconcile_compliance_plugins};
use crate::db::Database;

#[derive(Debug, Deserialize)]
struct PiiEvalCase {
    id: String,
    text: String,
    expected_counts: BTreeMap<String, usize>,
}

#[derive(Debug, Deserialize)]
struct MappingEvalCase {
    id: String,
    policy_text: String,
    expected_control_id: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct EvalReport {
    pub passed: bool,
    pub pii_passed: usize,
    pub pii_total: usize,
    pub mapping_passed: usize,
    pub mapping_total: usize,
    pub failures: Vec<String>,
}

pub fn run_all_evals(evals_dir: &Path, plugins_dir: Option<&Path>) -> Result<EvalReport, String> {
    let pii_path = evals_dir.join("pii_eval_set.json");
    let map_path = evals_dir.join("mapping_eval_set.json");

    let pii_raw = std::fs::read_to_string(&pii_path)
        .map_err(|e| format!("Failed reading '{}': {e}", pii_path.display()))?;
    let pii_cases: Vec<PiiEvalCase> =
        serde_json::from_str(&pii_raw).map_err(|e| format!("Invalid pii eval JSON: {e}"))?;

    let map_raw = std::fs::read_to_string(&map_path)
        .map_err(|e| format!("Failed reading '{}': {e}", map_path.display()))?;
    let map_cases: Vec<MappingEvalCase> =
        serde_json::from_str(&map_raw).map_err(|e| format!("Invalid mapping eval JSON: {e}"))?;

    let mut failures = Vec::new();
    let mut pii_passed = 0usize;
    for case in &pii_cases {
        let actual = redact_indian_pii(&case.text);
        if actual.counts == case.expected_counts {
            pii_passed += 1;
        } else {
            failures.push(format!(
                "PII case '{}' expected {:?}, got {:?} (text: '{}')",
                case.id, case.expected_counts, actual.counts, actual.redacted_text
            ));
        }
    }

    let db = Database::open_in_memory()?;
    if let Some(dir) = plugins_dir
        && dir.is_dir()
    {
        let registry = discover_plugins(dir);
        let conn = db.lock();
        reconcile_compliance_plugins(&conn, &registry)?;
    }

    let mut mapping_passed = 0usize;
    let conn = db.lock();
    for case in &map_cases {
        let hits = search_controls(&conn, &case.policy_text, None, 3)?;
        let hit_match = hits
            .iter()
            .any(|h| h.control_id == case.expected_control_id);
        if hit_match {
            mapping_passed += 1;
        } else {
            let got: Vec<String> = hits.into_iter().map(|h| h.control_id).collect();
            failures.push(format!(
                "Mapping case '{}' expected '{}' in top-3, got {:?}",
                case.id, case.expected_control_id, got
            ));
        }
    }

    let pii_total = pii_cases.len();
    let mapping_total = map_cases.len();
    let passed = failures.is_empty();
    Ok(EvalReport {
        passed,
        pii_passed,
        pii_total,
        mapping_passed,
        mapping_total,
        failures,
    })
}
