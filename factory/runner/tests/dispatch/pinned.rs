//! A run keeps the workflow it started with, and reads prompts and the files its checks name
//! each time a step runs. That is how a run in progress picks up newer prompts and checks.
use crate::support::{FLOW, PLAN, Scratch, start_args, text};
use serde_json::{Value, json};
use std::fs;

/// The expanded prompt a work order names, as the agent reads it.
fn prompt(order: &Value) -> String {
    fs::read_to_string(order["prompt"].as_str().unwrap()).unwrap()
}

/// Between a stop and a resume, the operator changes four files: the build prompt, the
/// workflow file, the file build's check compares against, and the file plan's check compares
/// against. The resumed run uses them as follows:
/// - It dispatches build with the newer prompt.
/// - It keeps the workflow it started with. Build is checked with the started workflow's check
///   command, which reads the newer file, and the run goes on to the started workflow's next
///   step.
/// - It doesn't recheck plan, which had already passed.
pub(crate) fn running_run_keeps_its_workflow_and_reads_prompts_and_checks_live() {
    let scratch = Scratch::new("pinned");
    scratch.prompt("build", "Earlier build prompt.\n");
    let newer = "{\"build\": 2}\n";
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 1 }],
        "build": [{ "output": newer, "spent": 1 }],
    }));
    let mut rest = start_args("20").to_vec();
    rest.extend(["--stop-before", "build"]);
    let out = scratch.launch("pinned", &rest);
    assert_eq!(out.status.code(), Some(4), "{}", text(&out.stderr));

    scratch.prompt("build", "Newer build prompt for `{input:scope}`.\n");
    let changed = FLOW
        .replace("build.json", "other.json")
        .replace("success: record", "success: complete");
    fs::write(scratch.work.join("flow.yaml"), changed).unwrap();
    fs::write(scratch.work.join("build.json"), newer).unwrap();
    fs::write(scratch.work.join("plan.json"), "{\"plan\": 2}\n").unwrap();

    let out = scratch.resume("pinned");
    let shown = format!("{}\n{}", text(&out.stdout), text(&out.stderr));
    assert!(out.status.success(), "{shown}");
    assert_eq!(scratch.dispatched_steps(), ["plan", "build"]);
    let build = prompt(&scratch.dispatches()[1]);
    assert!(build.starts_with("Newer build prompt for `"), "{build}");
    assert!(!build.contains("Earlier"), "{build}");

    let status = scratch.status("pinned");
    assert_eq!(status["status"], "complete", "{status}");
    let steps: Vec<&Value> = status["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|result| &result["step"])
        .collect();
    assert_eq!(steps, ["plan", "build", "record"], "{status}");
}
