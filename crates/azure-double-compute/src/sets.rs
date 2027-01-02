//! Scale set writes participate in Resource Manager's resource group deletion checks.

use std::sync::Arc;

use azure_double_provider::Response;
use azure_double_provider::resources::{Admission, Holding, Holdings, Resources};
use azure_double_provider::serde_json::Value;
use azure_double_state::{Precondition, Store, Versioned};

#[derive(Default)]
pub(super) struct Sets(pub(super) Store<ScaleSet>);

#[derive(Clone)]
pub(super) struct ScaleSet {
    pub(super) document: Arc<Value>,
    pub(super) admission: Admission,
}

impl Holdings for Sets {
    fn held(&self) -> Vec<Holding> {
        self.0
            .snapshot()
            .iter()
            .map(|(_, entry)| Holding {
                resource: Value::clone(&entry.value.document),
                admission: entry.value.admission,
            })
            .collect()
    }
}

impl Sets {
    pub(super) fn get(&self, resources: &Resources, id: &str) -> Option<Versioned<ScaleSet>> {
        self.0
            .get(&id.to_ascii_lowercase())
            .filter(|entry| resources.reachable(id, &entry.value.admission))
    }

    /// Returns whether this PUT created the set in the current group incarnation.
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
                let value = ScaleSet {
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
                    let mut value = ScaleSet::clone(&current.value);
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
