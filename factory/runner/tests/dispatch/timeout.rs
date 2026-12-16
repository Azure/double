//! A dispatch program that outlives its step's time limit is stopped together with every
//! process it started, so no agent host keeps working, or spending, after the runner moved on.
use crate::support::Scratch;
use serde_json::json;
use std::{fs, thread, time::Duration};

/// One agent step with the shortest time limit a workflow allows.
const LIMITED: &str = r#"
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
    checks: [scenarios]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 1, spending: 1 }
    after_interruption: { mode: rerun }
"#;

/// The dispatch program starts a grandchild and runs past the one-minute limit, which the test
/// shortens to ten seconds. The runner
/// records a failed result and stops both processes: the grandchild's heartbeat file stops
/// growing once `run` has returned. The runner's output goes to files, because a reader of its
/// pipes would also wait for any grandchild that inherited them.
pub(crate) fn time_limit_stops_the_whole_process_tree() {
    let scratch = Scratch::new("limit");
    scratch.minute("10");
    fs::write(scratch.work.join("flow.yaml"), LIMITED).unwrap();
    scratch.answers(&json!({ "plan": [{ "spawn": true }] }));
    let (status, stderr) = scratch.start_to_files("limited", "5");
    assert_eq!(status.code(), Some(3), "{stderr}");

    let status = scratch.status("limited");
    let actual = status["repairs"][0]["actual"].as_str().unwrap();
    assert!(actual.contains("1 minute limit"), "{actual}");
    let heartbeat = scratch.root.join("script.json.heartbeat");
    assert!(
        heartbeat.is_file(),
        "the grandchild started before the limit"
    );
    let before = fs::metadata(&heartbeat).unwrap().len();

    thread::sleep(Duration::from_millis(1500));
    let after = fs::metadata(&heartbeat).unwrap().len();
    assert_eq!(
        before, after,
        "the grandchild still runs after the time limit"
    );
}
