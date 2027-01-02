//! Scale set and virtual machine writes participate in Resource Manager's resource group deletion checks.

use std::sync::Arc;

use azure_double_provider::Response;
use azure_double_provider::resources::{Admission, Holdings, Resources, is_under};
use azure_double_provider::serde_json::Value;
use azure_double_state::{Precondition, Store, Versioned};

use super::{Power, unsupported};

#[derive(Default)]
pub(super) struct Sets(pub(super) Store<Saved>);

#[derive(Clone)]
pub(super) struct Saved {
    pub(super) document: Arc<Value>,
    pub(super) admission: Admission,
    /// The power state of a virtual machine, or `None` for a scale set. It lives in the record
    /// with the model, so a write, an action and a delete each change or remove both at once.
    pub(super) power: Option<Power>,
}

/// What a write keeps from the resource it replaces: the power state it stores, or why it refuses
/// the replacement. It gets `None` when the write creates the resource.
pub(super) type Replace<'a> = &'a dyn Fn(Option<&Saved>) -> Result<Option<Power>, String>;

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

    /// Returns whether this write created the resource in the current group incarnation. With
    /// [`Precondition::Matches`], it writes nothing and returns `None` once the resource has
    /// another version or is gone, so an update never undoes a concurrent write or delete.
    /// `replace` decides, on the very record the write replaces, what the write keeps from it.
    pub(super) fn write(
        &self,
        resources: &Resources,
        id: &str,
        model: &Value,
        expected: Precondition,
        replace: Replace<'_>,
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
                    return ((Ok(Some(false)), None), admission);
                }
                if let Precondition::Matches(seen) = expected
                    && current.as_ref().is_none_or(|entry| entry.version != seen)
                {
                    return ((Ok(None), None), admission);
                }
                let created = previous.is_none_or(|old| old.incarnation != admission.incarnation);
                let replaced = current
                    .as_ref()
                    .filter(|_| !created)
                    .map(|entry| entry.value.as_ref());
                let power = match replace(replaced) {
                    Ok(power) => power,
                    Err(reason) => return ((Err(reason), None), admission),
                };
                let stored = admission.replacing(previous);
                let value = Saved {
                    document: Arc::clone(&document),
                    admission: stored,
                    power,
                };
                let condition = current.map_or(Precondition::Absent, |entry| {
                    Precondition::Matches(entry.version)
                });
                if let Ok(version) = self.0.put(&key, value, condition) {
                    return ((Ok(Some(created)), Some(version)), stored);
                }
            },
            |(outcome, version)| {
                let sealed = version.and_then(|version| {
                    let current = self.0.get(&key).filter(|entry| entry.version == version)?;
                    let mut value = Saved::clone(&current.value);
                    value.admission.confirmed = true;
                    self.0.put(&key, value, Precondition::Matches(version)).ok()
                });
                (outcome.clone(), sealed)
            },
            |(_, version)| {
                if let Some(version) = version {
                    let _ = self.0.delete(&key, Precondition::Matches(*version));
                }
            },
        )?;
        outcome.map_err(|reason| unsupported(&reason))
    }
}
