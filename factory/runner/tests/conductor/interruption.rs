//! Work that never started or was interrupted doesn't use up a step's attempts.
use crate::support::{BUILD, PLAN, Scratch, text};
use serde_json::{Value, json};
use std::process::Child;

/// The attempt number of each work order the stand-in received for `step`.
fn attempts(scratch: &Scratch, step: &str) -> Vec<Value> {
    scratch
        .dispatches()
        .iter()
        .filter(|order| order["step"] == step)
        .map(|order| order["attempt"].clone())
        .collect()
}

/// A dispatch program that reports it never started the work spends nothing and uses no
/// attempt: the runner releases the reservation and stops with the program's reason, and the
/// next run dispatches the same attempt again.
pub(crate) fn unstarted_work_uses_no_attempt() {
    let scratch = Scratch::new("unstarted");
    scratch.answers(&json!({
        "plan": [
            { "exit": 1, "say": { "started": false, "reason": "no agent host" } },
            { "output": PLAN, "spent": 2 },
        ],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
    let out = scratch.start("unstarted", "20");
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("didn't start the work: no agent host"),
        "{stderr}"
    );
    let status = scratch.status("unstarted");
    assert_eq!(status["results"], json!([]), "{status}");
    assert!(status["pending"].is_null(), "{status}");
    assert_eq!(
        status["budget"],
        json!({ "authorized": 20, "spent": 0, "reserved": 0 })
    );

    let out = scratch.resume("unstarted");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(attempts(&scratch, "plan"), [json!(1), json!(1)]);
    let status = scratch.status("unstarted");
    assert_eq!(status["status"], "complete");
    assert_eq!(status["budget"]["spent"], 6);
}

/// Kills the runner while the stand-in hangs in `build`, then lets that stand-in finish and
/// rearms the markers for the next hang.
fn interrupt_build(scratch: &Scratch, mut runner: Child) {
    scratch.wait_while_running(&mut runner, "started");
    runner.kill().unwrap();
    runner.wait().unwrap();
    scratch.release();
    scratch.wait_for("done");
    scratch.rearm();
}

/// An interrupted agent attempt whose step says `rerun` runs again, even after more
/// interruptions than the step's attempt limit. Each interruption is charged its reservation,
/// so the budget still bounds the reruns, and attempt numbers keep counting up.
pub(crate) fn interrupted_work_reruns_past_attempt_limit() {
    let scratch = Scratch::new("reruns");
    let hang = json!({ "hang": true });
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [hang, hang, hang, { "output": BUILD, "spent": 4 }],
    }));
    interrupt_build(&scratch, scratch.spawn("reruns", "30"));
    // The flow's build step allows three attempts; interrupt every one of them.
    for _ in 0..2 {
        interrupt_build(&scratch, scratch.spawn_resume("reruns"));
    }

    let out = scratch.resume("reruns");
    let shown = format!("{}\n{}", text(&out.stdout), text(&out.stderr));
    assert!(out.status.success(), "{shown}");
    assert_eq!(
        attempts(&scratch, "build"),
        [json!(1), json!(2), json!(3), json!(4)]
    );
    let status = scratch.status("reruns");
    assert_eq!(status["status"], "complete", "{status}");
    let interrupted: Vec<bool> = status["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|result| result["step"] == "build")
        .map(|result| result["interrupted"] == true)
        .collect();
    assert_eq!(interrupted, [true, true, true, false]);
    assert_eq!(status["budget"]["spent"], 2 + 3 * 5 + 4);
}
