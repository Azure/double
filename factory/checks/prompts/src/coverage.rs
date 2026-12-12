//! Every operation and experience the scope puts in scope has a scenario, or an `unsupported`
//! entry that says why with sources discovery read.
use crate::{
    Defect, defect, external, forms,
    scope::{DISCOVERED, items, text},
    sources::{self, normalize},
};
use serde_json::Value;
use std::collections::BTreeSet;

/// The scope items a build must cover: every operation this service provides, and every
/// experience whose choice needs the service's own behavior.
fn in_scope<'v>(scope: &'v Value, discovery: Option<&'v Value>) -> Vec<&'v str> {
    let operations = items(scope, "operations")
        .iter()
        .filter(|operation| external::provider(operation, discovery).is_none())
        .map(|operation| text(operation, "name"));
    let experiences = items(scope, "experiences")
        .iter()
        .filter(|entry| DISCOVERED.contains(&text(entry, "choice")))
        .map(|entry| text(entry, "experience"));
    operations.chain(experiences).collect()
}

/// The operations, by name, that another service provides: those the scope or discovery
/// records that way.
fn provided<'v>(scope: &'v Value, discovery: Option<&'v Value>) -> BTreeSet<&'v str> {
    items(scope, "operations")
        .iter()
        .filter(|operation| external::provider(operation, discovery).is_some())
        .map(|operation| text(operation, "name"))
        .chain(external::recorded(discovery))
        .collect()
}

/// Every name the scope gives an operation or experience, whatever its choice, and the ID of
/// every use-case requirement it quotes.
fn named(scope: &Value) -> BTreeSet<&str> {
    let operations = items(scope, "operations")
        .iter()
        .map(|operation| text(operation, "name"));
    let experiences = items(scope, "experiences")
        .iter()
        .map(|entry| text(entry, "experience"));
    let requirements = items(scope, "requirements")
        .iter()
        .map(|requirement| text(requirement, "id"));
    operations.chain(experiences).chain(requirements).collect()
}

/// The scenarios cover the scope: each in-scope item by a scenario or a sourced `unsupported`
/// entry, each `covers` entry names something the scope or discovery has, and no scenario tests
/// only operations another service provides. An `unsupported` entry may also name a credential
/// form discovery records, with the same sources.
pub(crate) fn check(scenarios: &Value, scope: &Value, discovery: Option<&Value>) -> Vec<Defect> {
    let mut defects = Vec::new();
    let others = provided(scope, discovery);
    let mut known = named(scope);
    known.extend(others.iter().copied());
    let mut covered = BTreeSet::new();
    let mut declarable = known.clone();
    declarable.extend(forms::ids(discovery));
    for entry in items(scenarios, "scenarios") {
        let id = text(&entry["case"], "id");
        let covers: Vec<&str> = items(entry, "covers")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        for &item in &covers {
            if known.contains(item) {
                covered.insert(item);
            } else {
                defects.push(defect("unknown-scope-item", format!("{id}: {item}")));
            }
        }
        if !covers.is_empty() && covers.iter().all(|item| others.contains(item)) {
            defects.push(defect(
                "external-only-scenario",
                format!(
                    "{id}: it tests only operations another service provides; that \
                     service's run owns their scenarios"
                ),
            ));
        }
    }
    let read = discovery.map(sources::read);
    let mut declared = BTreeSet::new();
    for entry in items(scenarios, "unsupported") {
        let item = text(entry, "item");
        if !declarable.contains(item) {
            defects.push(defect("unknown-scope-item", format!("unsupported: {item}")));
            continue;
        }
        declared.insert(item);
        if let Some(read) = &read {
            let traced = items(entry, "sources")
                .iter()
                .filter_map(Value::as_str)
                .any(|source| read.contains(&normalize(source)));
            if !traced {
                defects.push(defect(
                    "untraced-source",
                    format!("unsupported {item}: none of its sources is a location discovery read"),
                ));
            }
        }
    }
    for item in in_scope(scope, discovery) {
        if !covered.contains(item) && !declared.contains(item) {
            defects.push(defect(
                "scope-uncovered",
                format!("{item}: no scenario covers it and no `unsupported` entry explains why"),
            ));
        }
    }
    defects
}
