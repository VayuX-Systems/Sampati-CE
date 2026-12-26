use crate::contracts::ControlDefinition;
use crate::db::FindingRow;

pub trait AppExtensionHooks: Send + Sync {
    fn on_finding_recorded(&self, _control: &ControlDefinition, _finding: &FindingRow) {}
}

#[derive(Debug, Default)]
pub struct NoopExtensionHooks;

impl AppExtensionHooks for NoopExtensionHooks {}
