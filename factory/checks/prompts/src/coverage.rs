//! Every operation and experience the scope puts in scope has a scenario, or an `unsupported`
//! entry that says why with sources discovery read. From contract 12 each scenario also sends
//! an operation at an API version the scope declares for it, unless it is a negative case that
//! names the version as one the service refuses.
use crate::{
    Defect, defect, external, forms,
    registry::Registry,
    scope::{DISCOVERED, items, matching, text},
    sources::{self, normalize},
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The API versions a scope operation declares: its one `api_version`, or each in its list.
fn declared(operation: &Value) -> Vec<&str> {
    match &operation["api_version"] {
        Value::Array(versions) => versions.iter().filter_map(Value::as_str).collect(),
        version => version.as_str().into_iter().collect(),
    }
}

/// The entries of a case's comma-separated `api_version`, each trimmed, empty ones kept.
fn entries(case: &Value) -> impl Iterator<Item = &str> {
    text(case, "api_version").split(',').map(str::trim)
}

/// The versions a case's `api_version` lists, in order: each nonempty entry, `omitted` kept.
/// Coverage, the rerun comparison, and the version-update candidate run read a case's versions
/// through it.
pub(crate) fn listed(case: &Value) -> impl Iterator<Item = &str> {
    entries(case).filter(|version| !version.is_empty())
}

/// The API versions a scenario's case sends: one, or a comma-separated list. A case that sends
/// none says `omitted`, which no operation declares and the check doesn't compare. `malformed`
/// refuses a list with an empty entry or `omitted` in it.
fn sent(case: &Value) -> impl Iterator<Item = &str> {
    listed(case).filter(|version| *version != "omitted")
}

/// Why a case's `api_version` doesn't name the versions its request sends: a comma-separated
/// entry is empty, as in `,` or `7.4,`, or `omitted` appears in a list rather than alone. The
/// pack schema accepts both as nonblank text, and `sent` would read them as fewer versions. The
/// version-update candidate run refuses a traced case's list the same way.
pub(crate) fn malformed(case: &Value) -> Option<&'static str> {
    let entries: Vec<&str> = entries(case).collect();
    if entries.iter().any(|entry| entry.is_empty()) {
        Some("an entry is empty; list each version the request sends, separated by commas")
    } else if entries.len() > 1 && entries.contains(&"omitted") {
        Some("`omitted` stands alone, for a request that sends no version")
    } else {
        None
    }
}

/// The scope items a build must cover: every operation this service provides, and every
/// experience whose choice needs the service's own behavior.
fn in_scope<'v>(
    scope: &'v Value,
    discovery: Option<&'v Value>,
    registry: &Registry,
) -> Vec<&'v str> {
    let operations = items(scope, "operations")
        .iter()
        .filter(|operation| external::provider(operation, discovery, registry).is_none())
        .map(|operation| text(operation, "name"));
    let experiences = items(scope, "experiences")
        .iter()
        .filter(|entry| DISCOVERED.contains(&text(entry, "choice")))
        .map(|entry| text(entry, "experience"));
    operations.chain(experiences).collect()
}

/// The operations, by name, that another service provides: scope operations both steps give
/// the same provider, and operations discovery records as another service's that the scope
/// doesn't list. A scenario names operations without their protocol, so a name this service
/// answers in any protocol stays this service's.
fn provided<'v>(
    scope: &'v Value,
    discovery: Option<&'v Value>,
    registry: &Registry,
) -> BTreeSet<&'v str> {
    let operations = items(scope, "operations");
    let own: BTreeSet<&str> = operations
        .iter()
        .filter(|operation| external::provider(operation, discovery, registry).is_none())
        .map(|operation| text(operation, "name"))
        .collect();
    let agreed = operations
        .iter()
        .filter(|operation| external::provider(operation, discovery, registry).is_some())
        .map(|operation| text(operation, "name"));
    let unscoped = external::entries(discovery)
        .filter(|entry| {
            !operations.iter().any(|operation| {
                matching(operation, std::slice::from_ref(*entry), "name").is_some()
            })
        })
        .map(|entry| text(entry, "name"));
    agreed
        .chain(unscoped)
        .filter(|name| !own.contains(name))
        .collect()
}

/// Every name the scope gives an operation or experience, whatever its choice, and the ID of
/// every use-case requirement it quotes.
pub(crate) fn named(scope: &Value) -> BTreeSet<&str> {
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
/// entry, each `covers` entry refers to something the scope or discovery has, and no scenario
/// tests only operations another service provides. An `unsupported` entry may also
/// name a credential form discovery records, with the same sources.
pub(crate) fn check(
    scenarios: &Value,
    scope: &Value,
    discovery: Option<&Value>,
    registry: &Registry,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    let others = provided(scope, discovery, registry);
    let mut known = named(scope);
    known.extend(external::recorded(discovery));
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
                     service's run writes their scenarios"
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
    for item in in_scope(scope, discovery, registry) {
        if !covered.contains(item) && !declared.contains(item) {
            defects.push(defect(
                "scope-uncovered",
                format!("{item}: no scenario covers it and no `unsupported` entry explains why"),
            ));
        }
    }
    defects
}

/// From contract 12, each scenario covers each operation this service answers only at an API
/// version the scope declares for it, and each case's `api_version` is one version, a
/// comma-separated list with no empty entry, or `omitted` alone. A negative case that shows the
/// service refuses a version names it in `refused_api_version`, which it must send and no
/// covered operation may declare, and isn't held to declare it. An earlier contract accepts any version, as its scenarios were
/// written before a scope could declare more than one.
pub(crate) fn versions(
    scenarios: &Value,
    scope: &Value,
    discovery: Option<&Value>,
    registry: &Registry,
) -> Vec<Defect> {
    let versions: BTreeMap<&str, Vec<&str>> = items(scope, "operations")
        .iter()
        .filter(|operation| external::provider(operation, discovery, registry).is_none())
        .map(|operation| (text(operation, "name"), declared(operation)))
        .collect();
    let mut defects = Vec::new();
    for entry in items(scenarios, "scenarios") {
        let case = &entry["case"];
        let id = text(case, "id");
        let covers: Vec<&str> = items(entry, "covers")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        if let Some(reason) = malformed(case) {
            defects.push(defect(
                "api-version-malformed",
                format!("{id}: `{}`: {reason}", text(case, "api_version")),
            ));
        }
        let refused = entry["refused_api_version"].as_str();
        if let Some(refused) = refused {
            let kind = text(case, "kind");
            let mut invalid = Vec::new();
            if kind != "negative" {
                invalid.push(format!("its case is {kind}, not negative"));
            }
            if !sent(case).any(|version| version == refused) {
                invalid.push(format!("its case sends {}", text(case, "api_version")));
            }
            invalid.extend(
                covers
                    .iter()
                    .filter(|item| versions.get(*item).is_some_and(|v| v.contains(&refused)))
                    .map(|item| format!("the scope declares {item} at it")),
            );
            for reason in invalid {
                defects.push(defect(
                    "api-version-refusal-invalid",
                    format!("{id}: it refuses {refused}, but {reason}"),
                ));
            }
        }
        let refused = refused.filter(|_| text(case, "kind") == "negative");
        for &item in &covers {
            let Some(listed) = versions.get(item) else {
                continue;
            };
            for version in
                sent(case).filter(|version| !listed.contains(version) && Some(*version) != refused)
            {
                defects.push(defect(
                    "api-version-undeclared",
                    format!(
                        "{id}: {item} at {version}; the scope declares it at {}",
                        listed.join(", ")
                    ),
                ));
            }
        }
    }
    defects
}
