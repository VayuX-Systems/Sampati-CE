// SPDX-License-Identifier: AGPL-3.0-or-later
use sampati_core::core::risks::{Risk, RiskBand, RiskRegister, RiskStatus};

fn risk(id: &str, likelihood: u8, impact: u8) -> Risk {
    Risk {
        id: id.into(),
        title: format!("Risk {id}"),
        asset_or_process: "Customer database".into(),
        threat: "Unauthorised access".into(),
        likelihood,
        impact,
        owner: "ciso@example.com".into(),
        treatment_plan: "Enforce MFA and quarterly access reviews".into(),
        review_date: "2027-03-31".into(),
        status: RiskStatus::Treating,
        linked_control_ids: vec!["ISO27001-A.5.15".into()],
        linked_finding_ids: vec![],
        residual_likelihood: Some(2),
        residual_impact: Some(impact),
    }
}

#[test]
fn scoring_bands_and_residual_risk() {
    let high = risk("R-1", 4, 5);
    assert_eq!(high.score(), 20);
    assert_eq!(high.band(), RiskBand::Critical);
    assert_eq!(high.residual_score(), Some(10));
    assert_eq!(risk("R-2", 1, 2).band(), RiskBand::Low);
    assert_eq!(risk("R-3", 3, 3).band(), RiskBand::Medium);
    assert_eq!(risk("R-4", 3, 4).band(), RiskBand::High);
}

#[test]
fn register_validates_heatmap_links_and_reviews() {
    let mut register = RiskRegister::default();
    register.add(risk("R-1", 4, 5)).unwrap();
    register.add(risk("R-2", 4, 5)).unwrap();
    let mut closed = risk("R-3", 5, 5);
    closed.status = RiskStatus::Closed;
    closed.review_date = "2020-01-01".into();
    register.add(closed).unwrap();
    assert!(register.add(risk("R-1", 1, 1)).is_err(), "duplicate id");
    assert!(register.add(risk("R-9", 6, 1)).is_err(), "likelihood > 5");
    assert!(register.add(risk("R-9", 1, 0)).is_err(), "impact < 1");
    let heatmap = register.heatmap();
    assert_eq!(heatmap[3][4], 2, "two open risks at likelihood 4, impact 5");
    assert_eq!(heatmap[4][4], 0, "closed risks leave the heatmap");
    assert_eq!(register.risks_for_control("ISO27001-A.5.15").len(), 3);
    assert!(register.risks_for_control("NOPE-1").is_empty());
    assert!(register.overdue_reviews("2027-01-01").is_empty());
    assert_eq!(register.overdue_reviews("2027-04-01").len(), 2);
    assert_eq!(register.by_score_desc()[0].id, "R-3");
}
