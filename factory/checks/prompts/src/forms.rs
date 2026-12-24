//! Every form of a credential the pinned released clients send is tested or declared
//! unsupported. Discovery records each form an in-scope operation receives with the client
//! source that builds it: a client secret or a certificate assertion, the signing algorithm and
//! key-identifier header each authority type gets, a claim one client release encodes
//! differently from another, or a request resent after a challenge. The scenarios run a case
//! for each form on each operation it reaches, or list the form as unsupported with sources, so
//! a build can't pass on the one form its scenarios happened to use.
use crate::{
    Defect, defect, external,
    registry::Registry,
    scope::{items, text},
    sources::{self, normalize},
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The forms discovery records, by ID.
fn recorded(discovery: &Value) -> BTreeMap<&str, &Value> {
    items(discovery, "credential_forms")
        .iter()
        .map(|form| (text(form, "id"), form))
        .collect()
}

/// Whether a scenario's case client, `name` and `version`, is the client a form names.
fn same_client(case_client: &Value, form: &Value) -> bool {
    let client = &form["client"];
    text(case_client, "name") == text(client, "package")
        && text(case_client, "version") == text(client, "version")
}

/// Each form discovery records has its own ID, names a client release discovery analyzed and the
/// scope operations this service answers, and cites a file that client's analysis read.
pub(crate) fn discovered(
    discovery: &Value,
    scope: Option<&Value>,
    registry: &Registry,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    let clients: Vec<&Value> = items(discovery, "clients")
        .iter()
        .map(|entry| &entry["client"])
        .collect();
    let operations: Option<BTreeSet<&str>> = scope.map(|scope| {
        items(scope, "operations")
            .iter()
            .filter(|operation| external::provider(operation, Some(discovery), registry).is_none())
            .map(|operation| text(operation, "name"))
            .collect()
    });
    let read = sources::read(&json!({ "clients": discovery["clients"] }));
    let mut seen = BTreeSet::new();
    for form in items(discovery, "credential_forms") {
        let id = text(form, "id");
        if !seen.insert(id) {
            defects.push(defect("credential-form-repeated", id));
        }
        let client = &form["client"];
        let analyzed = clients.iter().any(|analyzed| {
            text(analyzed, "package") == text(client, "package")
                && text(analyzed, "version") == text(client, "version")
        });
        if !analyzed {
            defects.push(defect("credential-form-client", id));
        }
        if let Some(operations) = &operations {
            for operation in items(form, "operations").iter().filter_map(Value::as_str) {
                if !operations.contains(operation) {
                    defects.push(defect(
                        "credential-form-operation",
                        format!("{id}: {operation}"),
                    ));
                }
            }
        }
        let traced = items(form, "sources")
            .iter()
            .filter_map(Value::as_str)
            .any(|source| read.contains(&normalize(source)));
        if !traced {
            defects.push(defect("credential-form-untraced", id));
        }
    }
    defects
}

/// Each form discovery records is covered on every operation it names: by a locked or required
/// case, which acceptance runs, through the form's client release that covers the operation and
/// names the form, or by an `unsupported` entry for the form or for the whole operation. A
/// locked or required case whose client sends a form to an operation it covers names which one
/// it sends. A raw-protocol tool the scope selects, such as curl, is a client like any other: a
/// case through it names a form discovery records for its release, never another client's. A
/// case through a client that sends no recorded form to the operations it covers names none.
pub(crate) fn covered(scenarios: &Value, discovery: Option<&Value>) -> Vec<Defect> {
    let Some(discovery) = discovery else {
        return Vec::new();
    };
    let forms = recorded(discovery);
    if forms.is_empty() {
        return Vec::new();
    }
    let mut defects = Vec::new();
    let mut sent = BTreeSet::new();
    for entry in items(scenarios, "scenarios") {
        let case = &entry["case"];
        let id = text(case, "id");
        let covers: Vec<&str> = items(entry, "covers")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let runs =
            entry["locked"].as_bool() == Some(true) || entry["required"].as_bool() == Some(true);
        let Some(name) = entry["credential_form"].as_str() else {
            let sends = |form: &&Value| {
                same_client(&case["client"], form)
                    && items(form, "operations")
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|operation| covers.contains(&operation))
            };
            if runs && forms.values().any(sends) {
                defects.push(defect("credential-form-unnamed", id));
            }
            continue;
        };
        let Some(form) = forms.get(name) else {
            defects.push(defect("credential-form-unknown", format!("{id}: {name}")));
            continue;
        };
        if !same_client(&case["client"], form) {
            defects.push(defect("credential-form-client", format!("{id}: {name}")));
            continue;
        }
        if runs {
            for item in covers {
                sent.insert((name, item));
            }
        }
    }
    let declared: BTreeSet<&str> = items(scenarios, "unsupported")
        .iter()
        .filter(|entry| entry.get("names").is_none())
        .map(|entry| text(entry, "item"))
        .collect();
    for (&id, form) in &forms {
        if declared.contains(id) {
            continue;
        }
        for operation in items(form, "operations").iter().filter_map(Value::as_str) {
            if !sent.contains(&(id, operation)) && !declared.contains(operation) {
                defects.push(defect(
                    "credential-form-uncovered",
                    format!(
                        "{id}: {operation}: no locked or required scenario sends it and no \
                         `unsupported` \
                         entry explains why"
                    ),
                ));
            }
        }
    }
    defects
}

/// The ID of every form discovery records, which an `unsupported` entry may name as its item.
pub(crate) fn ids(discovery: Option<&Value>) -> impl Iterator<Item = &str> {
    discovery
        .into_iter()
        .flat_map(|discovery| items(discovery, "credential_forms"))
        .map(|form| text(form, "id"))
}
