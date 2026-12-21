//! A reduced successful result for the parser and the input-change control.

use serde_json::{Value, json};

pub(super) const DEPENDENCY: &str = "verification results:: 2408 verified, 0 errors\n";

pub(super) fn root(version: &str) -> Value {
    json!({
        "verus": {"version": version},
        "verification-results": {
            "encountered-error": false, "encountered-vir-error": false,
            "is-verifying-entire-crate": true, "success": true, "verified": 2, "errors": 0
        },
        "times-ms": {"smt": {"smt-run-module-times": [{"function-breakdown": [
            {"function": "azure_double_state::Version::eq", "mode:": "exec", "success": true},
            {"function": "azure_double_state::Precondition::check", "mode:": "exec", "success": true}
        ]}]}}
    })
}
