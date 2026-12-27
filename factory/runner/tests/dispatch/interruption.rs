//! Work that never started or was interrupted after a charge doesn't use up a step's attempts;
//! an interruption charged nothing does, because the budget can't bound its reruns.
use crate::support::{BUILD, PLAN, Runner, Scratch, stand_in_runs, start_args, text};
use serde_json::{Value, json};
use std::{
    fmt::Write as _,
    fs,
    io::Read as _,
    panic::{self, AssertUnwindSafe},
    process::ChildStderr,
    sync::mpsc,
    thread,
    time::Duration,
};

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

/// A dispatch program that exits before it reports starting the work, such as a wrapper script
/// that can't find the program it calls, spent nothing. The runner releases the reservation,
/// counts no attempt, and stops with the program's error output, and the next run dispatches
/// the same attempt again.
pub(crate) fn failure_before_starting_uses_no_attempt() {
    let scratch = Scratch::new("silent");
    let missing = "The term 'agent-host' is not recognized as a name of a cmdlet";
    scratch.answers(&json!({
        "plan": [
            { "silent": true, "exit": 1, "stderr": missing },
            { "output": PLAN, "spent": 2 },
        ],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
    let out = scratch.start("silent", "20");
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("before it reported starting the work"),
        "{stderr}"
    );
    assert!(stderr.contains(missing), "{stderr}");
    let status = scratch.status("silent");
    assert_eq!(status["results"], json!([]), "{status}");
    assert!(status["pending"].is_null(), "{status}");
    assert_eq!(
        status["budget"],
        json!({ "authorized": 20, "spent": 0, "reserved": 0 })
    );

    let out = scratch.resume("silent");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(attempts(&scratch, "plan"), [json!(1), json!(1)]);
    let status = scratch.status("silent");
    assert_eq!(status["status"], "complete");
    assert_eq!(status["budget"]["spent"], 6);
}

/// A dispatch program that prints a long log before its error and exits before it reports
/// starting the work has its error quoted: the runner keeps the end of the program's error
/// output, where the error is, and says how many bytes of its start it left out.
pub(crate) fn long_dispatch_error_keeps_its_end() {
    let scratch = Scratch::new("long-error");
    let mut log = String::new();
    for n in 1..=100 {
        writeln!(
            log,
            "Loading {n:03}: agent-host profile /opt/agent-host/profiles/{n:03}.json"
        )
        .unwrap();
    }
    let error = "agent-host: error: the model quota for this subscription is exhausted";
    scratch.answers(&json!({
        "plan": [{ "silent": true, "exit": 1, "stderr": format!("{log}{error}") }],
    }));
    let out = scratch.start("long-error", "20");
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains(&format!("\n{error}")),
        "the error lacks {error:?}:\n{stderr}"
    );
    let marker = format!(
        "[{} earlier bytes of standard error omitted]\n",
        log.len() + error.len() - 4096
    );
    assert!(
        stderr.contains(&marker),
        "the error lacks {marker:?}:\n{stderr}"
    );
    assert!(
        !stderr.contains("Loading 001:"),
        "the error keeps the start of the output:\n{stderr}"
    );
}

/// A dispatch program the runner can't find spends nothing and uses no attempt, and the error
/// names the program and says a program named without a folder is looked up on PATH.
pub(crate) fn missing_dispatch_program_names_path() {
    let scratch = Scratch::new("absent");
    let program = "no-such-dispatch-program-for-runner-tests";
    let mut args = start_args("20").to_vec();
    args.extend(["--", program]);
    let out = scratch.invoke("absent", "run", &args);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains(&format!("cannot start `{program}`")),
        "{stderr}"
    );
    assert!(stderr.contains("PATH"), "{stderr}");
    let status = scratch.status("absent");
    assert_eq!(status["results"], json!([]), "{status}");
    assert!(status["pending"].is_null(), "{status}");
    assert_eq!(status["budget"]["spent"], 0, "{status}");
}

/// Kills the runner while the stand-in hangs in `build`, then lets that stand-in finish and
/// rearms the markers for the next hang.
pub(crate) fn interrupt_build(scratch: &Scratch, mut runner: Runner) {
    scratch.wait_while_running(&mut runner, "started");
    runner.kill().unwrap();
    runner.wait().unwrap();
    scratch.release();
    scratch.wait_for("done");
    scratch.rearm();
}

