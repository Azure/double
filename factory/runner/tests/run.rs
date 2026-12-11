//! The run record survives restarts, and only checks advance a run.
#![cfg(test)]

use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

/// A run's private directories under the system temporary directory, outside every repository.
struct Scratch {
    root: PathBuf,
    state: PathBuf,
    work: PathBuf,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}

const RESULT_SCHEMA: &str = r#"{"type":"object","properties":{"expectation":{"type":"boolean"}}}"#;

/// One agent step checked against `expected.json`, then a command step that reads its output.
const SAMPLE: &str = r#"
name: sample
inputs: [scope]
required_checks: [scenarios]
start: write
steps:
  - id: write
    kind: agent
    agent: Sage
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, diff, --no-index, --quiet, expected.json, "{output}"]
    checks: [scenarios]
    transitions: { success: record, failure: write }
    limits: { attempts: 2, minutes: 5, spending: 3 }
    after_interruption: { mode: rerun }
  - id: record
    kind: command
    command: [git, hash-object, "{input:write}"]
    inputs: [write]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
"#;

impl Scratch {
    fn new(test: &str) -> Self {
        let root = env::temp_dir().join(format!("factory-runner-{test}-{}", std::process::id()));
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        let (state, work) = (root.join("state"), root.join("work"));
        fs::create_dir_all(&state).unwrap();
        fs::create_dir_all(&work).unwrap();
        fs::write(work.join("result.schema.json"), RESULT_SCHEMA).unwrap();
        fs::write(work.join("expected.json"), "{\"scenarios\": 1}\n").unwrap();
        fs::write(work.join("scope.txt"), "widgets\n").unwrap();
        fs::write(root.join("gitconfig"), "").unwrap();
        Self { root, state, work }
    }

