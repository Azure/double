//! Operations a released client calls on another service: discovery records each one with the
//! service that provides it and the client source that sends it, and the scenarios leave its
//! behavior to that service's run.
use crate::{
    Defect, defect,
    scope::{items, matching, text},
    sources::{normalize, repository},
};
use serde_json::Value;

/// The service that answers a scope operation on another service's behalf: the operation's own
/// `provided_by`, or the provider discovery records for it.
pub(crate) fn provider<'v>(operation: &'v Value, discovery: Option<&'v Value>) -> Option<&'v str> {
    let named = text(operation, "provided_by").trim();
    if !named.is_empty() {
        return Some(named);
    }
    let entry = matching(operation, items(discovery?, "external_operations"), "name")?;
    Some(text(entry, "provided_by").trim())
}

/// Every operation discovery records as another service's, by name.
pub(crate) fn recorded(discovery: Option<&Value>) -> impl Iterator<Item = &str> {
    discovery
        .map_or(&[][..], |discovery| items(discovery, "external_operations"))
        .iter()
        .map(|entry| text(entry, "name"))
}

/// Each recorded operation names a service other than this one, and a source in a released
/// client this discovery analyzed, at the commit it analyzed.
pub(crate) fn check(discovery: &Value) -> Vec<Defect> {
    let service = text(discovery, "service").trim();
    let analyzed: Vec<String> = items(discovery, "clients")
        .iter()
        .filter(|client| {
            !text(client, "repository").trim().is_empty()
                && !text(client, "commit").trim().is_empty()
        })
        .map(|client| {
            let base = repository(text(client, "repository"));
            let commit = text(client, "commit").trim();
            format!("{}/", normalize(&format!("{base}/blob/{commit}")))
        })
        .collect();
    let mut defects = Vec::new();
    for entry in items(discovery, "external_operations") {
        let name = text(entry, "name");
        let provider = text(entry, "provided_by").trim();
        if provider.eq_ignore_ascii_case(service) {
            defects.push(defect(
                "external-self",
                format!("{name}: provided_by names {service}, the service this run builds"),
            ));
        }
        let sourced = items(entry, "sources")
            .iter()
            .filter_map(Value::as_str)
            .map(normalize)
            .any(|source| analyzed.iter().any(|base| source.starts_with(base)));
        if !sourced {
            defects.push(defect(
                "external-unsourced",
                format!(
                    "{name}: cite the released client file that sends it, as \
                     <repository>/blob/<commit>/<path> for a client discovery analyzed"
                ),
            ));
        }
    }
    defects
}
