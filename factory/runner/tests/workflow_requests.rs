//! The planning and SDK and API version workflows validate, and the runner walks them.
#![cfg(test)]

#[path = "support/walk.rs"]
mod walk;

use serde_json::{Value, json};
use std::fs;
use walk::{Walk, validate};

const PLAN_INPUTS: &[&str] = &[
    "request",
    "coverage",
    "project-base",
    "permissions",
    "references",
];

const UPDATE_INPUTS: &[&str] = &[
    "service",
    "candidate",
    "tested",
    "sources",
    "package",
    "target-base",
    "references",
];

fn froms(walk: &Walk) -> Vec<String> {
    walk.transitions()
        .into_iter()
        .map(|(from, ..)| from)
        .collect()
}

#[test]
fn request_workflows_validate() {
    for (name, steps) in [("planning", 4), ("version-update", 4)] {
        let out = validate(name);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{name}: {stderr}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            format!("workflow `{name}` is valid: {steps} steps\n")
        );
    }
}

/// A plan request returns the ordered plan and starts no service build.
#[test]
fn plan_only_request_starts_no_build() {
    let walk = Walk::new("planning", "plan-only", &[], PLAN_INPUTS);
    let order = walk.dispatches(&[
        ("identify-the-work", json!({ "nothing_ready": false })),
        ("order-the-changes", json!({ "plan_only": true })),
    ]);
    assert_eq!(
        order,
        [
            ("identify-the-work".to_owned(), "Linden".to_owned()),
            ("order-the-changes".to_owned(), "Sage".to_owned()),
        ]
    );
    assert_eq!(walk.next(), Value::String("run `walk` is complete".into()));
    assert_eq!(froms(&walk), ["identify-the-work", "order-the-changes"]);
}

/// When only the contributor can choose a use case and no service is ready, the plan holds.
#[test]
fn plan_holds_for_a_contributor_choice() {
    let walk = Walk::new("planning", "plan-choice", &[], PLAN_INPUTS);
    walk.dispatches(&[("identify-the-work", json!({ "nothing_ready": true }))]);
    let held = walk.next();
    assert_eq!(held["blocked"]["step"], "identify-the-work", "{held}");
    assert_eq!(walk.status()["repairs"], json!([]));
}

/// A failed child returns the dispatch for another attempt, and a passing dispatch is not
/// completion: the plan completes only after the collected results pass their check.
#[test]
fn plan_completes_only_after_collecting_every_child() {
    let walk = Walk::new("planning", "plan-build", &[], PLAN_INPUTS);
    walk.dispatches(&[
        ("identify-the-work", json!({ "nothing_ready": false })),
        ("order-the-changes", json!({ "plan_only": false })),
    ]);
    let child = walk.next();
    assert_eq!(child["workflow"], "service-build", "{child}");
    walk.submit("dispatch-ready-work", &json!({ "child": "failed" }), false);
    let retry = walk.next();
    assert_eq!(
        (retry["step"].as_str(), retry["attempt"].as_u64()),
        (Some("dispatch-ready-work"), Some(2)),
        "{retry}"
    );
    walk.submit("dispatch-ready-work", &json!({ "child": "passed" }), true);
    let collect = walk.next();
    assert_eq!(
        (collect["step"].as_str(), collect["agent"].as_str()),
        (Some("collect-results"), Some("Ellis")),
        "{collect}"
    );
    walk.submit("collect-results", &json!({ "combined": "missing" }), false);
    let redispatch = walk.next();
    assert_eq!(
        (redispatch["step"].as_str(), redispatch["attempt"].as_u64()),
        (Some("dispatch-ready-work"), Some(3)),
        "a missing child is dispatched again before results are collected again: {redispatch}"
    );
    walk.submit("dispatch-ready-work", &json!({ "child": "passed" }), true);
    walk.dispatches(&[("collect-results", json!({ "combined": "passed" }))]);
    assert_eq!(walk.next(), Value::String("run `walk` is complete".into()));
    let transitions = walk.transitions();
    for (from, to, passed) in [
        ("dispatch-ready-work", "dispatch-ready-work", false),
        ("collect-results", "dispatch-ready-work", false),
        ("collect-results", "complete", true),
    ] {
        assert!(
            transitions
                .iter()
                .any(|(f, t, p, _)| (f.as_str(), t.as_str(), *p) == (from, to, passed)),
            "missing {from} -> {to}: {transitions:?}"
        );
    }
}

/// A candidate whose required scenarios pass is added to coverage.
#[test]
fn passing_candidate_records_coverage() {
    let walk = Walk::new("version-update", "update-pass", &[], UPDATE_INPUTS);
    let order = walk.dispatches(&[("compare-versions", json!({ "compared": true }))]);
    assert_eq!(order[0].1, "Marin");
    let record = walk.dispatches(&[("record-coverage", json!({ "supported": true }))]);
    assert_eq!(record[0].1, "Sage");
    assert_eq!(walk.next(), Value::String("run `walk` is complete".into()));
    assert_eq!(
        froms(&walk),
        [
            "compare-versions",
            "exercise-the-candidate",
            "record-coverage"
        ]
    );
}

/// A failed candidate calls the service build. Its tested change holds the run until the
/// tested package is supplied; the candidate then runs again against that package.
#[test]
fn candidate_difference_calls_the_service_build() {
    let walk = Walk::new(
        "version-update",
        "update-difference",
        &["exercise-the-candidate"],
        UPDATE_INPUTS,
    );
    walk.dispatches(&[("compare-versions", json!({ "compared": true }))]);
    let order = walk.dispatches(&[("resolve-a-difference", json!({ "gap": false }))]);
    assert_eq!(order[0].1, "service-build");
    let held = walk.next();
    assert_eq!(held["blocked"]["step"], "resolve-a-difference", "{held}");
    assert!(
        !froms(&walk).contains(&"record-coverage".to_owned()),
        "a failed candidate must not be recorded as supported"
    );

    // The rebuilt package passes the candidate's scenarios.
    let work = walk.root.join("work");
    fs::write(work.join("pass/exercise-the-candidate.json"), "{}\n").unwrap();
    let package = walk.root.join("tested-package");
    fs::write(&package, "rebuilt\n").unwrap();
    let supplied = walk.ok(
        "supply",
        &["--input", &format!("package={}", package.display())],
    );
    assert_eq!(supplied.trim(), "input `package` changed");
    walk.dispatches(&[("record-coverage", json!({ "supported": true }))]);
    assert_eq!(walk.next(), Value::String("run `walk` is complete".into()));
    let transitions = walk.transitions();
    assert!(
        transitions.contains(&(
            "exercise-the-candidate".to_owned(),
            "resolve-a-difference".to_owned(),
            false,
            false
        )),
        "{transitions:?}"
    );
    assert_eq!(
        walk.status()["repairs"][0]["step"],
        "exercise-the-candidate"
    );
}
