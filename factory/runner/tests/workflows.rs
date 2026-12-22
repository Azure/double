//! The service-build workflow validates, and the runner walks it in the designed order.
#![cfg(test)]

#[path = "support/walk.rs"]
mod walk;

use serde_json::{Value, json};
use std::fs;
use walk::{Walk, validate};

const SERVICE_INPUTS: &[&str] = &[
    "service",
    "use-case",
    "target-base",
    "versions",
    "references",
];

/// The agent steps of the numbered procedure, in order, with their performers.
const SERVICE_AGENTS: &[(&str, &str)] = &[
    ("select-scope", "Linden"),
    ("discover-behavior", "Marin"),
    ("write-and-validate-scenarios", "Sage"),
    ("build-protocol-crates", "Rowan"),
    ("build-the-fake", "Rowan"),
    ("check-and-repair", "Ellis"),
    ("write-service-docs", "Iris"),
];

fn agent_outputs() -> Vec<(&'static str, Value)> {
    SERVICE_AGENTS
        .iter()
        .map(|(step, _)| match *step {
            "select-scope" => (*step, json!({ "official_implementation": false })),
            "write-and-validate-scenarios" => (*step, json!({ "awaiting_reference": false })),
            "build-the-fake" => (*step, json!({ "scenario_review": false })),
            _ => (*step, json!({ "step": step })),
        })
        .collect()
}

fn edge(from: &str, to: &str, passed: bool, reused: bool) -> (String, String, bool, bool) {
    (from.to_owned(), to.to_owned(), passed, reused)
}

/// Documenting a finished run writes the page, then replays its demonstrations on the image
/// that run accepted before the run completes, as the production workflow does.
#[test]
fn service_docs_replays_the_page_before_completing() {
    let out = validate("service-docs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "validate failed: {stderr}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "workflow `service-build` is valid: 2 steps\n"
    );

    let inputs = [
        "select-scope",
        "discover-behavior",
        "write-and-validate-scenarios",
        "build-the-fake",
        "check-and-repair",
        "run-acceptance",
    ];
    let walk = Walk::new("service-docs", "service-docs", &[], &inputs);
    let order = walk.dispatches(&[(
        "write-service-docs",
        json!({ "step": "write-service-docs" }),
    )]);
    assert_eq!(
        order,
        [("write-service-docs".to_owned(), "Iris".to_owned())]
    );
    assert_eq!(walk.next(), Value::String("run `walk` is complete".into()));
    let visited: Vec<(String, String)> = walk
        .transitions()
        .into_iter()
        .map(|(from, to, ..)| (from, to))
        .collect();
    let pair = |from: &str, to: &str| (from.to_owned(), to.to_owned());
    assert_eq!(
        visited,
        [
            pair("write-service-docs", "replay-demonstrations"),
            pair("replay-demonstrations", "complete"),
        ]
    );
}

#[test]
fn service_build_validates() {
    let out = validate("service-build");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "validate failed: {stderr}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "workflow `service-build` is valid: 13 steps\n"
    );

    // The passing walk follows the numbered steps, replays the page's demonstrations after the
    // docs step, and completes with every check.
    // Without a reference authorization the scenarios lock and the run continues to the build.
    let walk = Walk::new("service-build", "service-pass", &[], SERVICE_INPUTS);
    let order = walk.dispatches(&agent_outputs());
    let expected: Vec<(String, String)> = SERVICE_AGENTS
        .iter()
        .map(|(step, agent)| ((*step).to_owned(), (*agent).to_owned()))
        .collect();
    assert_eq!(order, expected);
    let publish = walk.dispatches(&[("publish-results", json!({ "published": true }))]);
    assert_eq!(publish[0].1, "Sage");
    assert_eq!(walk.next(), Value::String("run `walk` is complete".into()));
    let visited: Vec<String> = walk
        .transitions()
        .into_iter()
        .map(|(from, ..)| from)
        .collect();
    assert_eq!(
        visited,
        [
            "select-scope",
            "discover-behavior",
            "write-and-validate-scenarios",
            "build-protocol-crates",
            "register-service",
            "build-the-fake",
            "check-and-repair",
            "run-acceptance",
            "write-service-docs",
            "replay-demonstrations",
            "publish-results",
        ]
    );
}

