// SPDX-License-Identifier: AGPL-3.0-or-later
use sampati_core::core::common_controls::{builtin_common_controls, counts, validate};

const EIGHT_PACKS: [&str; 8] = [
    "DPDP",
    "CERT-In",
    "ISO 27001",
    "NIST CSF",
    "CIS Controls",
    "GDPR",
    "Essential Eight",
    "IT SPDI",
];

#[test]
fn library_has_at_least_25_controls_mapped_across_the_eight_packs() {
    let controls = builtin_common_controls();
    assert!(controls.len() >= 25, "only {} controls", controls.len());
    validate(&controls).unwrap();
    let counts = counts(&controls);
    for pack in EIGHT_PACKS {
        assert!(
            counts.mappings_per_framework.contains_key(pack),
            "no mappings for {pack}"
        );
    }
}

#[test]
fn counts_distinguish_unique_controls_from_mappings() {
    let controls = builtin_common_controls();
    let counts = counts(&controls);
    assert_eq!(counts.unique_controls, controls.len());
    let summed: usize = counts.mappings_per_framework.values().sum();
    assert_eq!(counts.total_mappings, summed);
    // Dedup is the point: mappings must outnumber unique controls.
    assert!(counts.total_mappings > counts.unique_controls);
    for control in &controls {
        assert!(!control.evidence_types.is_empty(), "{}", control.id);
        assert!(!control.test_rule.is_empty(), "{}", control.id);
    }
}
