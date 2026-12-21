use serde_json::{Value, json};

use super::report;

const DEPENDENCY: &str = "verification results:: 2408 verified, 0 errors\n";

fn root() -> Value {
    json!({
        "verus": {"version": "pinned"},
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

#[test]
fn counts_only_one_complete_root_after_the_dependency_summary() {
    let output = format!("{DEPENDENCY}{}", root());
    assert_eq!(report(&output, "pinned").unwrap(), 2);
    for bad in ["", DEPENDENCY, "{", &format!("{output}{}", root())] {
        report(bad, "pinned").unwrap_err();
    }
    report(&output, "different").unwrap_err();
}

#[test]
fn rejects_partial_failed_empty_and_malformed_results() {
    for (field, invalid) in [
        ("is-verifying-entire-crate", json!(false)),
        ("encountered-error", json!(true)),
        ("encountered-vir-error", json!(true)),
        ("success", json!(false)),
        ("verified", json!(0)),
        ("verified", json!("1")),
        ("errors", json!(1)),
        ("errors", Value::Null),
    ] {
        let mut data = root();
        data["verification-results"][field] = invalid;
        report(&format!("{DEPENDENCY}{data}"), "pinned").unwrap_err();
    }
}

#[test]
fn requires_the_successful_executable_even_when_other_functions_pass() {
    for (field, invalid) in [
        ("function", json!("another::Precondition::check")),
        ("mode:", json!("proof")),
        ("mode:", Value::Null),
        ("success", json!(false)),
    ] {
        let mut data = root();
        data["times-ms"]["smt"]["smt-run-module-times"][0]["function-breakdown"][1][field] =
            invalid;
        report(&format!("{DEPENDENCY}{data}"), "pinned").unwrap_err();
    }
}
