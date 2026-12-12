//! Work that never started or was interrupted doesn't use up a step's attempts.
use crate::support::{BUILD, PLAN, Scratch, text};
use serde_json::{Value, json};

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
