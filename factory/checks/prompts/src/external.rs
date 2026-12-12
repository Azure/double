//! Operations another service provides. A released client may call one, such as the token
//! endpoint or ARM cloud metadata: discovery records it under `external_operations` with the
//! client source that sends it. The service itself may send one, as a resource server fetches
//! the authority's signing keys: discovery records it under `dependencies` with the Microsoft
//! documentation that says the service sends it. Either way the scenarios leave its behavior to
//! the providing service's run, and the provider is a service the registry lists.
use crate::{
    Defect, defect,
    registry::Registry,
    scope::{items, matching, text},
    sources::{normalize, repository},
};
use serde_json::Value;

/// The discovery arrays that record another service's operations.
const RECORDS: [&str; 2] = ["external_operations", "dependencies"];

/// The locations a dependency's documentation may live under, normalized: Microsoft Learn, and
/// the REST specifications at a pinned commit.
const LEARN: &str = "https://learn.microsoft.com/";
const SPECS: &str = "https://github.com/azure/azure-rest-api-specs/blob/";

/// Every entry discovery records as another service's operation.
fn entries(discovery: Option<&Value>) -> impl Iterator<Item = &Value> {
    RECORDS
        .into_iter()
        .flat_map(move |key| discovery.map_or(&[][..], |discovery| items(discovery, key)))
}

/// The service that answers a scope operation on another service's behalf: the operation's own
/// `provided_by`, or the provider discovery records for it.
pub(crate) fn provider<'v>(operation: &'v Value, discovery: Option<&'v Value>) -> Option<&'v str> {
    let named = text(operation, "provided_by").trim();
    if !named.is_empty() {
        return Some(named);
    }
    let discovery = discovery?;
    let entry = matching(operation, items(discovery, "external_operations"), "name")
        .or_else(|| matching(operation, items(discovery, "dependencies"), "name"))?;
    Some(text(entry, "provided_by").trim())
}

/// Whether discovery records a scope operation as another service's.
pub(crate) fn found(operation: &Value, discovery: &Value) -> bool {
    RECORDS
        .iter()
        .any(|key| matching(operation, items(discovery, key), "name").is_some())
}

/// Every operation discovery records as another service's, by name.
pub(crate) fn recorded(discovery: Option<&Value>) -> impl Iterator<Item = &str> {
    entries(discovery).map(|entry| text(entry, "name"))
}

/// `provider-unregistered` when `provider` names no service the registry lists.
pub(crate) fn unregistered(name: &str, provider: &str, registry: &Registry) -> Option<Defect> {
    registry.resolve(provider).is_none().then(|| {
        defect(
            "provider-unregistered",
            format!(
                "{name}: {provider}; write the providing service's short name from \
                 docs/services/services.yaml"
            ),
        )
    })
}

/// Whether `source` is a released client file this discovery analyzed, at the commit it
/// analyzed.
fn client_file(source: &str, discovery: &Value) -> bool {
    let source = normalize(source);
    items(discovery, "clients")
        .iter()
        .filter(|client| {
            !text(client, "repository").trim().is_empty()
                && !text(client, "commit").trim().is_empty()
        })
        .any(|client| {
            let base = repository(text(client, "repository"));
            let commit = text(client, "commit").trim();
            source.starts_with(&format!("{}/", normalize(&format!("{base}/blob/{commit}"))))
        })
}

/// Whether `source` is Microsoft's documentation: a Learn page, or a REST specification file at
/// a 40-digit commit.
fn documentation(source: &str) -> bool {
    let source = normalize(source);
    if source.starts_with(LEARN) {
        return true;
    }
    source.strip_prefix(SPECS).is_some_and(|rest| {
        rest.split_once('/').is_some_and(|(commit, path)| {
            commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()) && !path.is_empty()
        })
    })
}

/// Each recorded operation names a registered service other than this one. A client's call
/// cites the released client file that sends it; the service's own request cites Microsoft's
/// documentation that says the service sends it.
pub(crate) fn check(discovery: &Value, registry: &Registry) -> Vec<Defect> {
    let service = text(discovery, "service").trim();
    let mut defects = Vec::new();
    for (key, own, unsourced) in [
        ("external_operations", "external-self", "external-unsourced"),
        ("dependencies", "dependency-self", "dependency-unsourced"),
    ] {
        for entry in items(discovery, key) {
            let name = text(entry, "name");
            let provider = text(entry, "provided_by").trim();
            defects.extend(unregistered(name, provider, registry));
            if registry.is_self(provider, service) {
                defects.push(defect(
                    own,
                    format!("{name}: provided_by names {service}, the service this run builds"),
                ));
            }
            let mut cited = items(entry, "sources").iter().filter_map(Value::as_str);
            let (sourced, wanted) = if key == "dependencies" {
                (
                    cited.any(documentation),
                    "cite the Microsoft Learn page or REST specification file, at its commit, \
                     that says this service sends the request",
                )
            } else {
                (
                    cited.any(|source| client_file(source, discovery)),
                    "cite the released client file that sends it, as \
                     <repository>/blob/<commit>/<path> for a client discovery analyzed",
                )
            };
            if !sourced {
                defects.push(defect(unsourced, format!("{name}: {wanted}")));
            }
        }
    }
    defects
}
