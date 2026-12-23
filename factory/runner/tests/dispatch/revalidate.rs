//! `runner revalidate` runs each passing step's check again with the check programs found on the
//! search path now, and sends a step whose check fails back to repair.
use crate::support::{BUILD, PLAN, Scratch, text};
use serde_json::{Value, json};
use std::{env, fs, path::Path, process::Command};

/// The flow from `support`, with the agent steps checked by `judge`, a program on the search path.
pub(crate) const JUDGED: &str = r#"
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
    validation: [judge, judge, plan.json, "{output}"]
    transitions: { success: build, failure: plan }
    limits: { attempts: 2, minutes: 5, spending: 3 }
    after_interruption: { mode: rerun }
  - id: build
    kind: agent
    agent: Rowan
    inputs: [plan, scope]
    output_schema: result.schema.json
    validation: [judge, judge, build.json, "{output}"]
    checks: [scenarios]
    transitions: { success: record, failure: build }
    limits: { attempts: 3, minutes: 5, spending: 5 }
    after_interruption: { mode: rerun }
  - id: record
    kind: command
    command: [git, hash-object, "{input:build}"]
    inputs: [build]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
"#;

/// The exit status of `revalidate` when a step's check failed and the step went back to repair.
const SENT_TO_REPAIR: i32 = 5;

/// Completes run `run` of the judged flow with the old `judge`, then puts the new one first on
/// the search path and pins it, as an operator does when a newer check ships.
fn completed(run: &str) -> Scratch {
    completed_with(run, JUDGED)
}

/// Completes run `run` of `workflow`, a variant of the judged flow, as `completed` does.
fn completed_with(run: &str, workflow: &str) -> Scratch {
    let scratch = Scratch::new(run);
    fs::write(scratch.work.join("flow.yaml"), workflow).unwrap();
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "output": BUILD, "spent": 4 }, { "output": BUILD, "spent": 3 }],
    }));
    let (old, new) = scratch.judges();
    scratch.use_checks(&old);
    let out = scratch.start(run, "20");
    assert!(out.status.success(), "{}", text(&out.stderr));
    scratch.use_checks(&new);
    scratch.ok(run, "pin", &[]);
    scratch
}

/// Makes the new `judge` reject the output that matches `expected`, or nothing when `None`.
fn reject(scratch: &Scratch, expected: Option<&str>) {
    let marker = scratch.root.join("new").join("reject");
    match expected {
        Some(expected) => fs::write(marker, expected).unwrap(),
        None => fs::remove_file(marker).unwrap(),
    }
}

/// The record without its commands, which `revalidate` adds to.
fn without_invocations(status: &Value) -> Value {
    let mut status = status.clone();
    status.as_object_mut().unwrap().remove("invocations");
    status
}

/// The newest command's `changed.revalidate`.
fn entry(status: &Value) -> &Value {
    let invocations = status["invocations"].as_array().unwrap();
    &invocations.last().unwrap()["changed"]["revalidate"]
}

/// Each step the newest `revalidate` checked, with whether it passed.
fn checked(status: &Value) -> Vec<(String, bool)> {
    entry(status)["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| {
            let name = step["step"].as_str().unwrap().to_owned();
            (name, step["passed"].as_bool().unwrap())
        })
        .collect()
}

fn step(name: &str, passed: bool) -> (String, bool) {
    (name.to_owned(), passed)
}

