// SPDX-License-Identifier: AGPL-3.0-or-later
//! Risk register: identify, score, treat, review (issue #55).
//!
//! Domain logic only: scoring (likelihood x impact, 1-5 each), residual
//! risk after treatment, control/finding links and heatmap data.
//! Persistence, API routes and the dashboard heatmap view are the
//! remaining wiring step.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskStatus {
    Open,
    Treating,
    Accepted,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskBand {
    Low,
    Medium,
    High,
    Critical,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Risk {
    pub id: String,
    pub title: String,
    pub asset_or_process: String,
    pub threat: String,
    /// 1 (rare) to 5 (almost certain).
    pub likelihood: u8,
    /// 1 (minimal) to 5 (severe).
    pub impact: u8,
    pub owner: String,
    pub treatment_plan: String,
    /// ISO date (`YYYY-MM-DD`) for the next review.
    pub review_date: String,
    pub status: RiskStatus,
    pub linked_control_ids: Vec<String>,
    pub linked_finding_ids: Vec<String>,
    pub residual_likelihood: Option<u8>,
    pub residual_impact: Option<u8>,
}

fn check_scale(name: &str, value: u8) -> Result<(), String> {
    if (1..=5).contains(&value) {
        Ok(())
    } else {
        Err(format!("{name} must be between 1 and 5, got {value}"))
    }
}

impl Risk {
    pub fn validate(&self) -> Result<(), String> {
        if self.id.is_empty() || self.title.is_empty() || self.owner.is_empty() {
            return Err("risk id, title and owner are required".into());
        }
        check_scale("likelihood", self.likelihood)?;
        check_scale("impact", self.impact)?;
        if let Some(value) = self.residual_likelihood {
            check_scale("residual_likelihood", value)?;
        }
        if let Some(value) = self.residual_impact {
            check_scale("residual_impact", value)?;
        }
        Ok(())
    }

    pub fn score(&self) -> u8 {
        self.likelihood * self.impact
    }

    pub fn band(&self) -> RiskBand {
        band_for_score(self.score())
    }

    /// Score after treatment, when both residual values are recorded.
    pub fn residual_score(&self) -> Option<u8> {
        match (self.residual_likelihood, self.residual_impact) {
            (Some(likelihood), Some(impact)) => Some(likelihood * impact),
            _ => None,
        }
    }

    pub fn is_review_overdue(&self, today: &str) -> bool {
        self.status != RiskStatus::Closed && self.review_date.as_str() < today
    }
}

pub fn band_for_score(score: u8) -> RiskBand {
    match score {
        0..=4 => RiskBand::Low,
        5..=9 => RiskBand::Medium,
        10..=16 => RiskBand::High,
        _ => RiskBand::Critical,
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiskRegister {
    pub risks: Vec<Risk>,
}

impl RiskRegister {
    pub fn add(&mut self, risk: Risk) -> Result<(), String> {
        risk.validate()?;
        if self.risks.iter().any(|r| r.id == risk.id) {
            return Err(format!("duplicate risk id: {}", risk.id));
        }
        self.risks.push(risk);
        Ok(())
    }

    /// 5x5 counts indexed `[likelihood - 1][impact - 1]`, open risks only.
    /// This is the data behind the dashboard heatmap view.
    pub fn heatmap(&self) -> [[u32; 5]; 5] {
        let mut cells = [[0u32; 5]; 5];
        for risk in &self.risks {
            if risk.status != RiskStatus::Closed {
                cells[(risk.likelihood - 1) as usize][(risk.impact - 1) as usize] += 1;
            }
        }
        cells
    }

    pub fn overdue_reviews(&self, today: &str) -> Vec<&Risk> {
        self.risks
            .iter()
            .filter(|risk| risk.is_review_overdue(today))
            .collect()
    }

    /// Risks linked to a control, for the posture view.
    pub fn risks_for_control(&self, control_id: &str) -> Vec<&Risk> {
        self.risks
            .iter()
            .filter(|risk| risk.linked_control_ids.iter().any(|id| id == control_id))
            .collect()
    }

    /// Highest inherent score first, for triage lists.
    pub fn by_score_desc(&self) -> Vec<&Risk> {
        let mut risks: Vec<&Risk> = self.risks.iter().collect();
        risks.sort_by_key(|risk| std::cmp::Reverse(risk.score()));
        risks
    }
}
