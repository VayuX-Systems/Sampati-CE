// SPDX-License-Identifier: AGPL-3.0-or-later
use std::collections::BTreeMap;

use sampati_core::core::backup::{
    BackupFile, InstanceExport, create_backup, rows_to_csv, verify_backup,
};

fn files() -> Vec<BackupFile> {
    vec![
        BackupFile {
            path: "db/sampati.db".into(),
            content: b"fake-sqlite-bytes".to_vec(),
        },
        BackupFile {
            path: "evidence/blob-1".into(),
            content: b"evidence-bytes".to_vec(),
        },
        BackupFile {
            path: "config/instance.json".into(),
            content: b"{\"org\":\"Example\"}".to_vec(),
        },
    ]
}

#[test]
fn backup_wipe_restore_round_trip_verifies() {
    let original = files();
    let manifest = create_backup(&original, "2026-12-29T00:00:00Z").unwrap();
    // Simulate wipe + restore: only the backup files and manifest remain.
    let restored = original.clone();
    verify_backup(&manifest, &restored).unwrap();
    // Manifest survives a JSON round trip (it is stored beside the files).
    let raw = serde_json::to_string(&manifest).unwrap();
    let parsed: sampati_core::core::backup::BackupManifest = serde_json::from_str(&raw).unwrap();
    verify_backup(&parsed, &restored).unwrap();
}

#[test]
fn corrupt_missing_or_extra_files_are_detected_not_restored() {
    let original = files();
    let manifest = create_backup(&original, "2026-12-29T00:00:00Z").unwrap();

    let mut corrupt = original.clone();
    corrupt[0].content[0] ^= 0xFF;
    assert!(verify_backup(&manifest, &corrupt).is_err());

    assert!(
        verify_backup(&manifest, &original[..2]).is_err(),
        "missing file"
    );

    let mut extra = original.clone();
    extra.push(BackupFile {
        path: "evidence/extra".into(),
        content: b"x".to_vec(),
    });
    assert!(verify_backup(&manifest, &extra).is_err(), "extra file");

    let mut edited = manifest.clone();
    edited.created_at = "2020-01-01T00:00:00Z".into();
    assert!(
        verify_backup(&edited, &original).is_err(),
        "edited manifest"
    );
}

#[test]
fn full_export_round_trips_as_json_and_csv() {
    let mut tables: BTreeMap<String, Vec<serde_json::Value>> = BTreeMap::new();
    tables.insert(
        "controls".into(),
        vec![serde_json::json!({"id": "DPDP-1", "status": "pass"})],
    );
    let export = InstanceExport::new("2026-12-29T00:00:00Z", tables);
    let parsed = InstanceExport::from_json(&export.to_json().unwrap()).unwrap();
    assert_eq!(parsed, export);

    let rows = vec![
        BTreeMap::from([
            ("id".to_string(), "DPDP-1".to_string()),
            ("note".to_string(), "has, comma".to_string()),
        ]),
        BTreeMap::from([("id".to_string(), "DPDP-2".to_string())]),
    ];
    let csv = rows_to_csv(&rows);
    assert!(csv.starts_with("id,note\n"));
    assert!(csv.contains("DPDP-1,\"has, comma\"\n"));
    assert!(csv.contains("DPDP-2,\n"));
}
