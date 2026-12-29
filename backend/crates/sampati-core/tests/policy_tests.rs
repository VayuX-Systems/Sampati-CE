// SPDX-License-Identifier: AGPL-3.0-or-later
use sampati_core::core::policies::{Policy, builtin_templates};

fn policy() -> Policy {
    Policy::new(
        "access-control",
        "Access Control Policy",
        "ciso@example.com",
        "2027-01-31",
        vec!["ISO 27001 A.5.15".into(), "DPDP s.8(5)".into()],
        "Least privilege for everyone.",
        "2026-12-29T00:00:00Z",
    )
    .unwrap()
}

#[test]
fn templates_are_marked_as_templates_not_legal_advice() {
    let templates = builtin_templates();
    assert!(templates.len() >= 4);
    for template in &templates {
        assert!(
            template.body.contains("not legal advice"),
            "{}",
            template.id
        );
        assert!(!template.framework_refs.is_empty(), "{}", template.id);
    }
}

#[test]
fn versioning_and_acknowledgement_tracking() {
    let mut policy = policy();
    let users = vec!["alice".to_string(), "bob".to_string()];
    policy
        .acknowledge("alice", 1, "2026-12-29T01:00:00Z")
        .unwrap();
    assert_eq!(policy.pending_users(&users), vec!["bob".to_string()]);
    assert_eq!(policy.acknowledgement_rate(&users), 0.5);
    assert!(
        policy
            .acknowledge("alice", 1, "2026-12-29T02:00:00Z")
            .is_err()
    );
    assert_eq!(
        policy.publish_new_version("MFA everywhere.", "2027-01-01T00:00:00Z", "Add MFA"),
        2
    );
    assert_eq!(policy.pending_users(&users).len(), 2);
    assert!(
        policy
            .acknowledge("alice", 1, "2027-01-02T00:00:00Z")
            .is_err()
    );
    policy
        .acknowledge("alice", 2, "2027-01-02T00:00:00Z")
        .unwrap();
    assert_eq!(policy.acknowledgement_rate(&users), 0.5);
}

#[test]
fn acknowledgement_evidence_exports_with_framework_mapping() {
    let mut policy = policy();
    policy
        .acknowledge("alice", 1, "2026-12-29T01:00:00Z")
        .unwrap();
    let csv = policy.export_acknowledgements_csv();
    assert!(csv.starts_with("policy_id,policy_title,version,"));
    assert!(csv.contains("access-control,Access Control Policy,1,alice,"));
    assert!(csv.contains("ISO 27001 A.5.15; DPDP s.8(5)"));
    assert!(policy.is_review_overdue("2027-02-01"));
    assert!(!policy.is_review_overdue("2027-01-01"));
}
