//! A dispatch program that outlives its step's time limit is stopped together with every
//! process it started, so no agent host keeps working, or spending, after the runner moved on.
use crate::{
    run::kill_during_build,
    support::{BUILD, PLAN, Scratch, start_args, text},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Output,
    thread,
    time::Duration,
};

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

/// The dispatch program waits six seconds in two turns for a shared slot, past the one-minute
/// limit that the test shortens to four seconds, then works half a second. The waits it
/// reported don't count toward the limit, so the runner lets it finish and the step passes.
pub(crate) fn slot_waits_do_not_count_toward_the_time_limit() {
    let scratch = Scratch::new("slot-wait");
    scratch.minute("4");
    fs::write(scratch.work.join("flow.yaml"), LIMITED).unwrap();
    scratch.answers(&json!({
        "plan": [{ "slot": [3000, 3000], "work": 500, "output": PLAN, "spent": 1 }],
    }));
    let out = scratch.start("waited", "5");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let status = scratch.status("waited");
    assert_eq!(status["status"], "complete", "{status:#}");
    assert_eq!(status["budget"]["spent"], 1);
}

/// The dispatch program waits one second for a slot, then works twelve, past the four-second
/// limit with the wait left out. The runner stops it at the limit and says it didn't count
/// the wait.
pub(crate) fn work_past_the_time_limit_is_stopped_despite_slot_waits() {
    let scratch = Scratch::new("slot-wait-limit");
    scratch.minute("4");
    fs::write(scratch.work.join("flow.yaml"), LIMITED).unwrap();
    scratch.answers(&json!({
        "plan": [{ "slot": [1000], "work": 12000, "output": PLAN, "spent": 1 }],
    }));
    let out = scratch.start("overran", "5");
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    let status = scratch.status("overran");
    let actual = status["repairs"][0]["actual"].as_str().unwrap();
    assert!(actual.contains("1 minute limit"), "{actual}");
    assert!(
        actual.contains("not counting 1 second it reported waiting"),
        "{actual}"
    );
}

/// The dispatch program reports a one-second wait every second for twenty seconds, as an
/// agent that claims it always waits. The limit, which the test shortens to two seconds,
/// leaves out at most two seconds of waiting, so the runner stops the program at about four.
pub(crate) fn reported_waits_extend_the_limit_at_most_once() {
    let scratch = Scratch::new("slot-wait-cap");
    scratch.minute("2");
    fs::write(scratch.work.join("flow.yaml"), LIMITED).unwrap();
    scratch.answers(&json!({
        "plan": [{ "slot": vec![1000; 20], "output": PLAN, "spent": 1 }],
    }));
    let out = scratch.start("capped", "5");
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    let status = scratch.status("capped");
    let actual = status["repairs"][0]["actual"].as_str().unwrap();
    assert!(actual.contains("not counting 2 of the"), "{actual}");
    assert!(actual.contains("at most the limit again"), "{actual}");
}

/// The dispatch program reports 100 seconds of waiting as it starts, then works twenty
/// seconds. A limit leaves out no more waiting than the program has run when the runner
/// reads the report, so the runner stops it soon after the limit of four seconds, not four
/// seconds later or 100.
pub(crate) fn reported_waits_count_no_more_than_the_time_run() {
    let scratch = Scratch::new("slot-wait-claim");
    scratch.minute("4");
    fs::write(scratch.work.join("flow.yaml"), LIMITED).unwrap();
    scratch.answers(&json!({
        "plan": [{ "claim": [100], "work": 20000, "output": PLAN, "spent": 1 }],
    }));
    let out = scratch.start("claimed", "5");
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    let status = scratch.status("claimed");
    let actual = status["repairs"][0]["actual"].as_str().unwrap();
    let counted: u64 = actual
        .split("not counting ")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .and_then(|seconds| seconds.parse().ok())
        .unwrap_or_else(|| panic!("{actual}"));
    assert!(counted < 4, "{actual}");
    assert!(actual.contains("of the 100 seconds"), "{actual}");
}

