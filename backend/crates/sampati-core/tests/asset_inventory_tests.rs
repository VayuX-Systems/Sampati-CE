// SPDX-License-Identifier: AGPL-3.0-or-later
use sampati_core::core::assets::{
    Asset, AssetRegister, AssetSource, AssetType, DataClassification, applicability_hints,
};

fn asset(id: &str, name: &str) -> Asset {
    Asset {
        id: id.into(),
        name: name.into(),
        asset_type: AssetType::DataStore,
        owner: "platform@example.com".into(),
        location: "ap-south-1".into(),
        classification: DataClassification::Restricted,
        criticality: 5,
        source: AssetSource::Manual,
        linked_control_ids: vec!["DPDP-8.5".into()],
        linked_risk_ids: vec!["R-1".into()],
        linked_evidence_ids: vec![],
    }
}

#[test]
fn manual_assets_validate_and_link_to_controls() {
    let mut register = AssetRegister::default();
    register.add(asset("db-1", "Customer DB")).unwrap();
    assert!(register.add(asset("db-1", "Duplicate")).is_err());
    let mut bad = asset("db-2", "Bad criticality");
    bad.criticality = 9;
    assert!(register.add(bad).is_err());
    assert_eq!(register.assets_for_control("DPDP-8.5").len(), 1);
    assert_eq!(
        register
            .by_classification(DataClassification::Restricted)
            .len(),
        1
    );
}

#[test]
fn plugin_suggestions_dedupe_by_name() {
    let mut register = AssetRegister::default();
    register.add(asset("db-1", "Customer DB")).unwrap();
    let suggestions = vec![
        (
            "aws".to_string(),
            "customer db".to_string(),
            AssetType::DataStore,
        ),
        (
            "aws".to_string(),
            "Billing API".to_string(),
            AssetType::Application,
        ),
    ];
    assert_eq!(register.suggest_from_plugins(&suggestions), 1);
    assert_eq!(register.suggest_from_plugins(&suggestions), 0);
    assert!(matches!(
        register.assets[1].source,
        AssetSource::PluginSuggested { .. }
    ));
}

#[test]
fn classification_drives_applicability_hints() {
    let hints = applicability_hints(&asset("db-1", "Customer DB"));
    for expected in [
        "encryption-at-rest",
        "access-review",
        "backup-and-restore-test",
        "incident-response",
    ] {
        assert!(hints.iter().any(|h| h == expected), "missing {expected}");
    }
    let mut public = asset("site-1", "Marketing site");
    public.classification = DataClassification::Public;
    public.asset_type = AssetType::Application;
    public.criticality = 2;
    assert_eq!(applicability_hints(&public), vec!["asset-inventory"]);
}
