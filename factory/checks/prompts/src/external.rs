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
    sources::{at_commit, blob, normalize, page},
};
use serde_json::Value;

/// The discovery arrays that record another service's operations.
const RECORDS: [&str; 2] = ["external_operations", "dependencies"];

/// Where a dependency's documentation may live: Microsoft Learn's host, and the REST
/// specifications repository, at a pinned commit.
const LEARN: &str = "learn.microsoft.com";
const SPECS: &str = "Azure/azure-rest-api-specs";

/// Every entry discovery records as another service's operation.
pub(crate) fn entries(discovery: Option<&Value>) -> impl Iterator<Item = &Value> {
    RECORDS
        .into_iter()
        .flat_map(move |key| discovery.map_or(&[][..], |discovery| items(discovery, key)))
}

/// The entry in which discovery records a scope operation as another service's.
pub(crate) fn entry<'v>(operation: &Value, discovery: &'v Value) -> Option<&'v Value> {
    RECORDS
        .iter()
        .find_map(|key| matching(operation, items(discovery, key), "name"))
}

/// The registered service that answers a scope operation on another service's behalf. Both
/// steps must agree: select-scope's `provided_by` and the provider of discovery's entry for the
/// operation resolve to the same registered service. Otherwise the operation is this service's.
pub(crate) fn provider<'r>(
    operation: &Value,
    discovery: Option<&Value>,
    registry: &'r Registry,
) -> Option<&'r str> {
    let scoped = registry.resolve(text(operation, "provided_by"))?;
    let recorded = registry.resolve(text(entry(operation, discovery?)?, "provided_by"))?;
    (scoped == recorded).then_some(scoped)
}

/// `provider-mismatch` when discovery records a scope operation as another service's and
/// select-scope gives no provider for it, or a provider that resolves to a different registered
/// service. An unregistered provider is reported as `provider-unregistered` instead.
pub(crate) fn mismatch(operation: &Value, entry: &Value, registry: &Registry) -> Option<Defect> {
    let name = text(operation, "name");
    let given = text(operation, "provided_by").trim();
    let recorded = text(entry, "provided_by").trim();
    let resolved = registry.resolve(recorded)?;
    let detail = if given.is_empty() {
        format!(
            "{name}: discovery records it as provided by {recorded}, and select-scope gives no \
             provided_by; record it under contract.operations when this service answers it"
        )
    } else if registry
        .resolve(given)
        .is_some_and(|scoped| scoped != resolved)
    {
        format!(
            "{name}: select-scope gives provided_by {given}, and discovery records {recorded}; \
             both must be the same registered service"
        )
    } else {
        return None;
    };
    Some(defect("provider-mismatch", detail))
}

/// Every operation discovery records as another service's, by name.
pub(crate) fn recorded(discovery: Option<&Value>) -> impl Iterator<Item = &str> {
    entries(discovery).map(|entry| text(entry, "name"))
}

/// `provider-unregistered` when `provider` resolves to no service the registry lists.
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

/// `provider-self` when select-scope gives `provider`, the provider of the scope operation `name`,
/// as the service the run builds: an operation that service already serves isn't provided by
/// another service.
pub(crate) fn own(
    name: &str,
    provider: &str,
    service: &str,
    registry: &Registry,
) -> Option<Defect> {
    registry.is_self(provider, service).then(|| {
        defect(
            "provider-self",
            format!(
                "{name}: provided_by is {provider}, the service this run builds; an operation \
                 the service under build already serves isn't provided by another service, so \
                 leave provided_by out"
            ),
        )
    })
}

/// `dependency-untraced` when discovery records a scope operation as a dependency without
/// citing the page select-scope gives as the operation's `source`. Locations compare
/// normalized, so the anchor and letter case don't matter.
pub(crate) fn untraced(operation: &Value, discovery: &Value) -> Option<Defect> {
    let entry = matching(operation, items(discovery, "dependencies"), "name")?;
    let location = text(&operation["source"], "location");
    let wanted = normalize(location);
    let traced = !wanted.is_empty()
        && items(entry, "sources")
            .iter()
            .filter_map(Value::as_str)
            .any(|source| normalize(source) == wanted);
    (!traced).then(|| {
        defect(
            "dependency-untraced",
            format!(
                "{}: cite {location}, the page select-scope gives as this operation's source",
                text(operation, "name")
            ),
        )
    })
}

/// Whether `source` is a released client file this discovery analyzed, at the commit it
/// analyzed.
fn client_file(source: &str, discovery: &Value) -> bool {
    items(discovery, "clients")
        .iter()
        .any(|client| at_commit(source, text(client, "repository"), text(client, "commit")))
}

/// Whether `source` is Microsoft's documentation: a Learn page, with a path past the site root,
/// or a REST specification file at a 40-digit commit.
fn documentation(source: &str) -> bool {
    page(source)
        .is_some_and(|(host, path)| host == LEARN && path.iter().any(|part| !part.is_empty()))
        || blob(source, SPECS).is_some_and(|(commit, _)| {
            commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit())
        })
}

/// Each recorded operation gives a registered service other than this one as its provider. A client's call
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
                    format!("{name}: provided_by is {service}, the service this run builds"),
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