/// Every passing step whose check passes again stays passed. The command and what it checked
/// are recorded; nothing else in the run changes, and nothing is dispatched.
pub(crate) fn revalidate_keeps_a_passing_step() {
    let scratch = completed("recheck-pass");
    let before = scratch.status("recheck-pass");
    let versions = scratch.versions("recheck-pass");

    let out = scratch.invoke("recheck-pass", "revalidate", &[]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
    let after = scratch.status("recheck-pass");
    assert_eq!(printed["revalidate"], *entry(&after));

    assert_eq!(scratch.versions("recheck-pass"), versions + 1);
    assert_eq!(without_invocations(&after), without_invocations(&before));
    let count = |status: &Value| status["invocations"].as_array().unwrap().len();
    assert_eq!(count(&after), count(&before) + 1);
    let invocations = after["invocations"].as_array().unwrap();
    let last = invocations.last().unwrap();
    let line = scratch.line("recheck-pass", "revalidate", &[]);
    assert_eq!(last["command"], json!(line));
    assert!(last["at"].is_string(), "{last:#}");
    assert_eq!(
        checked(&after),
        [
            step("plan", true),
            step("build", true),
            step("record", true)
        ]
    );
    assert_eq!(entry(&after).get("reset"), None);
    assert_eq!(scratch.dispatched_steps(), ["plan", "build"]);
}

/// A step whose check now fails goes to repair as if its first check had failed: a repair task,
/// its failure transition, and then a second attempt under its own limits. The step before it
/// is untouched and doesn't run again. The passing step after it, which read its output, goes
/// back to pending and runs again on the repaired output.
pub(crate) fn revalidate_sends_a_failing_step_to_repair() {
    let scratch = completed("recheck-fail");
    reject(&scratch, Some("build.json"));
    let before = scratch.status("recheck-fail");

    let out = scratch.invoke("recheck-fail", "revalidate", &[]);
    assert_eq!(
        out.status.code(),
        Some(SENT_TO_REPAIR),
        "{}",
        text(&out.stderr)
    );
    let after = scratch.status("recheck-fail");
    assert_eq!(checked(&after), [step("plan", true), step("build", false)]);
    assert_eq!(entry(&after)["steps"][1]["next"], "build");
    assert_eq!(entry(&after)["reset"], json!(["record"]));

    assert_eq!(
        after["results"][0], before["results"][0],
        "plan is untouched"
    );
    let build = &after["results"][1];
    assert_eq!(
        (&build["passed"], &build["revalidated"], &build["next"]),
        (&json!(false), &json!("failed"), &json!("build"))
    );
    let record = &after["results"][2];
    assert_eq!(
        (&record["passed"], &record["revalidated"]),
        (&json!(false), &json!("reset"))
    );
    assert_eq!(
        (&after["status"], &after["current"], &after["blocked"]),
        (&json!("running"), &json!("build"), &Value::Null)
    );
    assert_eq!(after["budget"], before["budget"]);
    let transition = after["transitions"].as_array().unwrap().last().unwrap();
    assert_eq!(
        *transition,
        json!({ "from": "build", "to": "build", "passed": false, "reused": false })
    );
    let repair = after["repairs"].as_array().unwrap().last().unwrap();
    assert_eq!(
        (&repair["step"], &repair["attempt"], &repair["role"]),
        (&json!("build"), &json!(1), &json!("Rowan"))
    );
    assert_eq!(repair["artifacts"], json!([build["output"]]));
    let actual = repair["actual"].as_str().unwrap();
    assert!(actual.contains("rejects `build.json`"), "{actual}");

    reject(&scratch, None);
    let out = scratch.resume("recheck-fail");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(scratch.dispatched_steps(), ["plan", "build", "build"]);
    let order = &scratch.dispatches()[2];
    assert_eq!(
        (&order["attempt"], &order["reserved"], &order["minutes"]),
        (&json!(2), &json!(5), &json!(5))
    );
    assert_eq!(order["repairs"][0]["actual"], json!(actual));
    let done = scratch.status("recheck-fail");
    assert_eq!(done["status"], "complete");
    assert_eq!(
        done["results"][0], before["results"][0],
        "plan is untouched"
    );
    let steps: Vec<&Value> = done["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|result| &result["step"])
        .collect();
    assert_eq!(steps, ["plan", "build", "record", "build", "record"]);
    assert_eq!(done["results"][4]["passed"], true);
}

/// `--step` checks only the named step, and leaves a failing step it doesn't name alone.
pub(crate) fn revalidate_step_limits_the_scope() {
    let scratch = completed("recheck-step");
    reject(&scratch, Some("build.json"));
    let before = scratch.status("recheck-step");

    for name in ["plan", "record"] {
        let out = scratch.invoke("recheck-step", "revalidate", &["--step", name]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        let after = scratch.status("recheck-step");
        assert_eq!(checked(&after), [step(name, true)]);
        assert_eq!(without_invocations(&after), without_invocations(&before));
    }

    let out = scratch.invoke("recheck-step", "revalidate", &["--step", "build"]);
    assert_eq!(
        out.status.code(),
        Some(SENT_TO_REPAIR),
        "{}",
        text(&out.stderr)
    );
    let after = scratch.status("recheck-step");
    assert_eq!(checked(&after), [step("build", false)]);
    assert_eq!(entry(&after)["reset"], json!(["record"]));
}

/// The entry names each check program, the file the runner found for it, and that file's
/// SHA-256. The summary shows them for a pull request description.
pub(crate) fn revalidate_records_each_check_and_its_hash() {
    let scratch = completed("recheck-hash");
    let name = format!("judge{}", env::consts::EXE_SUFFIX);
    let (old, new) = (
        scratch.root.join("old").join(&name),
        scratch.root.join("new").join(&name),
    );
    let out = scratch.invoke("recheck-hash", "revalidate", &["--step", "build"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));

    let status = scratch.status("recheck-hash");
    let check = &entry(&status)["steps"][0]["check"];
    let sha = sha256(&new);
    assert_ne!(sha, sha256(&old), "the copies differ");
    assert_eq!(
        *check,
        json!({ "program": "judge", "path": new.to_str().unwrap(), "sha256": sha })
    );

    let at = status["invocations"][2]["at"].as_str().unwrap();
    let expected = format!(
        "3. Checked 1 passing step again at {at}:
   `runner revalidate --state STATE --run recheck-hash --step build`
   - `build`, attempt 1: passed with `judge` at `<path>`, SHA-256 `{sha}`
"
    );
    let summary = scratch.ok("recheck-hash", "summary", &[]);
    assert!(summary.contains(&expected), "{summary}");
}

/// An unknown step, a step with no passing result, a check program that can't be found, and a
/// step awaiting its result are each rejected, and the record stays as it was.
pub(crate) fn revalidate_rejects_what_it_cannot_check() {
    let scratch = completed("recheck-reject");
    let versions = scratch.versions("recheck-reject");
    let out = scratch.invoke("recheck-reject", "revalidate", &["--step", "nope"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    assert_eq!(text(&out.stderr), "the workflow has no step `nope`");

    scratch.use_checks(&scratch.root.join("nowhere"));
    let out = scratch.invoke("recheck-reject", "revalidate", &[]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    let stderr = text(&out.stderr);
    assert!(
        stderr.contains("can't find the check program `judge`"),
        "{stderr}"
    );
    assert_eq!(scratch.versions("recheck-reject"), versions);

    let out = scratch.launch("unsupplied", &["--workflow", "flow.yaml", "--budget", "5"]);
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    let out = scratch.invoke("unsupplied", "revalidate", &["--step", "plan"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    let stderr = text(&out.stderr);
    assert_eq!(stderr, "step `plan` has no passing result to check again");

    let flow = ["--workflow", "flow.yaml", "--budget", "5", "--input"];
    scratch.ok(
        "waiting",
        "start",
        &[&flow[..], &["scope=scope.txt"]].concat(),
    );
    scratch.ok("waiting", "next", &[]);
    let versions = scratch.versions("waiting");
    let out = scratch.invoke("waiting", "revalidate", &[]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    assert_eq!(
        text(&out.stderr),
        "step `plan` is waiting for its result. Record it with `runner submit` or end it with \
         `runner settle`, then run `revalidate` again."
    );
    assert_eq!(scratch.versions("waiting"), versions);
}

/// A step whose failure transition is `blocked` has no repair to dispatch. Its failed check
/// blocks the run as a first failed check would, and `revalidate` exits with `run`'s status
/// for a block rather than the status that promises a repair.
pub(crate) fn revalidate_reports_a_block_when_the_failure_has_no_repair() {
    let flow = JUDGED.replace("failure: plan }", "failure: blocked }");
    assert_ne!(flow, JUDGED);
    let scratch = completed_with("recheck-block", &flow);
    reject(&scratch, Some("plan.json"));

    let out = scratch.invoke("recheck-block", "revalidate", &["--step", "plan"]);
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    let after = scratch.status("recheck-block");
    assert_eq!(checked(&after), [step("plan", false)]);
    assert_eq!(entry(&after)["steps"][0]["next"], "blocked");
    assert_eq!(entry(&after)["reset"], json!(["build", "record"]));
    assert_eq!(
        (
            &after["status"],
            &after["blocked"]["cause"],
            &after["blocked"]["step"]
        ),
        (
            &json!("blocked"),
            &json!("failure-transition"),
            &json!("plan")
        )
    );
    let summary = scratch.ok("recheck-block", "summary", &[]);
    assert!(summary.contains(", and blocked the run\n"), "{summary}");
}

/// A command step that doesn't read the build and ends the run.
const NOTE: &str = r#"
  - id: note
    kind: command
    command: [git, hash-object, "{input:scope}"]
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
"#;

/// A result that `revalidate` rejects no longer covers its step's checks, though the run once
/// passed the step. `start` refuses a workflow with a path to `complete` that skips a required
/// check, so the run's recorded workflow is edited after the rejection, as an edit to the state
/// directory would: the build's failure now leads through `note` to `complete`. The repair
/// fails too, and the run blocks on the required check instead of completing.
pub(crate) fn rejected_result_no_longer_covers_required_checks() {
    let scratch = completed("recheck-cover");
    reject(&scratch, Some("build.json"));
    let out = scratch.invoke("recheck-cover", "revalidate", &["--step", "build"]);
    assert_eq!(
        out.status.code(),
        Some(SENT_TO_REPAIR),
        "{}",
        text(&out.stderr)
    );

    let record = scratch
        .state
        .join("runs")
        .join("recheck-cover")
        .join("record");
    let latest = scratch.versions("recheck-cover");
    let saved = fs::read(record.join(format!("{latest}.json"))).unwrap();
    let mut saved: Value = serde_json::from_slice(&saved).unwrap();
    let workflow = saved["workflow"].as_str().unwrap();
    let edited = workflow.replace(
        "transitions: { success: record, failure: build }",
        "transitions: { success: record, failure: note }",
    ) + NOTE;
    assert!(edited.contains("failure: note"));
    saved["workflow"] = edited.into();
    let next = record.join(format!("{}.json", latest + 1));
    fs::write(next, serde_json::to_vec(&saved).unwrap()).unwrap();

    let out = scratch.resume("recheck-cover");
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    let blocked = scratch.status("recheck-cover");
    assert_eq!(
        (
            &blocked["status"],
            &blocked["blocked"]["cause"],
            &blocked["blocked"]["resume_when"]
        ),
        (
            &json!("blocked"),
            &json!("missing-checks"),
            &json!("passing results for `scenarios`")
        )
    );
    assert_eq!(scratch.dispatched_steps(), ["plan", "build", "build"]);
}

/// The file's SHA-256 in lowercase hex, from the platform's own tool rather than the runner.
pub(crate) fn sha256(file: &Path) -> String {
    let path = file.to_str().unwrap();
    let out = if cfg!(windows) {
        Command::new("certutil")
            .args(["-hashfile", path, "SHA256"])
            .output()
    } else {
        Command::new("sha256sum").arg(path).output()
    }
    .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let said = String::from_utf8(out.stdout).unwrap();
    let digest = if cfg!(windows) {
        said.lines().nth(1).unwrap().replace(' ', "")
    } else {
        said.split_whitespace().next().unwrap().to_owned()
    };
    assert_eq!(digest.len(), 64, "{said}");
    digest.to_lowercase()
}

/// A workflow like `JUDGED` whose build step has its own transition for a check that finds only
/// the output itself wrong.
fn judged_with_output_failure() -> String {
    JUDGED.replace(
        "transitions: { success: record, failure: build }",
        "transitions: { success: record, failure: plan, output_failure: build }",
    )
}

/// A step whose check now exits 4 takes its `output_failure` transition rather than `failure`.
pub(crate) fn revalidate_takes_the_output_failure_step() {
    let scratch = completed_with("recheck-own-output", &judged_with_output_failure());
    let marker = scratch.root.join("new").join("own-output");
    fs::write(marker, "build.json").unwrap();

    let out = scratch.invoke("recheck-own-output", "revalidate", &[]);
    assert_eq!(
        out.status.code(),
        Some(SENT_TO_REPAIR),
        "{}",
        text(&out.stderr)
    );
    let after = scratch.status("recheck-own-output");
    assert_eq!(entry(&after)["steps"][1]["next"], "build");
    assert_eq!(after["current"], "build");
}

/// A check that now fails with exit status 4, finding only defects in the step's own output,
/// sends the step back to itself through `output_failure`; any other failure takes `failure`.
pub(crate) fn revalidate_returns_an_own_output_failure_to_its_step() {
    let workflow = JUDGED.replace(
        "transitions: { success: record, failure: build }",
        "transitions: { success: record, failure: plan, output_failure: build }",
    );
    assert_ne!(workflow, JUDGED);
    for (rejected, next) in [("build.json\nown", "build"), ("build.json", "plan")] {
        let run = if next == "build" {
            "recheck-own"
        } else {
            "recheck-other"
        };
        let scratch = completed_with(run, &workflow);
        reject(&scratch, Some(rejected));
        let out = scratch.invoke(run, "revalidate", &[]);
        assert_eq!(
            out.status.code(),
            Some(SENT_TO_REPAIR),
            "{}",
            text(&out.stderr)
        );
        let after = scratch.status(run);
        assert_eq!(entry(&after)["steps"][1]["next"], next, "{rejected:?}");
    }
}
