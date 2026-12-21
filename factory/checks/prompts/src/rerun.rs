//! A rerun of the scenarios step keeps the coverage of the set it replaces. Each prior required
//! scenario covers units: every scope item in its `covers` at its API version, and every scope
//! operation and use-case requirement it covers together at that version. A unit no required
//! scenario of the new set covers is lost, unless the new set names the prior scenario in
//! `dropped` with why and the sources, or declares the lost item, or the prior scenario's
//! credential form, `unsupported`.
use crate::{
    Defect, coverage, defect,
    scope::{items, text},
};
use serde_json::Value;
use std::collections::BTreeSet;

/// An item, the requirement covered with it if any, and the API version.
type Unit<'v> = (&'v str, Option<&'v str>, &'v str);

/// The scope's names, split into those a scenario's coverage is counted by.
struct Names<'s> {
    known: BTreeSet<&'s str>,
    operations: BTreeSet<&'s str>,
    requirements: BTreeSet<&'s str>,
}

impl<'s> Names<'s> {
    fn new(scope: &'s Value) -> Self {
        Names {
            known: coverage::named(scope),
            operations: items(scope, "operations")
                .iter()
                .map(|operation| text(operation, "name"))
                .collect(),
            requirements: items(scope, "requirements")
                .iter()
                .map(|requirement| text(requirement, "id"))
                .collect(),
        }
    }

    /// The units `entry` covers.
    fn units<'v>(&self, entry: &'v Value) -> BTreeSet<Unit<'v>> {
        let version = text(&entry["case"], "api_version");
        let covers: Vec<&str> = items(entry, "covers")
            .iter()
            .filter_map(Value::as_str)
            .filter(|item| self.known.contains(item))
            .collect();
        let mut units: BTreeSet<Unit<'v>> =
            covers.iter().map(|&item| (item, None, version)).collect();
        for &operation in covers.iter().filter(|i| self.operations.contains(*i)) {
            for &requirement in covers.iter().filter(|i| self.requirements.contains(*i)) {
                units.insert((operation, Some(requirement), version));
            }
        }
        units
    }
}

/// The required scenarios in a set.
fn required(scenarios: &Value) -> impl Iterator<Item = &Value> {
    items(scenarios, "scenarios")
        .iter()
        .filter(|entry| entry["required"].as_bool() == Some(true))
}

/// How a lost unit reads in a defect.
fn describe((item, requirement, version): &Unit<'_>) -> String {
    match requirement {
        Some(requirement) => format!("{item} with {requirement} at {version}"),
        None => format!("{item} at {version}"),
    }
}

/// The new set keeps every unit the prior set's required scenarios cover, or says why not; and
/// every `dropped` entry names a prior scenario. `prior` is the set this run replaces, absent on
/// a first run.
pub(crate) fn kept(scenarios: &Value, prior: Option<&Value>, scope: &Value) -> Vec<Defect> {
    let mut defects = Vec::new();
    let earlier: BTreeSet<&str> = prior
        .map(|prior| items(prior, "scenarios"))
        .unwrap_or_default()
        .iter()
        .map(|entry| text(&entry["case"], "id"))
        .collect();
    let dropped: BTreeSet<&str> = items(scenarios, "dropped")
        .iter()
        .map(|entry| text(entry, "scenario"))
        .collect();
    for &id in &dropped {
        if !earlier.contains(id) {
            defects.push(defect(
                "dropped-unknown",
                format!("{id}: the set this run replaces has no scenario with that ID"),
            ));
        }
    }
    let Some(prior) = prior else {
        return defects;
    };
    let names = Names::new(scope);
    let current: BTreeSet<Unit<'_>> = required(scenarios)
        .flat_map(|entry| names.units(entry))
        .collect();
    let ids: BTreeSet<&str> = items(scenarios, "scenarios")
        .iter()
        .map(|entry| text(&entry["case"], "id"))
        .collect();
    let unsupported: BTreeSet<&str> = items(scenarios, "unsupported")
        .iter()
        .filter(|entry| entry.get("names").is_none())
        .map(|entry| text(entry, "item"))
        .collect();
    for entry in required(prior) {
        let id = text(&entry["case"], "id");
        if dropped.contains(id) || unsupported.contains(text(entry, "credential_form")) {
            continue;
        }
        let lost: Vec<String> = names
            .units(entry)
            .difference(&current)
            .filter(|(item, requirement, _)| {
                !unsupported.contains(item)
                    && requirement.is_none_or(|requirement| !unsupported.contains(requirement))
            })
            .map(describe)
            .collect();
        if lost.is_empty() {
            continue;
        }
        let code = if ids.contains(id) {
            "scenario-narrowed"
        } else {
            "scenario-dropped"
        };
        defects.push(defect(
            code,
            format!(
                "{id}: {}: no required scenario covers it now; cover it, or name the scenario in \
                 `dropped` with why and the sources, or declare the item `unsupported`",
                lost.join("; ")
            ),
        ));
    }
    defects
}
