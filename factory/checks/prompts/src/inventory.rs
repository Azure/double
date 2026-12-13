//! The dated inventory of known Azure services, independent of implemented providers.
use crate::{
    Defect, defect,
    registry::Registry,
    scope::{items, text},
};
use serde_json::Value;
use std::{collections::BTreeSet, fs, path::Path};

pub(crate) const PATH: &str = "docs/services/azure-inventory.json";

pub(crate) fn load(root: &Path, registry: &Registry) -> Result<Value, String> {
    let path = root.join(PATH);
    let inventory: Value = serde_json::from_slice(
        &fs::read(&path).map_err(|error| format!("cannot read {}: {error}", path.display()))?,
    )
    .map_err(|error| format!("invalid inventory: {error}"))?;
    let mut defects = crate::schema::validate(
        &root.join("factory/workflows/schemas/azure-inventory.schema.json"),
        &inventory,
        5,
    )?;
    let mut ids = BTreeSet::new();
    for service in items(&inventory, "services") {
        if !ids.insert(text(service, "id")) {
            defects.push(defect("inventory-duplicate", text(service, "id")));
        }
    }
    let directory = items(&inventory, "services")
        .iter()
        .filter(|entry| entry.get("reason").is_none())
        .count();
    if inventory["directory"]["count"].as_u64() != u64::try_from(directory).ok() {
        defects.push(defect(
            "inventory-count",
            "directory count differs from the inventoried products",
        ));
    }
    let mut documentation = BTreeSet::new();
    for service in items(&inventory, "services") {
        for id in items(service, "documentation") {
            if !documentation.insert(id.as_str().unwrap_or_default()) {
                defects.push(defect("inventory-documentation-duplicate", id.to_string()));
            }
        }
    }
    for excluded in items(&inventory["documentation"], "excluded") {
        if !documentation.insert(text(excluded, "id")) {
            defects.push(defect(
                "inventory-documentation-duplicate",
                text(excluded, "id"),
            ));
        }
    }
    if inventory["documentation"]["count"].as_u64() != u64::try_from(documentation.len()).ok() {
        defects.push(defect(
            "inventory-count",
            "documentation count differs from reconciled entries",
        ));
    }
    let mut mappings = BTreeSet::new();
    for (short, _) in registry.entries() {
        match registry.inventory(short) {
            Some(id) if ids.contains(id) && mappings.insert(id) => {}
            _ => defects.push(defect("inventory-unmapped", short)),
        }
    }
    if defects.is_empty() {
        Ok(inventory)
    } else {
        Err(describe(&defects))
    }
}

fn describe(defects: &[Defect]) -> String {
    defects
        .iter()
        .map(|defect| format!("{}: {}", defect.code, defect.detail))
        .collect::<Vec<_>>()
        .join("; ")
}