    /// Runs the runner in the work directory. The Git commands its steps run read no user or
    /// system configuration, so a setting such as line-ending conversion adds no warnings.
    fn runner(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_runner"))
            .args(args)
            .env("GIT_CONFIG_GLOBAL", self.root.join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .current_dir(&self.work)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    /// Runs a record command against `run` and returns its standard output.
    fn ok(&self, run: &str, command: &str, rest: &[&str]) -> String {
        let state = self.state.to_str().unwrap();
        let mut args = vec![command, "--state", state, "--run", run];
        args.extend_from_slice(rest);
        let out = self.runner(&args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "runner {args:?} failed: {stderr}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn start(&self, run: &str, workflow: &str, inputs: &[&str]) {
        let file = format!("{run}.yaml");
        fs::write(self.work.join(&file), workflow).unwrap();
        let mut rest = vec!["--workflow", &file];
        for input in inputs {
            rest.extend(["--input", input]);
        }
        self.ok(run, "start", &rest);
    }

    fn next(&self, run: &str) -> Value {
        let out = self.ok(run, "next", &[]);
        serde_json::from_str(&out).unwrap_or_else(|_| Value::String(out.trim().to_owned()))
    }

    fn submit(&self, run: &str, step: &str, output: &str) -> String {
        let file = self.root.join(format!("{run}-{step}-output.json"));
        fs::write(&file, output).unwrap();
        let file = file.to_str().unwrap();
        self.ok(run, "submit", &["--step", step, "--output", file])
    }

    fn status(&self, run: &str) -> Value {
        serde_json::from_str(&self.ok(run, "status", &[])).unwrap()
    }

    fn results(&self, run: &str, step: &str) -> Vec<Value> {
        let status = self.status(run);
        let results = status["results"].as_array().unwrap();
        results
            .iter()
            .filter(|r| r["step"] == step)
            .cloned()
            .collect()
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=runner",
            "-c",
            "user.email=runner@example.invalid",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn assert_usage_error(out: &Output, usage: &str) {
    assert_eq!(
        out.status.code(),
        Some(2),
        "stdout: {}; stderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        format!("usage: {usage}\n")
    );
}

#[test]
fn start_rejects_undefined_options() {
    let s = Scratch::new("start-option");
    fs::write(s.work.join("r.yaml"), SAMPLE).unwrap();
    let out = s.runner(&[
        "start",
        "--state",
        s.state.to_str().unwrap(),
        "--run",
        "r",
        "--workflow",
        "r.yaml",
        "--input",
        "scope=scope.txt",
        "--workflw",
        "r.yaml",
    ]);
    assert_usage_error(
        &out,
        "runner start --state <dir> --run <id> --workflow <file> [--workdir <dir>] [--input <name>=<file>]...",
    );
    assert!(s.state.read_dir().unwrap().next().is_none());
}

#[test]
fn supply_rejects_undefined_options() {
    let s = Scratch::new("supply-option");
    s.start("r", SAMPLE, &["scope=scope.txt"]);
    let before = s.status("r");
    fs::write(s.work.join("changed.txt"), "gadgets\n").unwrap();
    let out = s.runner(&[
        "supply",
        "--state",
        s.state.to_str().unwrap(),
        "--run",
        "r",
        "--input",
        "scope=changed.txt",
        "--workflow",
        "r.yaml",
    ]);
    assert_usage_error(
        &out,
        "runner supply --state <dir> --run <id> --input <name>=<file>",
    );
    assert_eq!(s.status("r"), before);
    assert!(!s.state.join("runs/r/inputs/scope/2").exists());
}

#[test]
fn status_rejects_undefined_options() {
    let s = Scratch::new("status-option");
    s.start("r", SAMPLE, &["scope=scope.txt"]);
    let out = s.runner(&[
        "status",
        "--state",
        s.state.to_str().unwrap(),
        "--run",
        "r",
        "--input",
        "scope=scope.txt",
    ]);
    assert_usage_error(&out, "runner status --state <dir> --run <id>");
}

#[test]
fn start_rejects_repeated_workdir() {
    let s = Scratch::new("workdir-option");
    fs::write(s.work.join("r.yaml"), SAMPLE).unwrap();
    let out = s.runner(&[
        "start",
        "--state",
        s.state.to_str().unwrap(),
        "--run",
        "r",
        "--workflow",
        "r.yaml",
        "--workdir",
        ".",
        "--workdir",
        ".",
    ]);
    assert_usage_error(
        &out,
        "runner start --state <dir> --run <id> --workflow <file> [--workdir <dir>] [--input <name>=<file>]...",
    );
    assert!(s.state.read_dir().unwrap().next().is_none());
}

#[test]
fn next_rejects_undefined_options() {
    let s = Scratch::new("next-option");
    s.start("r", SAMPLE, &["scope=scope.txt"]);
    let before = s.status("r");
    let state = s.state.to_str().unwrap();
    let out = s.runner(&["next", "--state", state, "--run", "r", "--step", "write"]);
    assert_usage_error(&out, "runner next --state <dir> --run <id>");
    assert_eq!(s.status("r"), before);
}

#[test]
fn submit_rejects_undefined_options() {
    let s = Scratch::new("submit-option");
    s.start("r", SAMPLE, &["scope=scope.txt"]);
    s.next("r");
    let before = s.status("r");
    let state = s.state.to_str().unwrap();
    let out = s.runner(&[
        "submit",
        "--state",
        state,
        "--run",
        "r",
        "--step",
        "write",
        "--outptu",
        "expected.json",
    ]);
    assert_usage_error(
        &out,
        "runner submit --state <dir> --run <id> --step <step> --output <file>",
    );
    assert_eq!(s.status("r"), before);
}

#[test]
fn record_outside_repository() {
    let s = Scratch::new("outside");
    git(&s.work, &["init", "--quiet"]);
    fs::write(s.work.join("r.yaml"), SAMPLE).unwrap();
    git(&s.work, &["add", "--all"]);
    git(&s.work, &["commit", "--quiet", "--message", "fixture"]);

    let inside = s.work.join("state");
    let args = ["start", "--state", inside.to_str().unwrap(), "--run", "r"];
    let refused = s.runner(&[&args[..], &["--workflow", "r.yaml"]].concat());
    assert_eq!(refused.status.code(), Some(1));
    assert!(!inside.exists());

    s.start("r", SAMPLE, &["scope=scope.txt"]);
    s.next("r");
    s.submit("r", "write", "{\"scenarios\": 1}\n");
    assert_eq!(s.next("r"), "run `r` is complete");
    assert!(s.state.join("runs/r/record").read_dir().unwrap().count() > 1);
    assert_eq!(git(&s.work, &["status", "--porcelain", "--ignored"]), "");
}

#[test]
fn outputs_stored_by_run() {
    let s = Scratch::new("outputs");
    s.start("r", SAMPLE, &["scope=scope.txt"]);
    s.next("r");
    s.submit("r", "write", "{\"scenarios\": 1}\n");
    s.next("r");
    let write = fs::read_to_string(s.state.join("runs/r/steps/write/1")).unwrap();
    assert_eq!(write, "{\"scenarios\": 1}\n");
    let hash = fs::read_to_string(s.state.join("runs/r/steps/record/1")).unwrap();
    assert_eq!(
        hash.trim(),
        git(&s.work, &["hash-object", "expected.json"]).trim()
    );
    for (step, output) in [
        ("write", "runs/r/steps/write/1"),
        ("record", "runs/r/steps/record/1"),
    ] {
        assert_eq!(s.results("r", step)[0]["output"], output);
    }

    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../schemas/examples/inventory.json");
    let mut pack: Value = serde_json::from_slice(&fs::read(examples).unwrap()).unwrap();
    pack["scenarios"][0]["implementation"] =
        json!({ "result": "passed", "artifact": "runs/r/steps/record/1" });
    let matrix = check_pack(&pack);
    assert_eq!(matrix[0]["level"], "implemented");
}

/// Checks a pack with the specification pack checker, built from this workspace.
fn check_pack(pack: &Value) -> Value {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../schemas/Cargo.toml");
    let mut child = Command::new(env!("CARGO"))
        .args(["run", "--quiet", "--locked", "--manifest-path"])
        .arg(manifest)
        .args(["--", "validate"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    serde_json::to_writer(child.stdin.take().unwrap(), pack).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn agent_success_claim_does_not_advance() {
    let s = Scratch::new("claim");
    s.start("r", SAMPLE, &["scope=scope.txt"]);
    let order = s.next("r");
    assert_eq!(
        (order["step"].as_str(), order["agent"].as_str()),
        (Some("write"), Some("Sage"))
    );
    let verdict = s.submit(
        "r",
        "write",
        r#"{"status":"success","summary":"all checks pass"}"#,
    );
    assert_eq!(verdict.trim(), "step `write` failed its check");

    let status = s.status("r");
    assert_eq!(status["current"], "write");
    assert_eq!(s.results("r", "record"), Vec::<Value>::new());
    let repair = &status["repairs"][0];
    assert_eq!(repair["role"], "Sage");
    assert_eq!(repair["inputs"]["scope"], "runs/r/inputs/scope/1");
    assert!(
        repair["expected"]
            .as_str()
            .unwrap()
            .contains("expected.json")
    );
    assert!(
        repair["actual"]
            .as_str()
            .unwrap()
            .ends_with("` exited with status 1")
    );
    assert_eq!(repair["artifacts"][0], "runs/r/steps/write/1");

    let retry = s.next("r");
    assert_eq!(
        (retry["step"].as_str(), retry["attempt"].as_u64()),
        (Some("write"), Some(2))
    );
}

#[test]
fn blocked_run_records_cause() {
    let s = Scratch::new("cause");
    let failing = SAMPLE.replace(
        r#"[git, hash-object, "{input:write}"]"#,
        "[git, hash-object, absent.txt]",
    );
    let once = SAMPLE.replace("attempts: 2", "attempts: 1");
    s.start("missing", SAMPLE, &[]);
    s.start("attempts", &once, &["scope=scope.txt"]);
    s.next("attempts");
    s.submit("attempts", "write", "{}");
    s.start("failure", &failing, &["scope=scope.txt"]);
    s.next("failure");
    s.submit("failure", "write", "{\"scenarios\": 1}\n");
    // `start` refuses a definition with a path that skips a required check, so this run's
    // recorded workflow loses the check afterwards, as an edit to the state directory would.
    s.start("checks", SAMPLE, &["scope=scope.txt"]);
    let record = s.state.join("runs/checks/record");
    let latest = record.read_dir().unwrap().count();
    let saved = fs::read(record.join(format!("{latest}.json"))).unwrap();
    let mut saved: Value = serde_json::from_slice(&saved).unwrap();
    let workflow = saved["workflow"].as_str().unwrap();
    saved["workflow"] = workflow.replace("    checks: [scenarios]\n", "").into();
    let edited = serde_json::to_vec(&saved).unwrap();
    fs::write(record.join(format!("{}.json", latest + 1)), edited).unwrap();
    s.next("checks");
    s.submit("checks", "write", "{\"scenarios\": 1}\n");
    let unstartable = SAMPLE.replace(
        r#"[git, hash-object, "{input:write}"]"#,
        "[no-such-program-for-runner-tests]",
    );
    s.start("unstartable", &unstartable, &["scope=scope.txt"]);
    s.next("unstartable");
    s.submit("unstartable", "write", "{\"scenarios\": 1}\n");

    let blocks = [
        ("missing", "write", "missing-input"),
        ("attempts", "write", "attempts"),
        ("failure", "record", "failure-transition"),
        ("checks", "record", "missing-checks"),
    ];
    let continues = [
        "`scope` has a checked value",
        "a corrected input after diagnosis",
        "a corrected input",
        "passing results for `scenarios`",
    ];
    for ((run, step, cause), when) in blocks.into_iter().zip(continues) {
        let block = &s.next(run)["blocked"];
        assert_eq!(
            (&block["step"], &block["cause"], &block["resume_when"]),
            (&json!(step), &json!(cause), &json!(when)),
            "{run}"
        );
    }
    let block = &s.next("unstartable")["blocked"];
    let when = block["resume_when"].as_str().unwrap();
    assert_eq!(
        (&block["step"], &block["cause"]),
        (&json!("record"), &json!("failure-transition"))
    );
    assert!(
        when.starts_with(
            "a new run whose step programs start: cannot start `no-such-program-for-runner-tests`: "
        ),
        "{when}"
    );
}

/// A step that reads an output the run can't have produced yet never starts: `start` refuses
/// the definition, so no run blocks waiting for that output.
#[test]
fn start_refuses_a_read_before_its_step_passes() {
    let s = Scratch::new("unproduced");
    // `write` reads the output of `record`, which runs only after `write` passes.
    let unproduced = SAMPLE.replacen("    inputs: [scope]\n", "    inputs: [scope, record]\n", 1);
    fs::write(s.work.join("unproduced.yaml"), unproduced).unwrap();
    let out = s.runner(&[
        "start",
        "--state",
        s.state.to_str().unwrap(),
        "--run",
        "r",
        "--workflow",
        "unproduced.yaml",
        "--input",
        "scope=scope.txt",
    ]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(
            "step `write` reads the output of `record`, but a path from the start step reaches \
             `write` before `record` passes"
        ),
        "{stderr}"
    );
    assert!(!s.state.join("runs/r").exists());
}

/// Prepares from the scope, then needs a client package before Sage writes scenarios.
const PACKAGED: &str = r#"
name: packaged
inputs: [scope, client]
required_checks: [scenarios]
start: prepare
steps:
  - id: prepare
    kind: command
    command: [git, hash-object, "{input:scope}"]
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: write, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
  - id: write
    kind: agent
    agent: Sage
    inputs: [prepare, client]
    output_schema: result.schema.json
    validation: [git, diff, --no-index, --quiet, expected.json, "{output}"]
    checks: [scenarios]
    transitions: { success: complete, failure: write }
    limits: { attempts: 2, minutes: 5, spending: 3 }
    after_interruption: { mode: rerun }
"#;

#[test]
fn blocked_step_resumes_same_run() {
    let s = Scratch::new("resume");
    s.start("blocked", PACKAGED, &["scope=scope.txt"]);
    s.start("ready", SAMPLE, &["scope=scope.txt"]);
    assert_eq!(s.next("blocked")["blocked"]["step"], "write");
    let before = s.status("blocked");

    s.next("ready");
    s.submit("ready", "write", "{\"scenarios\": 1}\n");
    assert_eq!(s.next("ready"), "run `ready` is complete");
    assert_eq!(s.next("blocked")["blocked"]["cause"], "missing-input");
    let after = s.status("blocked");
    assert_eq!(after["results"], before["results"]);

    fs::write(s.work.join("client.txt"), "example-client 1.0\n").unwrap();
    s.ok("blocked", "supply", &["--input", "client=client.txt"]);
    let order = s.next("blocked");
    assert_eq!(
        (order["step"].as_str(), order["attempt"].as_u64()),
        (Some("write"), Some(1))
    );
    assert_eq!(s.results("blocked", "prepare").len(), 1);
    s.submit("blocked", "write", "{\"scenarios\": 1}\n");
    assert_eq!(s.next("blocked"), "run `blocked` is complete");
}

#[test]
fn failed_write_blocks_paid_dispatch() {
    let s = Scratch::new("write");
    s.start("r", SAMPLE, &["scope=scope.txt"]);
    let record = s.state.join("runs/r/record");
    let versions = record.read_dir().unwrap().count();
    let obstruction = record.join(format!("{}.json", versions + 1));
    fs::create_dir(&obstruction).unwrap();
    let state = s.state.to_str().unwrap();
    let failed = s.runner(&["next", "--state", state, "--run", "r"]);
    assert_eq!(failed.status.code(), Some(1));
    assert!(
        failed.stdout.is_empty(),
        "dispatched without a durable attempt"
    );

    fs::remove_dir(&obstruction).unwrap();
    assert_eq!(s.status("r")["pending"], Value::Null);
    assert_eq!(s.next("r")["attempt"], 1);
}

/// Two command steps, each reading one input.
const TWO_INPUTS: &str = r#"
name: two-inputs
inputs: [first, second]
required_checks: [hashed]
start: one
steps:
  - id: one
    kind: command
    command: [git, hash-object, "{input:first}"]
    inputs: [first]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: two, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: two
    kind: command
    command: [git, hash-object, "{input:second}"]
    inputs: [second]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    checks: [hashed]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;

#[test]
fn reuse_checks_inputs() {
    let s = Scratch::new("reuse");
    fs::write(s.work.join("first.txt"), "one\n").unwrap();
    fs::write(s.work.join("second.txt"), "two\n").unwrap();
    s.start("r", TWO_INPUTS, &["first=first.txt", "second=second.txt"]);
    assert_eq!(s.next("r"), "run `r` is complete");

    let same = s.ok("r", "supply", &["--input", "first=first.txt"]);
    assert_eq!(same.trim(), "input `first` is unchanged");
    fs::write(s.work.join("second.txt"), "changed\n").unwrap();
    s.ok("r", "supply", &["--input", "second=second.txt"]);
    assert_eq!(s.next("r"), "run `r` is complete");

    assert_eq!(s.results("r", "one").len(), 1);
    let two = s.results("r", "two");
    assert_eq!(two.len(), 2);
    assert_eq!(two[1]["inputs"]["second"], "runs/r/inputs/second/2");
    let status = s.status("r");
    let reused: Vec<(&str, bool)> = status["transitions"]
        .as_array()
        .unwrap()
        .iter()
        .skip(2)
        .map(|t| (t["from"].as_str().unwrap(), t["reused"].as_bool().unwrap()))
        .collect();
    assert_eq!(reused, [("one", true), ("two", false)]);
}

/// Acceptance failures go to Ellis for triage, which routes a wrong expectation to Sage.
const TRIAGE: &str = r#"
name: triage
inputs: [scope]
required_checks: [acceptance]
start: acceptance
steps:
  - id: acceptance
    kind: command
    command: [git, hash-object, absent.txt]
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    checks: [acceptance]
    transitions: { success: complete, failure: triage }
    limits: { attempts: 2, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
  - id: triage
    kind: agent
    agent: Ellis
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions:
      success: repair
      failure: blocked
      branches:
        - when: /expectation
          to: scenario-review
    limits: { attempts: 1, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: scenario-review
    kind: agent
    agent: Sage
    inputs: [triage]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: acceptance, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: repair
    kind: agent
    agent: Rowan
    inputs: [triage]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: acceptance, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;

#[test]
fn test_expectation_failure_goes_to_scenario_review() {
    let s = Scratch::new("expectation");
    s.start("r", TRIAGE, &["scope=scope.txt"]);
    assert_eq!(s.next("r")["agent"], "Ellis");
    s.submit("r", "triage", r#"{"expectation": true}"#);
    let order = s.next("r");
    assert_eq!(
        (order["step"].as_str(), order["agent"].as_str()),
        (Some("scenario-review"), Some("Sage"))
    );
    let status = s.status("r");
    let roles: Vec<&str> = status["repairs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["role"].as_str().unwrap())
        .collect();
    assert_eq!(roles, ["Ellis"]);
}

/// A command step that stops its own runner the first time it runs, as a crash would. Each run
/// of the command appends a line to `runs.log`.
#[cfg(unix)]
const CRASH: &str = r#"
name: crash
inputs: [scope]
required_checks: [scenarios]
start: record
steps:
  - id: record
    kind: command
    command: [sh, -c, 'echo run >> runs.log; test -e crashed || { touch crashed; kill -9 $PPID; exit 0; }; cat "$0"', "{input:scope}"]
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    checks: [scenarios]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;

#[cfg(unix)]
#[test]
fn interrupted_command_step_runs_again() {
    use std::os::unix::process::ExitStatusExt;

    let s = Scratch::new("interrupted");
    s.start("r", CRASH, &["scope=scope.txt"]);
    let state = s.state.to_str().unwrap();
    let crashed = s.runner(&["next", "--state", state, "--run", "r"]);
    assert_eq!(crashed.status.signal(), Some(9));
    assert_eq!(s.status("r")["pending"]["step"], "record");

    assert_eq!(s.next("r"), "run `r` is complete");
    let results = s.results("r", "record");
    assert_eq!(
        (results.len(), &results[0]["attempt"], &results[0]["passed"]),
        (1, &json!(1), &json!(true))
    );
    let output = fs::read_to_string(s.state.join("runs/r/steps/record/1")).unwrap();
    assert_eq!(output, "widgets\n");
    let runs = fs::read_to_string(s.work.join("runs.log")).unwrap();
    assert_eq!(runs, "run\nrun\n");
}

/// `CRASH` with a step that changes something outside the run, so a rerun could repeat it.
#[cfg(unix)]
#[test]
fn interrupted_verify_step_blocks_for_diagnosis() {
    use std::os::unix::process::ExitStatusExt;

    let s = Scratch::new("interrupted-verify");
    let verify = CRASH.replace(
        "after_interruption: { mode: rerun }",
        "after_interruption: { mode: verify, command: [sh, -c, 'echo verify >> verify.log'] }",
    );
    s.start("r", &verify, &["scope=scope.txt"]);
    let state = s.state.to_str().unwrap();
    let crashed = s.runner(&["next", "--state", state, "--run", "r"]);
    assert_eq!(crashed.status.signal(), Some(9));

    let block = &s.next("r")["blocked"];
    assert_eq!(
        (
            &block["step"],
            &block["cause"],
            &block["resume_when"],
            &block["role"]
        ),
        (
            &json!("record"),
            &json!("unknown-outcome"),
            &json!("diagnosis establishes whether the interrupted action took effect"),
            &json!("Noor")
        )
    );
    let runs = fs::read_to_string(s.work.join("runs.log")).unwrap();
    assert_eq!(runs, "run\n");
    assert_eq!(s.results("r", "record"), Vec::<Value>::new());
}

/// A command step that copies its input. `TICK` in its command or validation makes that program
/// start a background process that appends a line to `ticks` each second and ends after 150.
#[cfg(unix)]
const SLOW: &str = r#"
name: slow
inputs: [scope]
required_checks: [scenarios]
start: record
steps:
  - id: record
    kind: command
    command: [sh, -c, 'cat "$0"; COMMAND', "{input:scope}"]
    inputs: [scope]
    output_schema: result.schema.json
    validation: [sh, -c, 'VALIDATION']
    checks: [scenarios]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 1, spending: 1 }
    after_interruption: { mode: rerun }
"#;

#[cfg(unix)]
const TICK: &str =
    "(i=0; while [ $i -lt 150 ]; do echo tick >> ticks; i=$((i+1)); sleep 1; done) & wait";

#[cfg(unix)]
#[test]
fn step_stops_at_time_limit() {
    use std::{thread, time::Duration};

    let runs = [
        ("COMMAND", "VALIDATION", ""),
        ("VALIDATION", "COMMAND", "widgets\n"),
    ]
    .map(|(slow, quick, output)| {
        let s = Scratch::new(&format!("time-limit-{slow}"));
        let workflow = SLOW.replace(slow, TICK).replace(quick, "true");
        s.start("r", &workflow, &["scope=scope.txt"]);
        let next = Command::new(env!("CARGO_BIN_EXE_runner"))
            .args(["next", "--state", s.state.to_str().unwrap(), "--run", "r"])
            .current_dir(&s.work)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        (s, next, output)
    });
    for (s, mut next, output) in runs {
        assert!(next.wait().unwrap().success());
        let ticks = || {
            let ticks = fs::read_to_string(s.work.join("ticks")).unwrap();
            ticks.lines().count()
        };
        let stopped = ticks();
        assert!((30..120).contains(&stopped), "{stopped} ticks");
        thread::sleep(Duration::from_secs(3));
        assert_eq!(ticks(), stopped);
        let status = s.status("r");
        assert_eq!(
            (&status["status"], &status["blocked"]["cause"]),
            (&json!("blocked"), &json!("failure-transition"))
        );
        assert_eq!(s.results("r", "record")[0]["passed"], false);
        let actual = status["repairs"][0]["actual"].as_str().unwrap();
        let stopped = "` ran past the step's time limit and was stopped";
        assert!(actual.ends_with(stopped), "{actual}");
        let retained = fs::read_to_string(s.state.join("runs/r/steps/record/1")).unwrap();
        assert_eq!(retained, output);
    }
}

#[test]
fn failed_start_can_be_retried_with_the_same_id() {
    let s = Scratch::new("retry");
    fs::write(s.work.join("r.yaml"), SAMPLE).unwrap();
    let state = s.state.to_str().unwrap();
    let start = [
        "start",
        "--state",
        state,
        "--run",
        "r",
        "--workflow",
        "r.yaml",
    ];
    let bogus = s.runner(&[&start[..], &["--input", "bogus=scope.txt"]].concat());
    assert_eq!(bogus.status.code(), Some(1));
    let unreadable = s.runner(&[&start[..], &["--input", "scope=missing.txt"]].concat());
    assert_eq!(unreadable.status.code(), Some(1));

    s.start("r", SAMPLE, &["scope=scope.txt"]);
    assert_eq!(s.status("r")["inputs"]["scope"], 1);

    // A start that stopped after it created the run directory and before it wrote version 1.
    fs::create_dir_all(s.state.join("runs/q/record")).unwrap();
    s.start("q", SAMPLE, &["scope=scope.txt"]);
    assert_eq!(s.status("q")["current"], "write");

    let again = s.runner(&[&start[..], &["--input", "scope=scope.txt"]].concat());
    assert_eq!(again.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&again.stderr),
        "run `r` already exists\n"
    );
}

/// `start` validates and stores one read of the workflow file. The file here is a pipe that
/// yields a valid workflow on its first open and one the validator rejects on its second.
#[cfg(unix)]
#[test]
fn start_stores_the_text_it_validated() {
    use std::{
        fs::OpenOptions,
        io::{Read, Write},
        os::unix::fs::OpenOptionsExt,
        thread,
        time::Duration,
    };

    let s = Scratch::new("single-read");
    let fifo = s.work.join("workflow.yaml");
    let made = Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(made.success());
    let invalid = SAMPLE.replace(
        "    inputs: [scope]\n    output_schema",
        "    inputs: [missing]\n    output_schema",
    );
    let writer = {
        let (fifo, texts) = (fifo.clone(), [SAMPLE.to_owned(), invalid]);
        thread::spawn(move || {
            for text in texts {
                let mut pipe = OpenOptions::new().write(true).open(&fifo).unwrap();
                let _ = pipe.write_all(text.as_bytes());
                drop(pipe);
                // The first reader reaches end of file before the second open.
                thread::sleep(Duration::from_secs(1));
            }
        })
    };
    let state = s.state.to_str().unwrap();
    let started = s.runner(&[
        "start",
        "--state",
        state,
        "--run",
        "r",
        "--workflow",
        fifo.to_str().unwrap(),
        "--input",
        "scope=scope.txt",
    ]);
    // Release a writer that waits for a second reader.
    let mut drain = OpenOptions::new()
        .read(true)
        .custom_flags(0o4000)
        .open(&fifo)
        .unwrap();
    while !writer.is_finished() {
        let _ = drain.read(&mut [0; 4096]);
        thread::sleep(Duration::from_millis(10));
    }
    writer.join().unwrap();

    let stderr = String::from_utf8_lossy(&started.stderr);
    assert!(started.status.success(), "{stderr}");
    assert_eq!(s.status("r")["workflow"], SAMPLE);
}

#[test]
fn supply_never_replaces_an_input_version_another_writer_kept() {
    let s = Scratch::new("kept-input");
    s.start("r", SAMPLE, &["scope=scope.txt"]);
    // Another `supply` kept version 2 of the input and hasn't written its record yet.
    let other = s.state.join("runs/r/inputs/scope/2");
    fs::write(&other, "other\n").unwrap();

    let changed = s.root.join("scope.txt");
    fs::write(&changed, "gadgets\n").unwrap();
    let input = format!("scope={}", changed.to_str().unwrap());
    s.ok("r", "supply", &["--input", &input]);

    assert_eq!(fs::read_to_string(&other).unwrap(), "other\n");
    let cited = s.status("r")["inputs"]["scope"].as_u64().unwrap();
    let kept = s.state.join(format!("runs/r/inputs/scope/{cited}"));
    assert_eq!(fs::read_to_string(kept).unwrap(), "gadgets\n");
}

/// Starts run `r` with the state directory given exactly as `state`, from the working tree.
fn start_with_state(s: &Scratch, state: &str) -> Output {
    fs::write(s.work.join("r.yaml"), SAMPLE).unwrap();
    s.runner(&[
        "start",
        "--state",
        state,
        "--run",
        "r",
        "--workflow",
        "r.yaml",
    ])
}

#[test]
fn state_outside_the_tree_through_a_parent_component_is_accepted() {
    let s = Scratch::new("parent");
    git(&s.work, &["init", "--quiet"]);
    let out = start_with_state(&s, "../outside");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(s.root.join("outside/runs/r/record/1.json").is_file());
}

#[cfg(unix)]
#[test]
fn state_inside_the_tree_through_a_symbolic_link_is_refused() {
    let s = Scratch::new("link");
    git(&s.work, &["init", "--quiet"]);
    fs::create_dir(s.work.join("inner")).unwrap();
    let link = s.root.join("link");
    std::os::unix::fs::symlink(s.work.join("inner"), &link).unwrap();
    let out = start_with_state(&s, link.join("state").to_str().unwrap());
    assert_eq!(out.status.code(), Some(1));
    assert!(!s.work.join("inner/state").exists());
}
