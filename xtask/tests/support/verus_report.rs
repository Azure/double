//! Reduced successful results for the parser and the checker's controls.

use serde_json::{Value, json};

pub(super) const DEPENDENCY: &str = "verification results:: 2408 verified, 0 errors\n";

/// A result for one root that lists the given executable functions.
pub(super) fn with(version: &str, functions: &[&str]) -> Value {
    let breakdown: Vec<_> = functions
        .iter()
        .map(|f| json!({"function": f, "mode:": "exec", "success": true}))
        .collect();
    json!({
        "verus": {"version": version},
        "verification-results": {
            "encountered-error": false, "encountered-vir-error": false,
            "is-verifying-entire-crate": true, "success": true,
            "verified": functions.len(), "errors": 0
        },
        "times-ms": {"smt": {"smt-run-module-times": [{"function-breakdown": breakdown}]}}
    })
}

pub(super) fn root(version: &str) -> Value {
    with(
        version,
        &[
            "azure_double_state::Version::eq",
            "azure_double_state::Precondition::check",
        ],
    )
}
