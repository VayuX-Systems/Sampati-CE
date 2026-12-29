// SPDX-License-Identifier: AGPL-3.0-or-later
//! Asset inventory: systems, data stores, owners (issue #56).
//!
//! Domain logic only: the register, plugin-suggested assets and
//! classification-driven applicability hints. Persistence, API routes,
//! the dashboard page and reading live plugin output are the remaining
//! wiring step.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetType {
    System,
    DataStore,
    Application,
    Device,
    Service,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataClassification {
    Public,
    Internal,
    Confidential,
    Restricted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum AssetSource {
    Manual,
    PluginSuggested { plugin_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asset {
    pub id: String,
    pub name: String,
    pub asset_type: AssetType,
    pub owner: String,
    /// Where it lives, for example a cloud region or office.
    pub location: String,
    pub classification: DataClassification,
    /// 1 (low) to 5 (mission-critical).
    pub criticality: u8,
    pub source: AssetSource,
    pub linked_control_ids: Vec<String>,
    pub linked_risk_ids: Vec<String>,
    pub linked_evidence_ids: Vec<String>,
}

impl Asset {
    pub fn validate(&self) -> Result<(), String> {
        if self.id.is_empty() || self.name.is_empty() || self.owner.is_empty() {
            return Err("asset id, name and owner are required".into());
        }
        if !(1..=5).contains(&self.criticality) {
            return Err(format!(
                "criticality must be between 1 and 5, got {}",
                self.criticality
            ));
        }
        Ok(())
    }
}

/// Applicability hints driven by classification and type. These are
/// starting points for scoping controls, not legal determinations.
pub fn applicability_hints(asset: &Asset) -> Vec<String> {
    let mut hints = vec!["asset-inventory".to_string()];
    match asset.classification {
        DataClassification::Restricted | DataClassification::Confidential => {
            hints.push("encryption-at-rest".into());
            hints.push("access-review".into());
            hints.push("mfa".into());
        }
        DataClassification::Internal => hints.push("access-review".into()),
        DataClassification::Public => {}
    }
    if asset.asset_type == AssetType::DataStore {
        hints.push("backup-and-restore-test".into());
        hints.push("retention-and-erasure".into());
    }
    if asset.criticality >= 4 {
        hints.push("incident-response".into());
        hints.push("vulnerability-management".into());
    }
    hints.sort();
    hints.dedup();
    hints
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetRegister {
    pub assets: Vec<Asset>,
}

impl AssetRegister {
    pub fn add(&mut self, asset: Asset) -> Result<(), String> {
        asset.validate()?;
        if self.assets.iter().any(|a| a.id == asset.id) {
            return Err(format!("duplicate asset id: {}", asset.id));
        }
        self.assets.push(asset);
        Ok(())
    }

    /// Add assets suggested by installed platform plugins, skipping any
    /// whose name already exists (case-insensitive) so re-running a
    /// plugin never duplicates the register. Returns how many were added.
    /// Suggested assets start internal-classified with an unconfirmed
    /// owner; a human confirms owner and classification.
    pub fn suggest_from_plugins(&mut self, suggestions: &[(String, String, AssetType)]) -> usize {
        let mut added = 0;
        for (plugin_id, name, asset_type) in suggestions {
            if self
                .assets
                .iter()
                .any(|a| a.name.eq_ignore_ascii_case(name))
            {
                continue;
            }
            let id = format!(
                "asset-{}",
                name.to_lowercase()
                    .chars()
                    .map(|c| if c.is_alphanumeric() { c } else { '-' })
                    .collect::<String>()
            );
            let asset = Asset {
                id,
                name: name.clone(),
                asset_type: *asset_type,
                owner: format!("plugin:{plugin_id} (unconfirmed)"),
                location: String::new(),
                classification: DataClassification::Internal,
                criticality: 3,
                source: AssetSource::PluginSuggested {
                    plugin_id: plugin_id.clone(),
                },
                linked_control_ids: Vec::new(),
                linked_risk_ids: Vec::new(),
                linked_evidence_ids: Vec::new(),
            };
            if self.add(asset).is_ok() {
                added += 1;
            }
        }
        added
    }

    pub fn assets_for_control(&self, control_id: &str) -> Vec<&Asset> {
        self.assets
            .iter()
            .filter(|a| a.linked_control_ids.iter().any(|id| id == control_id))
            .collect()
    }

    pub fn by_classification(&self, classification: DataClassification) -> Vec<&Asset> {
        self.assets
            .iter()
            .filter(|a| a.classification == classification)
            .collect()
    }
}
