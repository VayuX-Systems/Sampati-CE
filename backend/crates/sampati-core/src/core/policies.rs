// SPDX-License-Identifier: AGPL-3.0-or-later
//! Policy management with employee acknowledgement tracking (issue #54).
//!
//! Domain logic only: templates, versioning, publish flow and who
//! acknowledged which version. Persistence (SQLite), API routes and the
//! dashboard page are the remaining wiring step.
//!
//! Templates are starting points, clearly marked as such. They are not
//! legal advice and must be reviewed for the organisation's actual
//! obligations before use.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyTemplate {
    pub id: String,
    pub title: String,
    /// Framework clauses this template is commonly mapped to.
    pub framework_refs: Vec<String>,
    pub body: String,
}

const TEMPLATE_NOTICE: &str = "TEMPLATE — not legal advice. Review and adapt before publishing.";

/// Built-in starter templates for common DPDP / ISO 27001 policies.
pub fn builtin_templates() -> Vec<PolicyTemplate> {
    let make = |id: &str, title: &str, refs: &[&str], body: &str| PolicyTemplate {
        id: id.to_string(),
        title: title.to_string(),
        framework_refs: refs.iter().map(|r| r.to_string()).collect(),
        body: format!("{TEMPLATE_NOTICE}\n\n{body}"),
    };
    vec![
        make(
            "dpdp-privacy-notice",
            "Privacy Notice (DPDP)",
            &["DPDP s.5", "DPDP s.6"],
            "We collect personal data only for the purposes stated at \
             collection, with consent where required, and honour data \
             principal rights of access, correction and erasure.",
        ),
        make(
            "iso-access-control",
            "Access Control Policy (ISO 27001)",
            &["ISO 27001 A.5.15", "ISO 27001 A.5.17"],
            "Access is granted on least-privilege, approved by the system \
             owner, reviewed at least quarterly, and removed promptly on \
             role change or exit. MFA is required for remote access.",
        ),
        make(
            "incident-response",
            "Incident Response Policy",
            &["DPDP s.8(6)", "ISO 27001 A.5.24"],
            "Suspected incidents are reported to the security owner \
             immediately, contained, assessed for personal-data breach \
             notification duties, and recorded with lessons learned.",
        ),
        make(
            "data-retention",
            "Data Retention and Erasure Policy",
            &["DPDP s.8(7)", "ISO 27001 A.5.33"],
            "Personal data is retained only while the purpose or a legal \
             obligation requires it, then erased or anonymised, with the \
             erasure recorded as evidence.",
        ),
    ]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyVersion {
    pub version: u32,
    pub body: String,
    pub published_at: String,
    pub change_note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Acknowledgement {
    pub user_id: String,
    pub version: u32,
    pub acknowledged_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    pub id: String,
    pub title: String,
    pub owner: String,
    /// ISO date (`YYYY-MM-DD`) by which the policy must be reviewed.
    pub review_date: String,
    pub framework_refs: Vec<String>,
    pub versions: Vec<PolicyVersion>,
    pub acknowledgements: Vec<Acknowledgement>,
}

impl Policy {
    pub fn new(
        id: &str,
        title: &str,
        owner: &str,
        review_date: &str,
        framework_refs: Vec<String>,
        body: &str,
        published_at: &str,
    ) -> Result<Self, String> {
        if id.is_empty() || title.is_empty() || owner.is_empty() {
            return Err("policy id, title and owner are required".into());
        }
        Ok(Self {
            id: id.to_string(),
            title: title.to_string(),
            owner: owner.to_string(),
            review_date: review_date.to_string(),
            framework_refs,
            versions: vec![PolicyVersion {
                version: 1,
                body: body.to_string(),
                published_at: published_at.to_string(),
                change_note: "Initial version".into(),
            }],
            acknowledgements: Vec::new(),
        })
    }

    pub fn current_version(&self) -> u32 {
        self.versions.last().map(|v| v.version).unwrap_or(0)
    }

    /// Publish a new version. Acknowledgements of older versions stay on
    /// record but no longer count as current.
    pub fn publish_new_version(
        &mut self,
        body: &str,
        published_at: &str,
        change_note: &str,
    ) -> u32 {
        let version = self.current_version() + 1;
        self.versions.push(PolicyVersion {
            version,
            body: body.to_string(),
            published_at: published_at.to_string(),
            change_note: change_note.to_string(),
        });
        version
    }

    pub fn acknowledge(
        &mut self,
        user_id: &str,
        version: u32,
        acknowledged_at: &str,
    ) -> Result<(), String> {
        if version != self.current_version() {
            return Err(format!(
                "cannot acknowledge version {version}; current is {}",
                self.current_version()
            ));
        }
        if self
            .acknowledgements
            .iter()
            .any(|a| a.user_id == user_id && a.version == version)
        {
            return Err(format!("{user_id} already acknowledged v{version}"));
        }
        self.acknowledgements.push(Acknowledgement {
            user_id: user_id.to_string(),
            version,
            acknowledged_at: acknowledged_at.to_string(),
        });
        Ok(())
    }

    /// Users who have not acknowledged the current version.
    pub fn pending_users(&self, all_users: &[String]) -> Vec<String> {
        let current = self.current_version();
        all_users
            .iter()
            .filter(|user| {
                !self
                    .acknowledgements
                    .iter()
                    .any(|a| &a.user_id == *user && a.version == current)
            })
            .cloned()
            .collect()
    }

    /// Fraction (0.0-1.0) of `all_users` on the current version.
    pub fn acknowledgement_rate(&self, all_users: &[String]) -> f64 {
        if all_users.is_empty() {
            return 1.0;
        }
        let pending = self.pending_users(all_users).len();
        (all_users.len() - pending) as f64 / all_users.len() as f64
    }

    /// ISO dates compare correctly as strings.
    pub fn is_review_overdue(&self, today: &str) -> bool {
        self.review_date.as_str() < today
    }

    /// Exportable acknowledgement evidence, mapped to framework refs.
    pub fn export_acknowledgements_csv(&self) -> String {
        let mut out =
            String::from("policy_id,policy_title,version,user_id,acknowledged_at,framework_refs\n");
        let refs = self.framework_refs.join("; ");
        for ack in &self.acknowledgements {
            out.push_str(&format!(
                "{},{},{},{},{},{}\n",
                csv_cell(&self.id),
                csv_cell(&self.title),
                ack.version,
                csv_cell(&ack.user_id),
                csv_cell(&ack.acknowledged_at),
                csv_cell(&refs),
            ));
        }
        out
    }
}

fn csv_cell(raw: &str) -> String {
    if raw.contains([',', '"', '\n']) {
        format!("\"{}\"", raw.replace('"', "\"\""))
    } else {
        raw.to_string()
    }
}