/// What a forced-failure test unwinds with, so it can tell its own failure from any other.
struct Injected;

/// Starts a run whose stand-in hangs in `build` after `pause` milliseconds, waits until that
/// stand-in runs, and then fails like a test's assertion with the runner still held. The
/// runner's drop waits `patience` polls when one is given. Returns the runner's error output.
fn fail_while_build_hangs(scratch: &Scratch, pause: u64, patience: Option<usize>) -> ChildStderr {
    // Only the first stand-in pauses, so the attempts after the release end at once.
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "hang": true, "pause": pause }, { "hang": true }],
    }));
    let started = scratch.script.with_extension("json.started");
    let log = scratch.script.with_extension("json.log");
    let mut stderr = None;
    let failed = panic::catch_unwind(AssertUnwindSafe(|| {
        let mut runner = scratch.spawn("unwound", "30");
        if let Some(patience) = patience {
            runner.patience = patience;
        }
        if pause == 0 {
            scratch.wait_while_running(&mut runner, "started");
        } else {
            // About sixty seconds of polls for the second work order, which is `build`'s. Its
            // stand-in ends the line just before it pauses.
            for poll in 0.. {
                assert!(poll < 1200, "the runner never dispatched `build`");
                assert_eq!(runner.try_wait().unwrap(), None, "the runner exited");
                let orders = fs::read_to_string(&log).unwrap_or_default();
                if orders.matches('\n').count() == 2 {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
            assert!(!started.exists(), "the stand-in didn't pause");
        }
        stderr = runner.stderr.take();
        // This unwinds like a failed assertion and prints no message.
        panic::resume_unwind(Box::new(Injected));
    }));
    let failure = failed.expect_err("the test body fails");
    assert!(
        failure.is::<Injected>(),
        "the test failed before its stand-in hung"
    );
    stderr.unwrap()
}

/// Checks from outside that the stand-ins finished and the runner, which held `stderr`, ended.
fn nothing_runs(scratch: &Scratch, mut stderr: ChildStderr) {
    assert!(
        scratch.script.with_extension("json.done").exists(),
        "the stand-in never finished"
    );
    assert!(!stand_in_runs(&scratch.script), "a stand-in still runs");
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        let _ = send.send(());
    });
    assert!(
        receive.recv_timeout(Duration::from_secs(10)).is_ok(),
        "the runner still runs"
    );
}

/// A test that fails while its runner waits on a hanging stand-in leaves neither running: the
/// stand-in is released and finishes, and the runner ends.
pub(crate) fn failed_test_stops_the_runner_and_releases_the_stand_in() {
    let scratch = Scratch::new("unwound");
    let stderr = fail_while_build_hangs(&scratch, 0, None);
    nothing_runs(&scratch, stderr);
}

/// The same failure waits for a stand-in that runs but creates `started` only six seconds
/// later.
pub(crate) fn failed_test_waits_for_a_stand_in_that_has_not_reported() {
    let scratch = Scratch::new("unreported");
    let stderr = fail_while_build_hangs(&scratch, 6000, None);
    nothing_runs(&scratch, stderr);
}