/// A service build started without `--budget` is authorized 200 units, which is 2,000 AI
/// credits, about $20, at copilot-dispatch's default of 10 AI credits per unit.
#[test]
fn service_build_defaults_to_two_thousand_ai_credits() {
    let walk = Walk::budgeted("service-build", "service-budget", &[], SERVICE_INPUTS, None);
    let budget = json!({ "authorized": 200, "spent": 0, "reserved": 0 });
    assert_eq!(walk.status()["budget"], budget);
}

/// `--budget` overrides the workflow's budget.
#[test]
fn budget_option_overrides_the_service_build_budget() {
    let walk = Walk::budgeted(
        "service-build",
        "service-own",
        &[],
        SERVICE_INPUTS,
        Some("7"),
    );
    let budget = json!({ "authorized": 7, "spent": 0, "reserved": 0 });
    assert_eq!(walk.status()["budget"], budget);
}

#[test]
fn failed_acceptance_returns_to_check_and_repair() {
    let walk = Walk::new(
        "service-build",
        "service-fail",
        &["run-acceptance"],
        SERVICE_INPUTS,
    );
    // The docs step comes after acceptance, so a failed acceptance run never dispatches it.
    let before_docs: Vec<_> = agent_outputs()
        .into_iter()
        .filter(|(step, _)| *step != "write-service-docs")
        .collect();
    walk.dispatches(&before_docs);
    walk.next();
    let transitions = walk.transitions();
    assert!(
        transitions.contains(&edge("run-acceptance", "check-and-repair", false, false)),
        "{transitions:?}"
    );
    assert!(
        transitions
            .iter()
            .all(|(_, to, ..)| to != "publish-results" && to != "write-service-docs"),
        "a failed acceptance run must not document or publish: {transitions:?}"
    );
    let status = walk.status();
    let repair = &status["repairs"][0];
    assert_eq!(repair["step"], "run-acceptance");
    assert_eq!(repair["role"], "Ellis");
}

/// An authorized reference run without a result holds the run, explicitly, at the scenarios
/// step. The changed `references` input resumes the same run there.
#[test]
fn authorized_reference_holds_until_its_result() {
    let walk = Walk::new("service-build", "service-hold", &[], SERVICE_INPUTS);
    let agents = agent_outputs();
    walk.dispatches(&agents[..2]);
    walk.dispatches(&[(
        "write-and-validate-scenarios",
        json!({ "awaiting_reference": true }),
    )]);
    let held = walk.next();
    assert_eq!(
        held["blocked"]["step"], "write-and-validate-scenarios",
        "{held}"
    );
    assert_eq!(
        walk.transitions().last(),
        Some(&edge(
            "write-and-validate-scenarios",
            "blocked",
            true,
            false
        ))
    );
    assert_eq!(walk.status()["repairs"], json!([]));

    let result = walk.root.join("references-with-result");
    fs::write(&result, "{\"result\": \"passed\"}\n").unwrap();
    let supplied = walk.ok(
        "supply",
        &["--input", &format!("references={}", result.display())],
    );
    assert_eq!(supplied.trim(), "input `references` changed");
    let order = walk.dispatches(&[
        (
            "write-and-validate-scenarios",
            json!({ "awaiting_reference": false }),
        ),
        (
            "build-protocol-crates",
            json!({ "step": "build-protocol-crates" }),
        ),
        ("build-the-fake", json!({ "scenario_review": false })),
    ]);
    assert_eq!(order[0].1, "Sage");
    let reused: Vec<String> = walk
        .transitions()
        .into_iter()
        .filter(|(.., reused)| *reused)
        .map(|(from, ..)| from)
        .collect();
    assert_eq!(reused, ["select-scope", "discover-behavior"]);
}