/// The dispatch program writes a line that isn't valid UTF-8 to the waits file, then waits six
/// seconds in two turns, past the four-second limit. Only the bad line is skipped, so the
/// waits still extend the limit and the step passes.
pub(crate) fn a_malformed_wait_line_does_not_hide_valid_waits() {
    let scratch = Scratch::new("slot-wait-garbage");
    scratch.minute("4");
    fs::write(scratch.work.join("flow.yaml"), LIMITED).unwrap();
    scratch.answers(&json!({
        "plan": [{ "garbage": true, "slot": [3000, 3000], "work": 500, "output": PLAN, "spent": 1 }],
    }));
    let out = scratch.start("garbled", "5");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let status = scratch.status("garbled");
    assert_eq!(status["status"], "complete", "{status:#}");
}

/// The settings outside the range, each with the run it is tried on.
const INVALID: [(&str, &str); 2] = [("0", "zero"), ("61", "sixty-one")];

/// Every file under `dir` with its content, by path.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            let bytes = fs::read(&path).unwrap();
            found.insert(path, bytes);
        }
    }
    found
}

/// Checks that the runner refused the setting `invalid` with the diagnostic that gives the
/// range.
fn assert_refused(output: &Output, invalid: &str) {
    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    let diagnostic = format!(
        "`FACTORY_RUNNER_MINUTE` is `{invalid}`, which isn't a whole number of seconds from 1 \
         to 60"
    );
    assert!(stderr.contains(&diagnostic), "{stderr}");
}

/// `runner run` with a setting outside the range refuses a new run before it creates the run's
/// folder or starts the dispatch program. The same command with the same run ID then starts
/// the run once the setting is valid.
pub(crate) fn invalid_time_limit_leaves_a_new_run_id_free() {
    let scratch = Scratch::new("invalid-limit-new");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
    for (invalid, run) in INVALID {
        scratch.minute(invalid);
        assert_refused(&scratch.start(run, "20"), invalid);
        let folder = scratch.state.join("runs").join(run);
        assert!(!folder.exists(), "`{invalid}` created the run's folder");
    }
    assert_eq!(scratch.dispatches(), [] as [Value; 0]);

    scratch.minute("60");
    for (_, run) in INVALID {
        let out = scratch.start(run, "20");
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert_eq!(scratch.status(run)["status"], "complete");
    }
}

/// `runner run` with a setting outside the range refuses to resume a run before it records the
/// command, so every file of a run that waits at its first step stays as it was, and no
/// dispatch program starts. `runner status` refuses the setting too.
pub(crate) fn invalid_time_limit_leaves_a_waiting_run_unchanged() {
    let scratch = Scratch::new("invalid-limit-waiting");
    scratch.answers(&json!({ "plan": [{ "output": PLAN, "spent": 1 }] }));
    let output = scratch.invoke("waiting", "start", &start_args("5"));
    assert!(output.status.success(), "{}", text(&output.stderr));
    let folder = scratch.state.join("runs").join("waiting");
    let before = files(&folder);

    for (invalid, _) in INVALID {
        scratch.minute(invalid);
        assert_refused(&scratch.resume("waiting"), invalid);
        assert_refused(&scratch.invoke("waiting", "status", &[]), invalid);
        assert_eq!(files(&folder), before, "`{invalid}` changed the run");
    }
    assert_eq!(scratch.dispatches(), [] as [Value; 0]);

    scratch.minute("60");
    let status = scratch.status("waiting");
    assert_eq!(status["budget"]["reserved"], 0);
    assert!(status["pending"].is_null());
}

/// `runner run` with a setting outside the range refuses to resume an interrupted run before
/// it recovers the pending work, so every file of the run stays as it was. Once the setting is
/// valid, the same command recovers the work and completes the run.
pub(crate) fn invalid_time_limit_leaves_an_interrupted_run_unchanged() {
    let scratch = Scratch::new("invalid-limit-interrupted");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "hang": true }, { "output": BUILD, "spent": 4 }],
    }));
    kill_during_build(&scratch, "interrupted", "20");
    let folder = scratch.state.join("runs").join("interrupted");
    let before = files(&folder);

    for (invalid, _) in INVALID {
        scratch.minute(invalid);
        assert_refused(&scratch.resume("interrupted"), invalid);
        assert_eq!(files(&folder), before, "`{invalid}` changed the run");
    }
    assert_eq!(scratch.dispatched_steps(), ["plan", "build"]);

    scratch.minute("60");
    let out = scratch.resume("interrupted");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(scratch.dispatched_steps(), ["plan", "build", "build"]);
    let status = scratch.status("interrupted");
    assert_eq!(status["status"], "complete");
    assert_eq!(status["budget"]["spent"], 11);
}
