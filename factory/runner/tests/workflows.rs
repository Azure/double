//! The service-build workflow validates, and the runner walks it in the designed order.
#![cfg(test)]

#[path = "support/walk.rs"]
mod walk;

use serde_json::{Value, json};
use std::fs;
use walk::{Walk, validate};

/// The service build's inputs, and the decisions inputs that the official integration it calls
/// takes from the run.
const SERVICE_INPUTS: &[&str] = &[
    "service",
    "use-case",
    "target-base",
    "versions",
    "references",
    "package-decisions",
    "test-decisions",
];

/// The finished run's outputs that the docs workflow takes as inputs.
const SERVICE_DOCS_INPUTS: &[&str] = &[
    "select-scope",
    "discover-behavior",
    "write-and-validate-scenarios",
    "build-the-fake",
    "check-and-repair",
    "run-acceptance",
];

/// The official integration's steps, in order, with their agents.
const OFFICIAL_AGENTS: &[(&str, &str)] = &[
    ("select-package", "Linden"),
    ("expose-controls", "Rowan"),
    ("test-client-view", "Ellis"),
    ("return-result", "Rowan"),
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

    let walk = Walk::new("service-docs", "service-docs", &[], SERVICE_DOCS_INPUTS);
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
        "workflow `service-build` is valid: 15 steps\n"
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
            "draft-flaky-test-issues",
            "check-and-repair",
            "run-acceptance",
            "write-service-docs",
            "replay-demonstrations",
            "check-branch",
            "publish-results",
        ]
    );
}

#[test]
fn a_failed_branch_check_returns_to_the_build() {
    let walk = Walk::new(
        "service-build",
        "service-branch-fail",
        &["check-branch"],
        SERVICE_INPUTS,
    );
    walk.dispatches(&agent_outputs());
    walk.next();
    let transitions = walk.transitions();
    assert!(
        transitions.contains(&edge("check-branch", "build-the-fake", false, false)),
        "{transitions:?}"
    );
    assert!(
        transitions
            .iter()
            .all(|(_, to, ..)| to != "publish-results"),
        "a failed branch check must not publish: {transitions:?}"
    );
}

/// Walks `workflow` to agent step `step` with `left` units unspent, then runs a dispatch
/// stand-in that finishes only when the shipped work order reserves the 25 units it charges. A
/// service build starts with 1000 units; the docs workflow starts at its docs step, so it starts
/// with `left`. Returns the run record and whether anything was dispatched.
#[cfg(unix)]
fn run_with_units_left(workflow: &str, step: &str, test: &str, left: u32) -> (Value, bool) {
    let (inputs, outputs) = if workflow == "service-docs" {
        let docs = ("write-service-docs", json!({ "step": step }));
        (SERVICE_DOCS_INPUTS, vec![docs])
    } else {
        let mut outputs = agent_outputs();
        outputs.push(("publish-results", json!({ "published": true })));
        (SERVICE_INPUTS, outputs)
    };
    let at = outputs.iter().position(|(id, _)| *id == step).unwrap();
    let budget = if at == 0 { left } else { 1000 };
    let walk = Walk::budgeted(workflow, test, &[], inputs, Some(&budget.to_string()));
    if at > 0 {
        walk.dispatches(&outputs[..at - 1]);
        let (before, output) = &outputs[at - 1];
        assert_eq!(walk.next()["step"], *before);
        walk.pass(before, output);
        let file = walk.root.join("before-output.json");
        fs::write(&file, output.to_string()).unwrap();
        walk.ok(
            "submit",
            &[
                "--step",
                before,
                "--output",
                file.to_str().unwrap(),
                "--spent",
                &(budget - left).to_string(),
            ],
        );
    }
    let output = &outputs[at].1;
    walk.pass(step, output);
    let dispatched = walk.root.join("dispatched");
    let stand_in = walk.root.join("stand-in.sh");
    fs::write(
        &stand_in,
        format!(
            r#"touch '{}'
reserved=$(sed -n 's/.*"reserved": *\([0-9]*\).*/\1/p' "$1")
output=$(sed -n 's/.*"output": *"\(.*\)".*/\1/p' "$1")
echo '{{"started": true}}'
if [ "$reserved" -lt 25 ]; then echo "{{\"spent\": $reserved}}"; exit 1; fi
printf '%s' '{output}' > "$output"
echo '{{"spent": 25}}'
"#,
            dispatched.display()
        ),
    )
    .unwrap();
    walk.invoke("run", &["--", "sh", stand_in.to_str().unwrap()]);
    (walk.status(), dispatched.exists())
}

