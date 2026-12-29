#[path = "../../tests/support/verus_report.rs"]
mod fixture;

use serde_json::{Value, json};

use super::list::Target;
use super::report;
use fixture::DEPENDENCY;

const DECISION: &str = "azure_double_state::Precondition::check";

fn root() -> Value {
    fixture::root("pinned")
}

fn targets(names: &[&str]) -> Vec<Target> {
    names
        .iter()
        .map(|name| Target {
            function: (*name).to_owned(),
            reported: (*name).to_owned(),
        })
        .collect()
}

#[test]
fn counts_only_one_complete_root_after_an_optional_dependency_summary() {
    let decision = targets(&[DECISION]);
    let output = format!("{DEPENDENCY}{}", root());
    let first = report(&output, "pinned", &decision).unwrap();
    assert_eq!((first.dependency, first.verified), (true, 2));
    let later = report(&root().to_string(), "pinned", &decision).unwrap();
    assert_eq!((later.dependency, later.verified), (false, 2));
    for bad in [
        "",
        DEPENDENCY,
        "{",
        &format!("{output}{}", root()),
        &format!("verification results:: 0 verified, 0 errors\n{}", root()),
        &format!("verification results:: 9 verified, 1 errors\n{}", root()),
    ] {
        report(bad, "pinned", &decision).unwrap_err();
    }
    report(&output, "different", &decision).unwrap_err();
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
        report(
            &format!("{DEPENDENCY}{data}"),
            "pinned",
            &targets(&[DECISION]),
        )
        .unwrap_err();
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
        report(
            &format!("{DEPENDENCY}{data}"),
            "pinned",
            &targets(&[DECISION]),
        )
        .unwrap_err();
    }
}

#[test]
fn requires_exactly_one_result_for_each_listed_function() {
    let both = targets(&["a::f", "a::g"]);
    report(
        &fixture::with("pinned", &["a::f", "a::g"]).to_string(),
        "pinned",
        &both,
    )
    .unwrap();
    for functions in [&["a::f"][..], &["a::f", "a::g", "a::g"], &["a::f", "b::g"]] {
        let data = fixture::with("pinned", functions).to_string();
        let error = report(&data, "pinned", &both).unwrap_err().to_string();
        assert!(error.contains("a::g in exec mode"), "{error}");
    }
    // A proof package that builds a module reports the module's functions at its root.
    let renamed = [Target {
        function: "a::paging::range".to_owned(),
        reported: "a::range".to_owned(),
    }];
    report(
        &fixture::with("pinned", &["a::range"]).to_string(),
        "pinned",
        &renamed,
    )
    .unwrap();
    let data = fixture::with("pinned", &["a::paging::range"]).to_string();
    let error = report(&data, "pinned", &renamed).unwrap_err().to_string();
    assert!(
        error.contains("a::paging::range in exec mode, reported as a::range"),
        "{error}"
    );
}