/// A scope the check rejects, such as one with an operation over a protocol that publishes no
/// contract, returns to scope selection rather than discovery. The next scope, with the client's
/// documented alternative, goes on through the build.
#[test]
fn rejected_scope_returns_to_scope_selection() {
    let walk = Walk::new("service-build", "service-rescope", &[], SERVICE_INPUTS);
    assert_eq!(walk.next()["step"], "select-scope");
    let unpublished = json!({ "official_implementation": false, "protocol": "unpublished" });
    walk.submit("select-scope", &unpublished, false);
    let order = walk.dispatches(&agent_outputs());
    assert_eq!(order.len(), SERVICE_AGENTS.len());
    let transitions = walk.transitions();
    assert_eq!(
        transitions[..2],
        [
            edge("select-scope", "select-scope", false, false),
            edge("select-scope", "discover-behavior", true, false),
        ],
        "{transitions:?}"
    );
}

/// A builder that disputes a locked expectation holds the run for scenario review; it gets no
/// repair task and the run doesn't go on to evaluation.
#[test]
fn disputed_expectation_holds_for_scenario_review() {
    let walk = Walk::new("service-build", "service-review", &[], SERVICE_INPUTS);
    let agents = agent_outputs();
    walk.dispatches(&agents[..4]);
    walk.dispatches(&[("build-the-fake", json!({ "scenario_review": true }))]);
    let held = walk.next();
    assert_eq!(held["blocked"]["step"], "build-the-fake", "{held}");
    assert_eq!(walk.status()["repairs"], json!([]));
    let transitions = walk.transitions();
    assert!(
        transitions
            .iter()
            .all(|(_, to, ..)| to != "check-and-repair"),
        "{transitions:?}"
    );
}

/// The `official` outcome calls official integration and completes with its result.
#[test]
fn official_outcome_calls_official_integration() {
    let walk = Walk::new("service-build", "service-official", &[], SERVICE_INPUTS);
    walk.dispatches(&[("select-scope", official_scope("official"))]);
    let order = walk.dispatches(&[("official-integration", json!({ "integrated": true }))]);
    assert_eq!(order[0].1, "official-integration");
    assert_eq!(walk.next(), Value::String("run `walk` is complete".into()));
    // No double is built, so no step registers the service.
    let visited: Vec<String> = walk
        .transitions()
        .into_iter()
        .map(|(from, ..)| from)
        .collect();
    assert_eq!(visited, ["select-scope", "official-integration"]);
}

/// The steps that build the double after scope selection, or after the official integration
/// under `both`: the service is registered after its protocol crates and before its build.
const DOUBLE_BUILD: [&str; 10] = [
    "discover-behavior",
    "write-and-validate-scenarios",
    "build-protocol-crates",
    "register-service",
    "build-the-fake",
    "check-and-repair",
    "run-acceptance",
    "write-service-docs",
    "replay-demonstrations",
    "publish-results",
];

/// The `both` outcome calls official integration, then builds the double in the same run. The
/// scenarios and the published result read the official side's checked result.
#[test]
fn both_outcome_integrates_then_builds_the_double() {
    let walk = Walk::new("service-build", "service-both", &[], SERVICE_INPUTS);
    let order = walk.dispatches(&[
        ("select-scope", official_scope("both")),
        ("integrate-before-double", json!({ "integrated": true })),
        ("discover-behavior", json!({ "step": "discover-behavior" })),
    ]);
    assert_eq!(order[1].1, "official-integration");
    assert!(reads_official_result(&walk, "write-and-validate-scenarios"));
    walk.dispatches(&agent_outputs()[2..]);
    assert!(reads_official_result(&walk, "publish-results"));
    walk.dispatches(&[("publish-results", json!({ "published": true }))]);
    assert_eq!(walk.next(), Value::String("run `walk` is complete".into()));
    let visited: Vec<String> = walk
        .transitions()
        .into_iter()
        .map(|(from, ..)| from)
        .collect();
    assert_eq!(visited[..2], ["select-scope", "integrate-before-double"]);
    assert_eq!(visited[2..], DOUBLE_BUILD);
}