/// Each publication attempt may spend 25 units, 250 AI credits at the default rate, and a run
/// with less than that reservation left blocks before it dispatches anything.
#[cfg(unix)]
#[test]
fn service_build_publication_has_enough_spending() {
    let run = |test, left| run_with_units_left("service-build", "publish-results", test, left);
    let (status, _) = run("publish-funded", 25);
    assert_eq!(status["status"], "complete", "{status}");
    assert_eq!(status["budget"]["spent"], 1000);

    let (status, dispatched) = run("publish-short", 24);
    assert!(!dispatched, "publication was dispatched: {status}");
    assert_eq!(status["blocked"]["step"], "publish-results", "{status}");
    assert_eq!(status["budget"]["spent"], 976);
}

/// Each docs attempt may spend 25 units too. A funded one passes and leaves nothing for
/// publication, where the run then blocks.
#[cfg(unix)]
#[test]
fn service_build_docs_step_has_enough_spending() {
    let run = |test, left| run_with_units_left("service-build", "write-service-docs", test, left);
    let (status, _) = run("docs-funded", 25);
    assert_eq!(status["blocked"]["step"], "publish-results", "{status}");
    assert_eq!(status["budget"]["spent"], 1000);

    let (status, dispatched) = run("docs-short", 24);
    assert!(!dispatched, "the docs step was dispatched: {status}");
    assert_eq!(status["blocked"]["step"], "write-service-docs", "{status}");
    assert_eq!(status["budget"]["spent"], 976);
}

/// The workflow that documents a finished run gives its docs step the same 25 units.
#[cfg(unix)]
#[test]
fn service_docs_docs_step_has_enough_spending() {
    let run = |test, left| run_with_units_left("service-docs", "write-service-docs", test, left);
    let (status, _) = run("docs-only-funded", 25);
    assert_eq!(status["status"], "complete", "{status}");
    assert_eq!(status["budget"]["spent"], 25);

    let (status, dispatched) = run("docs-only-short", 24);
    assert!(!dispatched, "the docs step was dispatched: {status}");
    assert_eq!(status["blocked"]["step"], "write-service-docs", "{status}");
    assert_eq!(status["budget"]["spent"], 0);
}

/// A service build started without `--budget` is authorized 200 units, which is 2,000 AI
/// credits, about $20, at `agent-dispatch copilot`'s default of 10 AI credits per unit.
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

/// A build that finds a defect in a locked scenario's comparison routes back to the scenarios step,
/// which corrects the case's comparison rules and passes. The build then runs again on its first
/// attempt, the steps between them don't run again, and the run completes.
#[test]
fn driver_defect_routes_back_to_the_scenarios() {
    let walk = Walk::new("service-build", "service-driver", &[], SERVICE_INPUTS);
    let agents = agent_outputs();
    walk.dispatches(&agents[..4]);
    let first = walk.next();
    assert_eq!(first["step"], "build-the-fake", "{first}");
    assert_eq!(first["attempt"], 1, "{first}");
    let defect = json!({
        "scenario_review": false,
        "needs_evidence": { "write-and-validate-scenarios": [{ "question": "driver defect" }] }
    });
    walk.submit("build-the-fake", &defect, true);
    let fixing = walk.next();
    assert_eq!(fixing["step"], "write-and-validate-scenarios", "{fixing}");
    walk.submit("write-and-validate-scenarios", &agents[2].1, true);
    let again = walk.next();
    assert_eq!(again["step"], "build-the-fake", "{again}");
    assert_eq!(again["attempt"], 1, "{again}");
    walk.dispatches(&[("build-the-fake", agents[4].1.clone())]);
    walk.dispatches(&agents[5..]);
    walk.dispatches(&[("publish-results", json!({ "published": true }))]);
    assert_eq!(walk.next(), Value::String("run `walk` is complete".into()));
    let transitions = walk.transitions();
    assert!(
        transitions.contains(&edge(
            "build-the-fake",
            "write-and-validate-scenarios",
            true,
            false
        )),
        "{transitions:?}"
    );
    for between in ["build-protocol-crates", "register-service"] {
        let ran = transitions.iter().filter(|(from, ..)| from == between);
        assert_eq!(ran.count(), 1, "{between} ran again: {transitions:?}");
    }
}

