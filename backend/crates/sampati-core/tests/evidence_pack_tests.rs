// SPDX-License-Identifier: AGPL-3.0-or-later
use sampati_core::core::evidence_pack::{
    PackArtefact, build_manifest, verify_hashes, verify_manifest,
};

const KEY: &[u8] = b"test-instance-key-not-a-real-secret";

fn artefacts() -> Vec<PackArtefact> {
    vec![
        PackArtefact {
            path: "controls/mfa.json".into(),
            content: b"{\"mfa_enforced\":true}".to_vec(),
            framework_clauses: vec!["ISO 27001 A.5.17".into(), "DPDP s.8(5)".into()],
        },
        PackArtefact {
            path: "evidence/access-review.csv".into(),
            content: b"user,reviewed\nalice,yes\n".to_vec(),
            framework_clauses: vec!["ISO 27001 A.5.15".into()],
        },
    ]
}

#[test]
fn signed_pack_verifies_and_keeps_clause_mapping() {
    let pack = artefacts();
    let manifest = build_manifest(&pack, "2026-12-29T00:00:00Z", KEY).unwrap();
    assert_eq!(manifest.entries.len(), 2);
    assert_eq!(manifest.entries[0].path, "controls/mfa.json");
    assert_eq!(
        manifest.entries[0].framework_clauses,
        vec!["DPDP s.8(5)".to_string(), "ISO 27001 A.5.17".to_string()]
    );
    verify_manifest(&manifest, &pack, KEY).unwrap();
    verify_hashes(&manifest, &pack).unwrap();
}

#[test]
fn tampering_with_an_artefact_fails_verification() {
    let pack = artefacts();
    let manifest = build_manifest(&pack, "2026-12-29T00:00:00Z", KEY).unwrap();
    let mut tampered = pack.clone();
    tampered[0].content = b"{\"mfa_enforced\":false}".to_vec();
    assert!(verify_manifest(&manifest, &tampered, KEY).is_err());
    assert!(verify_hashes(&manifest, &tampered).is_err());
}

#[test]
fn tampering_with_the_manifest_or_wrong_key_fails_verification() {
    let pack = artefacts();
    let mut manifest = build_manifest(&pack, "2026-12-29T00:00:00Z", KEY).unwrap();
    manifest.generated_at = "2020-01-01T00:00:00Z".into();
    assert!(verify_manifest(&manifest, &pack, KEY).is_err());
    let manifest = build_manifest(&pack, "2026-12-29T00:00:00Z", KEY).unwrap();
    assert!(verify_manifest(&manifest, &pack, b"another-key").is_err());
}

#[test]
fn duplicate_and_unsafe_paths_are_rejected() {
    let mut pack = artefacts();
    pack.push(pack[0].clone());
    assert!(build_manifest(&pack, "2026-12-29T00:00:00Z", KEY).is_err());
    let unsafe_pack = vec![PackArtefact {
        path: "../escape.txt".into(),
        content: b"x".to_vec(),
        framework_clauses: vec![],
    }];
    assert!(build_manifest(&unsafe_pack, "2026-12-29T00:00:00Z", KEY).is_err());
    assert!(build_manifest(&[], "2026-12-29T00:00:00Z", KEY).is_err());
}
