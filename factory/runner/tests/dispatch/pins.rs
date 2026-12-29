//! A run pins each check program's file and SHA-256 when it starts. A check whose program is
//! now a different file blocks the run instead of judging the step, until `runner pin` accepts
//! the file found now.
use crate::{
    executable_copy::copy_executable,
    revalidate::{JUDGED, sha256},
    support::{BUILD, PLAN, Scratch, start_args, text},
};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

/// The file of the check program `judge` in `dir`.
fn judge_in(dir: &Path) -> PathBuf {
    dir.join(format!("judge{}", env::consts::EXE_SUFFIX))
}

/// The SHA-256 of the check program `judge` in `dir`.
fn judge(dir: &Path) -> String {
    sha256(&judge_in(dir))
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

    let again = printed(scratch.ok("pin-begin", "pin", &[]).as_bytes());
    assert_eq!(again, json!({ "pin": { "checks": [] } }));
    let summary = scratch.ok("pin-begin", "summary", &[]);
    for line in [
        format!("3. Pinned `judge` to SHA-256 `{new}` at "),
        "5. Kept every check program's pin at ".to_owned(),
    ] {
        assert!(summary.contains(&line), "{line}\n{summary}");
    }
}

/// When `judge` changes while plan's work is out, the submitted result isn't judged by the new
/// file: the run blocks with the result kept and its reservation held. `settle` can't discard
/// it, and `supply` can't change an input under it; both name `runner pin`. After `runner pin`,
/// the next command checks the kept result without dispatching plan again, charges what the
/// work reported, and moves on to build.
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

    let versions = scratch.versions("pin-finish");
    for (command, args) in [
        ("settle", &[][..]),
        ("supply", &["--input", "scope=scope.txt"]),
    ] {
        let out = scratch.invoke("pin-finish", command, args);
        assert_eq!(
            out.status.code(),
            Some(1),
            "{command}: {}",
            text(&out.stdout)
        );
        let stderr = text(&out.stderr);
        assert!(stderr.contains("runner pin"), "{command}: {stderr}");
        assert!(!stderr.contains("runner settle"), "{command}: {stderr}");
    }
    assert_eq!(scratch.versions("pin-finish"), versions);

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

/// Completes run `run`, then arranges for the first check `revalidate` runs, plan's, to copy the
/// new `judge` over `to` once. Every `judge` that runs after that appends its SHA-256 to the
/// returned log, so the test learns which file each check ran.
fn swapping(scratch: &Scratch, run: &str, to: &Path) -> PathBuf {
    let out = scratch.start(run, "20");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let new = judge_in(&scratch.root.join("new"));
    let swap = format!("{}\n{}", new.display(), to.display());
    fs::write(scratch.root.join("old").join("swap"), swap).unwrap();
    let log = scratch.root.join("judged.log");
    fs::write(&log, "").unwrap();
    log
}

/// The SHA-256 of each `judge` that ran, in order.
fn ran(log: &Path) -> Vec<String> {
    let text = fs::read_to_string(log).unwrap();
    text.lines().map(str::to_owned).collect()
}

