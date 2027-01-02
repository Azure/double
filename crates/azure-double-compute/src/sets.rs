//! Scale set and virtual machine writes participate in Resource Manager's resource group deletion checks.

use std::sync::Arc;

use azure_double_provider::Response;
use azure_double_provider::resources::{Admission, Holdings, Resources, is_under};
use azure_double_provider::serde_json::Value;
use azure_double_state::{Precondition, Store, Versioned};

#[derive(Default)]
pub(super) struct Sets(pub(super) Store<Saved>);

#[derive(Clone)]
pub(super) struct Saved {
    pub(super) document: Arc<Value>,
    pub(super) admission: Admission,
}

impl Holdings for Sets {
    fn under(&self, scope: &str) -> Vec<Admission> {
        self.0
            .snapshot()
            .iter()
            .filter(|(id, _)| is_under(id, scope))
            .map(|(_, entry)| entry.value.admission)
            .collect()
    }
}

impl Sets {
    pub(super) fn get(&self, resources: &Resources, id: &str) -> Option<Versioned<Saved>> {
        self.0
            .get(&id.to_ascii_lowercase())
            .filter(|entry| resources.reachable(id, &entry.value.admission))
    }

    /// Returns whether this PUT created the resource in the current group incarnation.
    pub(super) fn write(
        &self,
        resources: &Resources,
        id: &str,
        model: &Value,
    ) -> Result<bool, Response> {
        let key = id.to_ascii_lowercase();
        let document = Arc::new(model.clone());
        let (created, _) = resources.commit(
            id,
            |admission| loop {
                let current = self.0.get(&key);
                let previous = current.as_ref().map(|entry| &entry.value.admission);
                if previous.is_some_and(|old| admission.predates(old)) {
                    // The gateway refuses this incarnation during confirmation.
                    return ((false, None), admission);
                }
                let created = previous.is_none_or(|old| old.incarnation != admission.incarnation);
                let stored = admission.replacing(previous);
                let value = Saved {
                    document: Arc::clone(&document),
                    admission: stored,
                };
                let condition = current.map_or(Precondition::Absent, |entry| {
                    Precondition::Matches(entry.version)
                });
                if let Ok(version) = self.0.put(&key, value, condition) {
                    return ((created, Some(version)), stored);
                }
            },
            |(created, version)| {
                let sealed = version.and_then(|version| {
                    let current = self.0.get(&key).filter(|entry| entry.version == version)?;
                    let mut value = Saved::clone(&current.value);
                    value.admission.confirmed = true;
                    self.0.put(&key, value, Precondition::Matches(version)).ok()
                });
                (*created, sealed)
            },
            |(_, version)| {
                if let Some(version) = version {
                    let _ = self.0.delete(&key, Precondition::Matches(*version));
                }
            },
        )?;
        Ok(created)
    }
}