/// A stand-in that outlives the failing test's wait keeps its scratch folder, finds its release
/// marker there, and finishes.
pub(crate) fn failed_test_keeps_the_folder_of_a_stand_in_that_outlives_it() {
    let scratch = Scratch::new("outlived");
    // Two waits of two polls each end well before the stand-in's five-second pause does.
    let stderr = fail_while_build_hangs(&scratch, 5000, Some(2));
    let (root, script) = (scratch.root.clone(), scratch.script.clone());
    drop(scratch);
    assert!(root.exists(), "the folder went while its stand-in ran");
    // About twenty seconds of polls.
    for poll in 0.. {
        assert!(poll < 400, "the stand-in never finished");
        if !stand_in_runs(&script) {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(script.with_extension("json.done").exists());
    drop(stderr);
    let _ = fs::remove_dir_all(root);
}

/// A stand-in that has started but has created no `running` file when the failing test's wait
/// ends keeps its scratch folder too. It then starts, finds its release marker there, and
/// finishes.
pub(crate) fn failed_test_keeps_the_folder_of_a_stand_in_that_has_not_reported_it_runs() {
    let scratch = Scratch::new("unstarted");
    scratch.answers(&json!({ "plan": [{ "hang": true }] }));
    let late = scratch.script.with_extension("json.late");
    fs::write(&late, "").unwrap();
    let mut stderr = None;
    let failed = panic::catch_unwind(AssertUnwindSafe(|| {
        let mut runner = scratch.spawn("unstarted", "30");
        // Two waits of two polls each end while the stand-in still waits to start.
        runner.patience = 2;
        scratch.wait_while_running(&mut runner, "spawned");
        assert!(!stand_in_runs(&scratch.script), "the stand-in didn't wait");
        stderr = runner.stderr.take();
        // This unwinds like a failed assertion and prints no message.
        panic::resume_unwind(Box::new(Injected));
    }));
    let failure = failed.expect_err("the test body fails");
    assert!(
        failure.is::<Injected>(),
        "the test failed before its stand-in started"
    );
    let (root, script) = (scratch.root.clone(), scratch.script.clone());
    drop(scratch);
    assert!(
        root.exists(),
        "the folder went while its stand-in waited to start"
    );
    assert!(!stand_in_runs(&script), "the stand-in didn't wait");
    assert!(!script.with_extension("json.started").exists());
    fs::remove_file(&late).unwrap();
    // About twenty seconds of polls for the stand-in to start, find its release, and end.
    let done = script.with_extension("json.done");
    for poll in 0.. {
        assert!(poll < 400, "the stand-in never finished");
        if done.exists() && !stand_in_runs(&script) {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    drop(stderr);
    let _ = fs::remove_dir_all(root);
}

/// An interrupted agent attempt whose step says `rerun` runs again, even after more
/// interruptions than the step's attempt limit. Each interruption whose dispatch program saved
/// no report is charged its reservation, so the budget still bounds the reruns, and attempt
/// numbers keep counting up.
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

/// An interruption charged nothing counts toward the step's attempt limit, because the budget
/// can't bound its reruns. After as many free interruptions as the step's limit, the next
/// resume blocks the step on attempts instead of dispatching it again.
pub(crate) fn free_interruptions_use_up_attempts() {
    let scratch = Scratch::new("free");
    let hang = json!({ "hang": true, "spent": 0 });
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [hang, hang, hang, { "output": BUILD, "spent": 4 }],
    }));
    interrupt_build(&scratch, scratch.spawn("free", "30"));
    // The flow's build step allows three attempts.
    for _ in 0..2 {
        interrupt_build(&scratch, scratch.spawn_resume("free"));
    }

    let out = scratch.resume("free");
    let shown = format!("{}\n{}", text(&out.stdout), text(&out.stderr));
    assert_eq!(out.status.code(), Some(3), "{shown}");
    let last: Value = serde_json::from_str(text(&out.stdout).trim()).unwrap();
    assert_eq!(
        (&last["blocked"]["step"], &last["blocked"]["cause"]),
        (&json!("build"), &json!("attempts")),
        "{last}"
    );
    assert_eq!(attempts(&scratch, "build"), [json!(1), json!(2), json!(3)]);
    let status = scratch.status("free");
    assert_eq!(status["budget"]["spent"], 2, "{status}");
}

/// Work a stopped runner left pending whose dispatch program then reported it never started
/// is settled like work that never started while the runner watched: nothing is charged, no
/// attempt is counted, and the resumed run dispatches the same attempt again.
pub(crate) fn interrupted_unstarted_work_uses_no_attempt() {
    let scratch = Scratch::new("late");
    let never = json!({ "started": false, "reason": "no agent host" });
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "hang": true, "say": never }, { "output": BUILD, "spent": 4 }],
    }));
    interrupt_build(&scratch, scratch.spawn("late", "20"));

    let out = scratch.resume("late");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(attempts(&scratch, "build"), [json!(1), json!(1)]);
    let status = scratch.status("late");
    let build: Vec<&Value> = status["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|result| result["step"] == "build")
        .collect();
    assert_eq!(build.len(), 1, "{status}");
    assert_ne!(build[0]["interrupted"], true, "{status}");
    assert_eq!(status["budget"]["spent"], 2 + 4, "{status}");
}

