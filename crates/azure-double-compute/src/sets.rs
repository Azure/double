//! Scale set writes participate in Resource Manager's resource group deletion checks.

use std::sync::Arc;

use azure_double_provider::Response;
use azure_double_provider::resources::{Admission, Holdings, Resources, is_under};
use azure_double_provider::serde_json::Value;
use azure_double_state::{Precondition, Store, Versioned};

#[derive(Default)]
pub(super) struct Sets(pub(super) Store<ScaleSet>);

#[derive(Clone)]
pub(super) struct ScaleSet {
    pub(super) document: Arc<Value>,
    pub(super) power: Power,
    pub(super) admission: Admission,
}

/// What the last whole-set power action recorded. No VM runs in any of these states.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Power {
    #[default]
    Running,
    Stopped,
    Deallocated,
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
    pub(super) fn get(&self, resources: &Resources, id: &str) -> Option<Versioned<ScaleSet>> {
        self.0
            .get(&id.to_ascii_lowercase())
            .filter(|entry| resources.reachable(id, &entry.value.admission))
    }

    /// Returns whether this write created the set in the current group incarnation. With
    /// [`Precondition::Matches`], it writes nothing and returns `None` once the set has another
    /// version or is gone, so an update never undoes a concurrent write or delete. Without a
    /// `power`, a set keeps its recorded state and a new set is running.
    pub(super) fn write(
        &self,
        resources: &Resources,
        id: &str,
        model: &Value,
        power: Option<Power>,
        expected: Precondition,
    ) -> Result<Option<bool>, Response> {
        let key = id.to_ascii_lowercase();
        let document = Arc::new(model.clone());
        let (outcome, _) = resources.commit(
            id,
            |admission| loop {
                let current = self.0.get(&key);
                let previous = current.as_ref().map(|entry| &entry.value.admission);
                if previous.is_some_and(|old| admission.predates(old)) {
                    // The gateway refuses this incarnation during confirmation.
                    return ((Some(false), None), admission);
                }
                if let Precondition::Matches(seen) = expected
                    && current.as_ref().is_none_or(|entry| entry.version != seen)
                {
                    return ((None, None), admission);
                }
                let created = previous.is_none_or(|old| old.incarnation != admission.incarnation);
                let stored = admission.replacing(previous);
                let kept = current.as_ref().filter(|_| !created);
                let value = ScaleSet {
                    document: Arc::clone(&document),
                    power: power
                        .or_else(|| kept.map(|entry| entry.value.power))
                        .unwrap_or_default(),
                    admission: stored,
                };
                let condition = current.map_or(Precondition::Absent, |entry| {
                    Precondition::Matches(entry.version)
                });
                if let Ok(version) = self.0.put(&key, value, condition) {
                    return ((Some(created), Some(version)), stored);
                }
            },
            |(outcome, version)| {
                let sealed = version.and_then(|version| {
                    let current = self.0.get(&key).filter(|entry| entry.version == version)?;
                    let mut value = ScaleSet::clone(&current.value);
                    value.admission.confirmed = true;
                    self.0.put(&key, value, Precondition::Matches(version)).ok()
                });
                (*outcome, sealed)
            },
            |(_, version)| {
                if let Some(version) = version {
                    let _ = self.0.delete(&key, Precondition::Matches(*version));
                }
            },
        )?;
        Ok(outcome)
    }
}
