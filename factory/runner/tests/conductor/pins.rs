//! A run pins each check program's file and SHA-256 when it starts. A check whose program is
//! now a different file blocks the run instead of judging the step, until `runner pin` accepts
//! the file found now.
use crate::{
    revalidate::{JUDGED, sha256},
    support::{BUILD, PLAN, Scratch, start_args, text},
};
use serde_json::{Value, json};
use std::{env, fs, path::Path};

/// The check program `judge` in `dir`.
fn judge(dir: &Path) -> String {
    let file = dir.join(format!("judge{}", env::consts::EXE_SUFFIX));
    sha256(&file)
}

/// The last line `runner` printed on standard output, as JSON.
fn printed(stdout: &[u8]) -> Value {
    let text = text(stdout);
    serde_json::from_str(text.lines().last().unwrap()).unwrap()
}

/// A run of the judged flow with the old `judge` first on the search path. Returns the scratch
/// directory and the SHA-256 of the old and new `judge`.
fn judged(run: &str) -> (Scratch, String, String) {
    let scratch = Scratch::new(run);
    fs::write(scratch.work.join("flow.yaml"), JUDGED).unwrap();
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
    let (old, new) = scratch.judges();
    scratch.use_checks(&old);
    let (pinned, found) = (judge(&old), judge(&new));
    assert_ne!(pinned, found, "the copies differ");
    (scratch, pinned, found)
}

/// The block names the step, the cause, and the pinned and found files' SHA-256.
fn assert_changed(block: &Value, step: &str, pinned: &str, found: &str) {
    assert_eq!(block["cause"], "check-binary-changed", "{block:#}");
    assert_eq!(block["step"], step, "{block:#}");
    assert_eq!(block["check"]["pinned"]["program"], "judge", "{block:#}");
    assert_eq!(block["check"]["pinned"]["sha256"], pinned, "{block:#}");
    assert_eq!(block["check"]["found"]["sha256"], found, "{block:#}");
}

/// The run pins `judge` at start. When a different `judge` comes first on the search path
/// before build begins, the run blocks before it dispatches build or runs the new file. `runner
/// pin` records the old and new pin and lifts the block, and the resumed run completes with the
/// new file.
pub(crate) fn changed_check_blocks_before_its_step_runs() {
    let (scratch, old, new) = judged("pin-begin");
    let mut rest = start_args("20").to_vec();
    rest.extend(["--stop-before", "build"]);
    let out = scratch.launch("pin-begin", &rest);
    assert_eq!(out.status.code(), Some(4), "{}", text(&out.stderr));
    let status = scratch.status("pin-begin");
    assert_eq!(
        status["checks"]["judge"]["sha256"],
        old.as_str(),
        "{status}"
    );

    scratch.use_checks(&scratch.root.join("new"));
    let out = scratch.resume("pin-begin");
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    assert_changed(&printed(&out.stdout)["blocked"], "build", &old, &new);
    assert_eq!(scratch.dispatched_steps(), ["plan"]);
    let status = scratch.status("pin-begin");
    assert_eq!(status["pending"], Value::Null, "{status}");

    let pinned = printed(scratch.ok("pin-begin", "pin", &[]).as_bytes());
    let repin = &pinned["pin"]["checks"][0];
    assert_eq!(repin["from"]["sha256"], old.as_str(), "{pinned}");
    assert_eq!(repin["to"]["sha256"], new.as_str(), "{pinned}");
    let status = scratch.status("pin-begin");
    let last = status["invocations"].as_array().unwrap().last().unwrap();
    assert_eq!(
        last["command"],
        json!(scratch.line("pin-begin", "pin", &[]))
    );
    assert_eq!(last["changed"], pinned, "{status}");
    assert_eq!(status["status"], "running", "{status}");

    let out = scratch.resume("pin-begin");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(scratch.dispatched_steps(), ["plan", "build"]);
    let status = scratch.status("pin-begin");
    assert_eq!(status["status"], "complete", "{status}");
    assert_eq!(
        status["checks"]["judge"]["sha256"],
        new.as_str(),
        "{status}"
    );
}

/// When `judge` changes while plan's work is out, the submitted result isn't judged by the new
/// file: the run blocks with the result kept and its reservation held. `settle` can't discard
/// it. After `runner pin`, the next command checks the kept result without dispatching plan
/// again, charges what the work reported, and moves on to build.
pub(crate) fn changed_check_does_not_judge_finished_work() {
    let (scratch, old, new) = judged("pin-finish");
    let flow = ["--workflow", "flow.yaml", "--budget", "20", "--input"];
    scratch.ok(
        "pin-finish",
        "start",
        &[&flow[..], &["scope=scope.txt"]].concat(),
    );
    let order = printed(scratch.ok("pin-finish", "next", &[]).as_bytes());
    assert_eq!(order["step"], "plan", "{order}");
    let output = scratch.root.join("plan-output.json");
    fs::write(&output, PLAN).unwrap();

    scratch.use_checks(&scratch.root.join("new"));
    let submit = [
        "--step",
        "plan",
        "--output",
        output.to_str().unwrap(),
        "--spent",
        "2",
    ];
    let out = scratch.invoke("pin-finish", "submit", &submit);
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    assert_changed(&printed(&out.stdout)["blocked"], "plan", &old, &new);
    let status = scratch.status("pin-finish");
    assert_eq!(status["results"], json!([]), "{status}");
    assert_eq!(status["pending"]["step"], "plan", "{status}");
    assert_eq!(status["pending"]["checking"]["spent"], 2, "{status}");
    assert_eq!(status["budget"]["reserved"], 3, "{status}");

    let out = scratch.invoke("pin-finish", "settle", &[]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    assert!(
        text(&out.stderr).contains("runner pin"),
        "{}",
        text(&out.stderr)
    );

    scratch.ok("pin-finish", "pin", &[]);
    let order = printed(scratch.ok("pin-finish", "next", &[]).as_bytes());
    assert_eq!(order["step"], "build", "{order}");
    let status = scratch.status("pin-finish");
    let plan = &status["results"][0];
    assert_eq!(
        (
            &plan["step"],
            &plan["attempt"],
            &plan["passed"],
            &plan["spent"]
        ),
        (&json!("plan"), &json!(1), &json!(true), &json!(2)),
        "{status}"
    );
    assert_eq!(status["budget"]["spent"], 2, "{status}");
}

/// `revalidate` runs only pinned files too. With a different `judge` found, it changes nothing
/// and names both files' SHA-256; after `runner pin` it checks with the new file.
pub(crate) fn revalidate_refuses_a_changed_check() {
    let (scratch, old, new) = judged("pin-recheck");
    let out = scratch.start("pin-recheck", "20");
    assert!(out.status.success(), "{}", text(&out.stderr));
    scratch.use_checks(&scratch.root.join("new"));
    let versions = scratch.versions("pin-recheck");

    let out = scratch.invoke("pin-recheck", "revalidate", &[]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    let stderr = text(&out.stderr);
    for expected in ["check-binary-changed", "runner pin", &old, &new] {
        assert!(stderr.contains(expected), "{expected}: {stderr}");
    }
    assert_eq!(scratch.versions("pin-recheck"), versions);

    scratch.ok("pin-recheck", "pin", &[]);
    let out = scratch.invoke("pin-recheck", "revalidate", &["--step", "build"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let check = &printed(&out.stdout)["revalidate"]["steps"][0]["check"];
    assert_eq!(check["sha256"], new.as_str(), "{check}");
}