/// A check program replaced after `revalidate` read it and before the check starts doesn't run.
/// Plan's check replaces the pinned `judge` with the new one, so build's check would start the
/// replacement. `revalidate` refuses instead, names both SHA-256 values, and records nothing.
pub(crate) fn revalidate_refuses_a_check_replaced_before_it_starts() {
    let (scratch, old, new) = judged("pin-replaced");
    let pinned = judge_in(&scratch.root.join("old"));
    let log = swapping(&scratch, "pin-replaced", &pinned);
    let versions = scratch.versions("pin-replaced");

    let out = scratch.invoke("pin-replaced", "revalidate", &[]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    let stderr = text(&out.stderr);
    for expected in ["check-binary-changed", "`build`", "runner pin", &old, &new] {
        assert!(stderr.contains(expected), "{expected}: {stderr}");
    }
    assert_eq!(ran(&log), [old], "only plan's check ran");
    assert_eq!(scratch.versions("pin-replaced"), versions);
}

/// `revalidate` starts the file it read and records, not a file found again by name. Plan's
/// check puts the new `judge` ahead of the pinned one on the search path; build's check still
/// runs the pinned file, and each recorded SHA-256 is the one of the file that ran.
pub(crate) fn revalidate_runs_the_check_file_it_records() {
    let (scratch, old, _) = judged("pin-shadowed");
    let ahead = scratch.root.join("ahead");
    fs::create_dir_all(&ahead).unwrap();
    let pinned = scratch.root.join("old");
    scratch.use_checks_from(&[&ahead, &pinned]);
    let log = swapping(&scratch, "pin-shadowed", &judge_in(&ahead));

    let out = scratch.invoke("pin-shadowed", "revalidate", &[]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let steps = &printed(&out.stdout)["revalidate"]["steps"];
    let recorded: Vec<&str> = (0..2)
        .map(|index| steps[index]["check"]["sha256"].as_str().unwrap())
        .collect();
    assert_eq!(recorded, [old.as_str(), old.as_str()], "{steps:#}");
    assert_eq!(ran(&log), recorded, "{steps:#}");
    let path = judge_in(&pinned);
    assert_eq!(
        steps[1]["check"]["path"],
        path.to_str().unwrap(),
        "{steps:#}"
    );
}

/// When `judge` changes while `runner run` waits on plan's work, the finished result isn't
/// judged by the new file. `run` says the check waits for `runner pin` and blocks with the
/// result and its reported spending kept. After `runner pin`, the next `run` checks the result
/// with the new file without dispatching plan again, and completes.
pub(crate) fn run_keeps_work_that_finished_while_its_check_changed() {
    let (scratch, old, new) = judged("pin-run");
    scratch.answers(&json!({
        "plan": [{ "hang": true, "output": PLAN, "spent": 2 }],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
    let mut runner = scratch.spawn("pin-run", "20");
    scratch.wait_while_running(&mut runner, "started");
    let pinned = judge_in(&scratch.root.join("old"));
    copy_executable(&judge_in(&scratch.root.join("new")), &pinned);
    scratch.release();
    let out = runner.wait_with_output().unwrap();
    let shown = format!("{}\n{}", text(&out.stdout), text(&out.stderr));
    assert_eq!(out.status.code(), Some(3), "{shown}");
    let said = "step `plan` finished, and its check waits for `runner pin`";
    assert!(shown.contains(said), "{shown}");
    assert_changed(&printed(&out.stdout)["blocked"], "plan", &old, &new);
    let status = scratch.status("pin-run");
    assert_eq!(status["results"], json!([]), "{status}");
    assert_eq!(status["pending"]["checking"]["spent"], 2, "{status}");

    scratch.ok("pin-run", "pin", &[]);
    let out = scratch.resume("pin-run");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(scratch.dispatched_steps(), ["plan", "build"]);
    let status = scratch.status("pin-run");
    assert_eq!(status["status"], "complete", "{status}");
    assert_eq!(status["budget"]["spent"], 6, "{status}");
}

/// A check program that isn't found when the run starts gets no pin then. The run pins it to
/// the file found when a step first needs it, and checks with that file.
pub(crate) fn check_found_after_start_is_pinned_when_needed() {
    let scratch = Scratch::new("pin-later");
    fs::write(scratch.work.join("flow.yaml"), JUDGED).unwrap();
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
    let (old, _) = scratch.judges();
    let flow = ["--workflow", "flow.yaml", "--budget", "20"];
    scratch.ok(
        "pin-later",
        "start",
        &[&flow[..], &["--input", "scope=scope.txt"]].concat(),
    );
    let status = scratch.status("pin-later");
    assert_eq!(status["checks"]["judge"], Value::Null, "{status}");

    scratch.use_checks(&old);
    let out = scratch.resume("pin-later");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let status = scratch.status("pin-later");
    assert_eq!(status["status"], "complete", "{status}");
    let pin = &status["checks"]["judge"];
    assert_eq!(pin["sha256"], judge(&old).as_str(), "{status}");
    assert_eq!(pin["path"], judge_in(&old).to_str().unwrap(), "{status}");
}
