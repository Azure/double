//! The scope operations another service provides, listed for discovery before it runs. Discovery
//! must record each one under `external_operations` or `dependencies`, and the scope check
//! fails an operation it leaves out, so the list lets the first attempt cover them all.
use crate::{
    registry::Registry,
    scope::{items, text},
};
use serde_json::Value;

/// The operations of `scope` that have a `provided_by`, in scope order, each as `name: provided
/// by SHORT`, where SHORT is the provider's short name in the registry, or the text the scope
/// gives when the registry doesn't list it. A scope without such an operation prints `none`.
pub(crate) fn list(scope: &Value, registry: &Registry) -> String {
    let lines: Vec<String> = items(scope, "operations")
        .iter()
        .filter_map(|operation| {
            let given = text(operation, "provided_by").trim();
            let short = registry.resolve(given).unwrap_or(given);
            (!given.is_empty())
                .then(|| format!("{}: provided by {short}\n", text(operation, "name")))
        })
        .collect();
    if lines.is_empty() {
        "none\n".to_owned()
    } else {
        lines.concat()
    }
}