/// An interrupted attempt is charged the spending its dispatch program reported, when the
/// program finished its report after the runner stopped, instead of the whole reservation.
pub(crate) fn interrupted_work_is_charged_its_saved_report() {
    let scratch = Scratch::new("measured");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "hang": true, "spent": 1 }, { "output": BUILD, "spent": 4 }],
    }));
    interrupt_build(&scratch, scratch.spawn("measured", "30"));

    let out = scratch.resume("measured");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let status = scratch.status("measured");
    let build: Vec<(&Value, &Value)> = status["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|result| result["step"] == "build")
        .map(|result| (&result["interrupted"], &result["spent"]))
        .collect();
    assert_eq!(
        build,
        [(&json!(true), &json!(1)), (&Value::Null, &json!(4))]
    );
    assert_eq!(status["budget"]["spent"], 2 + 1 + 4, "{status}");
}

/// Each attempt's result names the file its dispatch program reported giving the agent in
/// place of a long prompt, whether the attempt was checked or interrupted. A file under the
/// state directory is cited relative to it, like the record's other files; one elsewhere
/// keeps the path the program reported. A step whose program reported no file has none.
pub(crate) fn results_cite_the_prompt_file_their_dispatch_reported() {
    let scratch = Scratch::new("kept");
    let first = "runs/kept/dispatch/build/1/prompt/prompt.md";
    let inside = json!({ "prompt": scratch.state.join(first) });
    let outside = scratch.work.join("long.md");
    let outside = outside.to_str().unwrap();
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [
            { "hang": true, "spent": 1, "say": inside },
            { "output": BUILD, "spent": 4, "say": { "prompt": outside } },
        ],
    }));
    interrupt_build(&scratch, scratch.spawn("kept", "30"));

    let out = scratch.resume("kept");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let status = scratch.status("kept");
    let cited: Vec<(&Value, &Value, &Value)> = status["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|result| {
            (
                &result["step"],
                &result["interrupted"],
                &result["prompt_file"],
            )
        })
        .collect();
    let expected = [
        (&json!("plan"), &Value::Null, &Value::Null),
        (&json!("build"), &json!(true), &json!(first)),
        (&json!("build"), &Value::Null, &json!(outside)),
        (&json!("record"), &Value::Null, &Value::Null),
    ];
    assert_eq!(cited, expected, "{status}");
}

/// `supply` refuses while a stopped runner's work is pending and names `runner settle`.
/// `settle` ends that work as an interrupted attempt without dispatching anything, charges its
/// reservation when its program saved no report, and is recorded with what it settled. Then
/// `supply` works, and the run completes. With nothing pending, `settle` fails unrecorded.
pub(crate) fn settle_ends_a_stopped_runners_work() {
    let scratch = Scratch::new("settle");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "hang": true }, { "output": BUILD, "spent": 4 }],
    }));
    let mut runner = scratch.spawn("settle", "30");
    scratch.wait_while_running(&mut runner, "started");
    runner.kill().unwrap();
    runner.wait().unwrap();
    fs::write(scratch.work.join("scope2.txt"), "gadgets\n").unwrap();
    let supply = ["--input", "scope=scope2.txt"];
    let out = scratch.invoke("settle", "supply", &supply);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("`runner settle`"), "{stderr}");

    let settled = json!({ "settled": { "step": "build", "attempt": 1, "spent": 5 } });
    let shown = scratch.ok("settle", "settle", &[]);
    let shown: Value = serde_json::from_str(&shown).unwrap();
    assert_eq!(shown, settled);
    assert_eq!(scratch.dispatched_steps(), ["plan", "build"]);
    let status = scratch.status("settle");
    assert!(status["pending"].is_null(), "{status}");
    assert_eq!(status["results"][1]["interrupted"], true, "{status}");
    assert_eq!(
        status["budget"],
        json!({ "authorized": 30, "spent": 7, "reserved": 0 })
    );
    let last = status["invocations"].as_array().unwrap().last().unwrap();
    assert_eq!(
        last["command"],
        json!(scratch.line("settle", "settle", &[]))
    );
    assert_eq!(last["changed"], settled);
    let summary = scratch.ok("settle", "summary", &[]);
    assert!(
        summary.contains("Settled attempt 1 of step `build`, charging 5 units"),
        "{summary}"
    );

    let again = scratch.invoke("settle", "settle", &[]);
    assert_eq!(again.status.code(), Some(1), "{}", text(&again.stdout));
    let recorded = scratch.status("settle")["invocations"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(recorded, status["invocations"].as_array().unwrap().len());

    scratch.release();
    scratch.wait_for("done");
    assert_eq!(
        scratch.ok("settle", "supply", &supply),
        "input `scope` changed\n"
    );
    let out = scratch.resume("settle");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(scratch.status("settle")["status"], "complete");
}