/// A driver defect counts toward the same three route backs as a question to discovery: after a
/// defect, a question, and a second defect, a fourth defect blocks the run with the build's
/// questions named, and the build's own attempts are never used.
#[test]
fn driver_defects_share_the_route_back_limit() {
    let walk = Walk::new("service-build", "service-driver-limit", &[], SERVICE_INPUTS);
    let agents = agent_outputs();
    walk.dispatches(&agents[..4]);
    let defect = |step: &str, question: &str| {
        json!({
            "scenario_review": false,
            "needs_evidence": { step: [{ "question": question }] }
        })
    };
    let routed = [
        ("write-and-validate-scenarios", &agents[2].1),
        ("discover-behavior", &agents[1].1),
        ("write-and-validate-scenarios", &agents[2].1),
    ];
    for (round, (owner, answer)) in routed.iter().enumerate() {
        let build = walk.next();
        assert_eq!(build["step"], "build-the-fake", "{build}");
        assert_eq!(build["attempt"], 1, "{build}");
        walk.submit(
            "build-the-fake",
            &defect(owner, &format!("question {round}")),
            true,
        );
        let target = walk.next();
        assert_eq!(target["step"], *owner, "{target}");
        walk.submit(owner, answer, true);
    }
    let build = walk.next();
    assert_eq!(build["step"], "build-the-fake", "{build}");
    assert_eq!(build["attempt"], 1, "{build}");
    walk.submit(
        "build-the-fake",
        &defect("write-and-validate-scenarios", "question 3"),
        true,
    );
    let blocked = walk.next();
    assert_eq!(blocked["blocked"]["step"], "build-the-fake", "{blocked}");
    assert!(blocked.to_string().contains("question 3"), "{blocked}");
    assert_eq!(walk.status()["status"], "blocked");
}

/// Answers each step of the official integration that call step `call` runs, the last with
/// `returned`, which also passes the call step's check. Returns each step's path and agent.
fn integrate(walk: &Walk, call: &str, returned: &Value) -> Vec<(String, String)> {
    walk.pass(call, returned);
    let paths: Vec<String> = OFFICIAL_AGENTS
        .iter()
        .map(|(step, _)| format!("{call}/{step}"))
        .collect();
    let outputs: Vec<(&str, Value)> = paths
        .iter()
        .zip(OFFICIAL_AGENTS)
        .map(|(path, (step, _))| match *step {
            "return-result" => (path.as_str(), returned.clone()),
            _ => (path.as_str(), json!({ "step": step })),
        })
        .collect();
    walk.dispatches(&outputs)
}

/// The official integration's steps under `call`, with their agents.
fn official_steps(call: &str) -> Vec<(String, String)> {
    OFFICIAL_AGENTS
        .iter()
        .map(|(step, agent)| (format!("{call}/{step}"), (*agent).to_owned()))
        .collect()
}

