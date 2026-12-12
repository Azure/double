//! Repair tasks reach the agent that has to act on them: in the work order and in the prompt
//! of the step a failure leads to.
use crate::support::{BUILD, PLAN, Scratch, text};
use serde_json::{Value, json};
use std::fs;

/// A plan step, a build step, and a review step whose failure sends the work back to build.
const REVIEWED: &str = r#"
name: flow
inputs: [scope]
required_checks: [scenarios]
start: plan
steps:
  - id: plan
    kind: agent
    agent: Sage
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, diff, --no-index, --quiet, plan.json, "{output}"]
    transitions: { success: build, failure: plan }
    limits: { attempts: 2, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: build
    kind: agent
    agent: Rowan
    inputs: [plan]
    output_schema: result.schema.json
    validation: [git, diff, --no-index, --quiet, build.json, "{output}"]
    transitions: { success: review, failure: build }
    limits: { attempts: 3, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: review
    kind: agent
    agent: Ellis
    inputs: [build]
    output_schema: result.schema.json
    validation: [git, diff, --no-index, --quiet, review.json, "{output}"]
    checks: [scenarios]
    transitions: { success: complete, failure: build }
    limits: { attempts: 3, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;

const REVIEW: &str = "{\"review\": 1}\n";

fn read(path: &Value) -> String {
    fs::read_to_string(path.as_str().unwrap()).unwrap()
}

/// A retried agent step learns why its last attempt failed: the second attempt's work order
/// lists the first attempt's repair task, and its prompt gives the check that was expected,
/// what actually happened, and the output that failed.
pub(crate) fn retry_prompt_names_earlier_failure() {
    let scratch = Scratch::new("retry");
    scratch.prompt("plan", "Plan for `{input:scope}`.\n");
    scratch.answers(&json!({
        "plan": [{ "output": "{\"plan\": 0}\n", "spent": 1 }, { "output": PLAN, "spent": 1 }],
        "build": [{ "output": BUILD, "spent": 1 }],
    }));
    let out = scratch.start("retry", "20");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(scratch.dispatched_steps(), ["plan", "plan", "build"]);

    let status = scratch.status("retry");
    let repair = &status["repairs"][0];
    let (expected, actual) = (
        repair["expected"].as_str().unwrap(),
        repair["actual"].as_str().unwrap(),
    );
    let failed = scratch.state.join(repair["artifacts"][0].as_str().unwrap());

    let orders = scratch.dispatches();
    let (first, second) = (&orders[0], &orders[1]);
    assert_eq!(
        first["repairs"],
        json!([]),
        "the first attempt has no repair task"
    );
    assert!(!read(&first["prompt"]).contains(expected));
    let listed = &second["repairs"][0];
    assert_eq!(
        (&listed["step"], &listed["attempt"], &listed["expected"]),
        (&json!("plan"), &json!(1), &json!(expected))
    );
    assert_eq!(listed["artifacts"][0], json!(failed.to_str().unwrap()));
    let prompt = read(&second["prompt"]);
    assert!(prompt.starts_with("Plan for `"), "{prompt}");
    for part in [expected, actual, failed.to_str().unwrap()] {
        assert!(
            prompt.contains(part),
            "the prompt lacks {part:?}:\n{prompt}"
        );
    }
}

/// A failed review sends the work back to the build step it names. The build step runs again
/// with the review's repair task in its prompt, instead of reusing its earlier output, and the
/// review then checks the new output.
pub(crate) fn failure_transition_redispatches_with_repair_task() {
    let scratch = Scratch::new("review");
    fs::write(scratch.work.join("flow.yaml"), REVIEWED).unwrap();
    fs::write(scratch.work.join("review.json"), REVIEW).unwrap();
    scratch.prompt("build", "Build `{input:plan}`.\n");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 1 }],
        "build": [{ "output": BUILD, "spent": 1 }],
        "review": [{ "output": "{\"review\": 0}\n", "spent": 1 }, { "output": REVIEW, "spent": 1 }],
    }));
    let out = scratch.start("review", "20");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        scratch.dispatched_steps(),
        ["plan", "build", "review", "build", "review"]
    );

    let status = scratch.status("review");
    let repair = &status["repairs"][0];
    assert_eq!(
        (&repair["step"], &repair["role"]),
        (&json!("review"), &json!("Rowan"))
    );
    let orders = scratch.dispatches();
    let rebuild = &orders[3];
    assert_eq!(rebuild["attempt"], 2);
    assert_eq!(rebuild["repairs"][0]["step"], "review");
    let prompt = read(&rebuild["prompt"]);
    assert!(
        prompt.contains(repair["actual"].as_str().unwrap()),
        "{prompt}"
    );
    assert_ne!(
        orders[4]["inputs"]["build"], orders[2]["inputs"]["build"],
        "the review checks the rebuilt output"
    );
    assert_eq!(status["status"], "complete");
}