/// The `double` outcome builds the double for a service with an official emulator and calls no
/// official integration, so no later step reads an official result.
#[test]
fn double_outcome_builds_only_the_double() {
    let walk = Walk::new("service-build", "service-double", &[], SERVICE_INPUTS);
    walk.dispatches(&[
        ("select-scope", official_scope("double")),
        ("discover-behavior", json!({ "step": "discover-behavior" })),
    ]);
    assert!(!reads_official_result(
        &walk,
        "write-and-validate-scenarios"
    ));
    walk.dispatches(&agent_outputs()[2..]);
    assert!(!reads_official_result(&walk, "publish-results"));
    walk.dispatches(&[("publish-results", json!({ "published": true }))]);
    assert_eq!(walk.next(), Value::String("run `walk` is complete".into()));
    let visited: Vec<String> = walk
        .transitions()
        .into_iter()
        .map(|(from, ..)| from)
        .collect();
    assert_eq!(visited[..1], ["select-scope"]);
    assert_eq!(visited[1..], DOUBLE_BUILD);
}

/// Whether the next work order is `step`'s and lists the official side's checked result among
/// its inputs.
fn reads_official_result(walk: &Walk, step: &str) -> bool {
    let order = walk.next();
    assert_eq!(order["step"], step, "{order}");
    order["inputs"].get("integrate-before-double").is_some()
}

/// A request that names no outcome for a service with an official emulator holds the run at
/// scope selection, and `runner next` shows the checked block: its cause, the `service` input
/// whose new version resumes the run, and the `Outcome:` lines that clear it. A new `service`
/// input that names one resumes the same run there.
#[test]
fn missing_outcome_holds_until_the_request_names_one() {
    let walk = Walk::new("service-build", "service-outcome", &[], SERVICE_INPUTS);
    let block = json!({
        "cause": "The request names no outcome for a service with an official emulator.",
        "input": "service",
        "clears": "Add `Outcome: official`, `Outcome: double`, or `Outcome: both`."
    });
    let held = json!({
        "official_implementation": true,
        "outcome_needed": true,
        "block": block
    });
    walk.dispatches(&[("select-scope", held)]);
    let blocked = walk.next();
    assert_eq!(blocked["blocked"]["step"], "select-scope", "{blocked}");
    assert_eq!(blocked["blocked"]["hold"], block, "{blocked}");
    assert_eq!(blocked["blocked"]["resume_when"], "a new `service` input");
    assert_eq!(
        walk.transitions().last(),
        Some(&edge("select-scope", "blocked", true, false))
    );
    assert_eq!(walk.status()["repairs"], json!([]));

    let request = walk.root.join("service-with-outcome");
    fs::write(&request, "service\nOutcome: official\n").unwrap();
    let supplied = walk.ok(
        "supply",
        &["--input", &format!("service={}", request.display())],
    );
    assert_eq!(supplied.trim(), "input `service` changed");
    let order = walk.dispatches(&[
        ("select-scope", official_scope("official")),
        ("official-integration", json!({ "integrated": true })),
    ]);
    assert_eq!(order[1].1, "official-integration");
    assert_eq!(walk.next(), Value::String("run `walk` is complete".into()));
}

/// A scope for a service with an official emulator, with `outcome` and the flags that route it.
fn official_scope(outcome: &str) -> Value {
    json!({
        "official_implementation": true,
        "outcome": outcome,
        "integrate_only": outcome == "official",
        "integrate_then_build": outcome == "both",
        "outcome_needed": false
    })
}