/// The `official` outcome runs official integration's steps in the same run, under the call
/// step's path, and completes with the returned result once the call step's check passes it.
#[test]
fn official_outcome_calls_official_integration() {
    let walk = Walk::new("service-build", "service-official", &[], SERVICE_INPUTS);
    walk.dispatches(&[("select-scope", official_scope("official"))]);
    let order = integrate(&walk, "official-integration", &json!({ "returned": true }));
    assert_eq!(order, official_steps("official-integration"));
    assert_eq!(walk.next(), Value::String("run `walk` is complete".into()));
    let status = walk.status();
    let call = status["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|result| result["step"] == "official-integration")
        .unwrap();
    assert_eq!(call["passed"], true, "{call}");
    let returned = walk
        .root
        .join("state")
        .join(call["output"].as_str().unwrap());
    let returned: Value = serde_json::from_slice(&fs::read(returned).unwrap()).unwrap();
    assert_eq!(returned, json!({ "returned": true }));
    // No double is built, so no step registers the service.
    let visited: Vec<String> = walk
        .transitions()
        .into_iter()
        .map(|(from, ..)| from)
        .collect();
    let mut expected = vec!["select-scope".to_owned()];
    expected.extend(official_visits("official-integration"));
    assert_eq!(visited, expected);
}

/// A run that stops after the called workflow's last step passes, and before its call step
/// takes the returned output, resumes by checking that output with the call step's check: the
/// last step isn't dispatched again and nothing more is reserved.
#[test]
fn call_step_takes_the_returned_output_after_a_stop() {
    let walk = Walk::new("service-build", "service-returned", &[], SERVICE_INPUTS);
    walk.dispatches(&[("select-scope", official_scope("official"))]);
    integrate(&walk, "official-integration", &json!({ "returned": true }));
    let finished = walk.status();
    let last = "official-integration/return-result";
    walk.stop_at(|record| {
        let moved = record["transitions"].as_array().unwrap().last();
        record["current"] == last
            && moved.is_some_and(|moved| moved["from"] == last && moved["to"] == "complete")
    });
    assert_eq!(walk.status()["current"], last);

    assert_eq!(walk.next(), Value::String("run `walk` is complete".into()));
    let resumed = walk.status();
    assert_eq!(resumed["budget"], finished["budget"]);
    let results = |step: &str| -> Vec<Value> {
        resumed["results"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|result| result["step"] == step)
            .cloned()
            .collect()
    };
    assert_eq!(results(last).len(), 1, "{resumed}");
    let call = results("official-integration");
    assert_eq!(call.len(), 1, "{resumed}");
    assert_eq!(call[0]["passed"], true);
}

/// When `revalidate` rejects a step of a called workflow, the call step's result, which
/// returned that workflow's output, falls with it, and the call step checks the output its
/// workflow returns after the repair.
#[test]
fn revalidate_resets_the_call_step_of_a_rejected_called_step() {
    let walk = Walk::new("service-build", "service-recheck", &[], SERVICE_INPUTS);
    walk.dispatches(&[("select-scope", official_scope("official"))]);
    integrate(&walk, "official-integration", &json!({ "returned": true }));
    let last = "official-integration/return-result";
    walk.pass(last, &json!({ "returned": "again" }));

    let out = walk.invoke("revalidate", &[]);
    assert_eq!(
        out.status.code(),
        Some(5),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        printed["revalidate"]["reset"],
        json!(["official-integration"])
    );
    let status = walk.status();
    let call = status["results"]
        .as_array()
        .unwrap()
        .iter()
        .rfind(|result| result["step"] == "official-integration")
        .unwrap();
    assert_eq!(
        (&call["passed"], &call["revalidated"]),
        (&json!(false), &json!("reset"))
    );

    walk.dispatches(&[(last, json!({ "returned": true }))]);
    assert_eq!(walk.next(), Value::String("run `walk` is complete".into()));
    let status = walk.status();
    let calls: Vec<&Value> = status["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|result| result["step"] == "official-integration")
        .collect();
    assert_eq!(calls.len(), 2, "{status}");
    assert_eq!(calls[1]["passed"], true);
}

/// The steps that build the double after scope selection, or after the official integration
/// under `both`: the service is registered after its protocol crates and before its build.
const DOUBLE_BUILD: [&str; 12] = [
    "discover-behavior",
    "write-and-validate-scenarios",
    "build-protocol-crates",
    "register-service",
    "build-the-fake",
    "draft-flaky-test-issues",
    "check-and-repair",
    "run-acceptance",
    "write-service-docs",
    "replay-demonstrations",
    "check-branch",
    "publish-results",
];

/// Each step of the official integration that call step `call` runs, by its path, and then
/// the call step, in the order the run passes them.
fn official_visits(call: &str) -> Vec<String> {
    official_steps(call)
        .into_iter()
        .map(|(path, _)| path)
        .chain([call.to_owned()])
        .collect()
}

/// The `both` outcome runs official integration, then builds the double in the same run. The
/// scenarios and the published result read the official side's checked result.
#[test]
fn both_outcome_integrates_then_builds_the_double() {
    let walk = Walk::new("service-build", "service-both", &[], SERVICE_INPUTS);
    walk.dispatches(&[("select-scope", official_scope("both"))]);
    let order = integrate(
        &walk,
        "integrate-before-double",
        &json!({ "returned": true }),
    );
    assert_eq!(order, official_steps("integrate-before-double"));
    walk.dispatches(&[("discover-behavior", json!({ "step": "discover-behavior" }))]);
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
    let mut expected = vec!["select-scope".to_owned()];
    expected.extend(official_visits("integrate-before-double"));
    expected.extend(DOUBLE_BUILD.map(str::to_owned));
    assert_eq!(visited, expected);
}

/// A repair loop inside the called workflow stays within its step's attempt limit in the
/// service build's run: when the client test keeps failing, the third return to
/// expose-controls holds the whole run there, and the service build goes no further.
#[test]
fn called_repair_loop_stops_at_its_attempt_limit() {
    let walk = Walk::new("service-build", "service-attempts", &[], SERVICE_INPUTS);
    walk.dispatches(&[
        ("select-scope", official_scope("both")),
        (
            "integrate-before-double/select-package",
            json!({ "step": "select-package" }),
        ),
    ]);
    for _ in 0..3 {
        walk.dispatches(&[(
            "integrate-before-double/expose-controls",
            json!({ "step": "expose-controls" }),
        )]);
        let order = walk.next();
        assert_eq!(order["step"], "integrate-before-double/test-client-view");
        walk.submit(
            "integrate-before-double/test-client-view",
            &json!({ "broken": true }),
            false,
        );
    }
    let blocked = walk.next();
    assert_eq!(
        blocked["blocked"]["step"], "integrate-before-double/expose-controls",
        "{blocked}"
    );
    assert_eq!(blocked["blocked"]["cause"], "attempts", "{blocked}");
    let status = walk.status();
    assert_eq!(status["status"], "blocked");
    let tried = |step: &str| {
        status["results"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|result| result["step"] == step)
            .count()
    };
    assert_eq!(tried("integrate-before-double/expose-controls"), 3);
    assert_eq!(tried("integrate-before-double/test-client-view"), 3);
    assert_eq!(tried("integrate-before-double"), 0);
    assert_eq!(tried("discover-behavior"), 0);
    let repairs = status["repairs"].as_array().unwrap();
    assert_eq!(repairs.len(), 3);
    assert!(
        repairs.iter().all(|repair| repair["role"] == "Rowan"
            && repair["step"] == "integrate-before-double/test-client-view"),
        "{repairs:?}"
    );
}

/// A block in the called workflow holds the service build's run at the called step, with the
/// block its checked output records. A new version of the decisions input it names resumes the
/// run there: the service build's own steps are reused, and the called workflow's steps from
/// the blocked one run again.
#[test]
fn called_block_holds_the_run_until_its_input_changes() {
    let walk = Walk::new("service-build", "service-called-block", &[], SERVICE_INPUTS);
    let block = json!({
        "cause": "The installation terms need acceptance.",
        "items": ["Example terms"],
        "input": "package-decisions",
        "clears": "An accept-terms decision for Example terms in package-decisions."
    });
    walk.dispatches(&[
        ("select-scope", official_scope("both")),
        (
            "integrate-before-double/select-package",
            json!({ "gap": true, "block": block }),
        ),
    ]);
    let blocked = walk.next();
    let held = &blocked["blocked"];
    assert_eq!(
        held["step"], "integrate-before-double/select-package",
        "{blocked}"
    );
    assert_eq!(
        (
            &held["hold"]["cause"],
            &held["hold"]["input"],
            &held["hold"]["clears"]
        ),
        (&block["cause"], &block["input"], &block["clears"])
    );
    assert_eq!(held["resume_when"], "a new `package-decisions` input");
    assert_eq!(walk.status()["status"], "blocked");

    let decided = walk.root.join("package-decisions-accepted");
    fs::write(&decided, "accepted\n").unwrap();
    let supplied = walk.ok(
        "supply",
        &[
            "--input",
            &format!("package-decisions={}", decided.display()),
        ],
    );
    assert_eq!(supplied.trim(), "input `package-decisions` changed");
    walk.dispatches(&[(
        "integrate-before-double/select-package",
        json!({ "gap": false }),
    )]);
    let reused: Vec<String> = walk
        .transitions()
        .into_iter()
        .filter(|(.., reused)| *reused)
        .map(|(from, ..)| from)
        .collect();
    assert_eq!(reused, ["select-scope"]);
    let order = walk.next();
    assert_eq!(order["step"], "integrate-before-double/expose-controls");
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
    walk.dispatches(&[("select-scope", official_scope("official"))]);
    let order = integrate(&walk, "official-integration", &json!({ "returned": true }));
    assert_eq!(order, official_steps("official-integration"));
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
