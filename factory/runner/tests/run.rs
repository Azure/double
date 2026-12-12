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
        Self { root, state, work }
    }

    fn runner(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_runner"))
            .args(args)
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

    fn start(&self, run: &str, workflow: &str, budget: &str, inputs: &[&str]) {
        let file = format!("{run}.yaml");
        fs::write(self.work.join(&file), workflow).unwrap();
        let mut rest = vec!["--workflow", &file, "--budget", budget];
        for input in inputs {
            rest.extend(["--input", input]);
        }
        self.ok(run, "start", &rest);
    }

    fn next(&self, run: &str) -> Value {
        let out = self.ok(run, "next", &[]);
        serde_json::from_str(&out).unwrap_or_else(|_| Value::String(out.trim().to_owned()))
    }

    fn submit(&self, run: &str, step: &str, output: &str, spent: &str) -> String {
        let file = self.root.join(format!("{run}-{step}-output.json"));
        fs::write(&file, output).unwrap();
        let file = file.to_str().unwrap();
        self.ok(
            run,
            "submit",
            &["--step", step, "--output", file, "--spent", spent],
        )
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

#[test]
fn record_outside_repository() {
    let s = Scratch::new("outside");
    git(&s.work, &["init", "--quiet"]);
    fs::write(s.work.join("r.yaml"), SAMPLE).unwrap();
    git(&s.work, &["add", "--all"]);
    git(&s.work, &["commit", "--quiet", "--message", "fixture"]);

    let inside = s.work.join("state");
    let args = ["start", "--state", inside.to_str().unwrap(), "--run", "r"];
    let refused = s.runner(&[&args[..], &["--workflow", "r.yaml", "--budget", "9"]].concat());
    assert_eq!(refused.status.code(), Some(1));
    assert!(!inside.exists());

    s.start("r", SAMPLE, "9", &["scope=scope.txt"]);
    s.next("r");
    s.submit("r", "write", "{\"scenarios\": 1}\n", "2");
    assert_eq!(s.next("r"), "run `r` is complete");
    assert!(s.state.join("runs/r/record").read_dir().unwrap().count() > 1);
    assert_eq!(git(&s.work, &["status", "--porcelain", "--ignored"]), "");
}

#[test]
fn outputs_stored_by_run() {
    let s = Scratch::new("outputs");
    s.start("r", SAMPLE, "9", &["scope=scope.txt"]);
    s.next("r");
    s.submit("r", "write", "{\"scenarios\": 1}\n", "2");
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
    s.start("r", SAMPLE, "9", &["scope=scope.txt"]);
    let order = s.next("r");
    assert_eq!(
        (order["step"].as_str(), order["agent"].as_str()),
        (Some("write"), Some("Sage"))
    );
    let verdict = s.submit(
        "r",
        "write",
        r#"{"status":"success","summary":"all checks pass"}"#,
        "2",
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
    assert!(repair["actual"].as_str().unwrap().contains("exited with"));
    assert_eq!(repair["artifacts"][0], "runs/r/steps/write/1");

    let retry = s.next("r");
    assert_eq!(
        (retry["step"].as_str(), retry["attempt"].as_u64()),
        (Some("write"), Some(2))
    );
}

#[test]
fn decision_only_on_budget() {
    let s = Scratch::new("decision");
    let failing = SAMPLE.replace(
        r#"[git, hash-object, "{input:write}"]"#,
        "[git, hash-object, absent.txt]",
    );
    let once = SAMPLE.replace("attempts: 2", "attempts: 1");
    s.start("missing", SAMPLE, "9", &[]);
    s.start("attempts", &once, "9", &["scope=scope.txt"]);
    s.next("attempts");
    s.submit("attempts", "write", "{}", "1");
    s.start("failure", &failing, "9", &["scope=scope.txt"]);
    s.next("failure");
    s.submit("failure", "write", "{\"scenarios\": 1}\n", "1");
    s.start("budget", SAMPLE, "2", &["scope=scope.txt"]);

    for (run, cause) in [
        ("missing", "missing-input"),
        ("attempts", "attempts"),
        ("failure", "failure-transition"),
        ("budget", "spending"),
    ] {
        let block = &s.next(run)["blocked"];
        assert_eq!(block["cause"], cause, "{run}");
        let decision = &block["decision"];
        if cause == "spending" {
            assert_eq!(decision, &json!({ "needed": 3, "remaining": 2 }));
        } else {
            assert!(decision.is_null(), "{run} requested a decision");
        }
    }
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
    s.start("blocked", PACKAGED, "9", &["scope=scope.txt"]);
    s.start("ready", SAMPLE, "9", &["scope=scope.txt"]);
    assert_eq!(s.next("blocked")["blocked"]["step"], "write");
    let before = s.status("blocked");

    s.next("ready");
    s.submit("ready", "write", "{\"scenarios\": 1}\n", "2");
    assert_eq!(s.next("ready"), "run `ready` is complete");
    assert_eq!(s.next("blocked")["blocked"]["cause"], "missing-input");
    let after = s.status("blocked");
    assert_eq!(
        (&after["budget"], &after["results"]),
        (&before["budget"], &before["results"])
    );

    fs::write(s.work.join("client.txt"), "example-client 1.0\n").unwrap();
    s.ok("blocked", "supply", &["--input", "client=client.txt"]);
    let order = s.next("blocked");
    assert_eq!(
        (order["step"].as_str(), order["attempt"].as_u64()),
        (Some("write"), Some(1))
    );
    assert_eq!(s.results("blocked", "prepare").len(), 1);
    s.submit("blocked", "write", "{\"scenarios\": 1}\n", "2");
    assert_eq!(s.next("blocked"), "run `blocked` is complete");
}

#[test]
fn authorization_increase_keeps_spending() {
    let s = Scratch::new("authorize");
    let reviewed = SAMPLE
        .replace(
            "kind: command\n    command: [git, hash-object, \"{input:write}\"]",
            "kind: agent\n    agent: Ellis",
        )
        .replace("spending: 0", "spending: 5");
    s.start("r", &reviewed, "3", &["scope=scope.txt"]);
    assert_eq!(s.next("r")["reserved"], 3);
    s.submit("r", "write", "{\"scenarios\": 1}\n", "3");
    let block = s.next("r")["blocked"].clone();
    assert_eq!(block["decision"], json!({ "needed": 5, "remaining": 0 }));

    let out = s.ok("r", "authorize", &["--amount", "5"]);
    let budget: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        budget["budget"],
        json!({ "authorized": 8, "spent": 3, "reserved": 0 })
    );
    let order = s.next("r");
    assert_eq!(
        (order["step"].as_str(), order["reserved"].as_u64()),
        (Some("record"), Some(5))
    );
}

#[test]
fn failed_write_blocks_paid_dispatch() {
    let s = Scratch::new("write");
    s.start("r", SAMPLE, "9", &["scope=scope.txt"]);
    let record = s.state.join("runs/r/record");
    let versions = record.read_dir().unwrap().count();
    let obstruction = record.join(format!("{}.json", versions + 1));
    fs::create_dir(&obstruction).unwrap();
    let state = s.state.to_str().unwrap();
    let failed = s.runner(&["next", "--state", state, "--run", "r"]);
    assert_eq!(failed.status.code(), Some(1));
    assert!(
        failed.stdout.is_empty(),
        "dispatched without a durable reservation"
    );

    fs::remove_dir(&obstruction).unwrap();
    let status = s.status("r");
    assert_eq!(
        (status["budget"]["reserved"].as_u64(), &status["pending"]),
        (Some(0), &Value::Null)
    );
    let order = s.next("r");
    assert_eq!(
        (order["attempt"].as_u64(), order["reserved"].as_u64()),
        (Some(1), Some(3))
    );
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
    s.start(
        "r",
        TWO_INPUTS,
        "9",
        &["first=first.txt", "second=second.txt"],
    );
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
    assert_eq!(status["budget"]["spent"], 3);
}

#[test]
fn changed_input_keeps_cited_outputs() {
    let s = Scratch::new("cited");
    let any_output = SAMPLE.replace(
        r#"[git, diff, --no-index, --quiet, expected.json, "{output}"]"#,
        r#"[git, hash-object, "{output}"]"#,
    );
    s.start("r", &any_output, "9", &["scope=scope.txt"]);
    s.next("r");
    s.submit("r", "write", "first\n", "2");
    assert_eq!(s.next("r"), "run `r` is complete");

    fs::write(s.work.join("scope.txt"), "gadgets\n").unwrap();
    s.ok("r", "supply", &["--input", "scope=scope.txt"]);
    assert_eq!(s.next("r")["attempt"], 1);
    s.submit("r", "write", "second\n", "2");
    assert_eq!(s.next("r"), "run `r` is complete");

    let records = s.results("r", "record");
    assert_eq!(
        records.len(),
        2,
        "the dependent step was reused with a stale input"
    );
    let writes = s.results("r", "write");
    let cited: Vec<&str> = writes
        .iter()
        .map(|r| r["output"].as_str().unwrap())
        .collect();
    assert_eq!(writes[1]["attempt"], 1);
    assert_ne!(cited[0], cited[1], "a new result replaced a cited output");
    assert_eq!(
        fs::read_to_string(s.state.join(cited[0])).unwrap(),
        "first\n"
    );
    assert_eq!(records[1]["inputs"]["write"], cited[1]);
}

/// A check whose failure sends the run back to the step that built the checked output.
const REPAIR_LOOP: &str = r#"
name: repair-loop
inputs: [scope]
required_checks: [scenarios]
start: build
steps:
  - id: build
    kind: agent
    agent: Rowan
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: check, failure: build }
    limits: { attempts: 3, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
  - id: check
    kind: agent
    agent: Ellis
    inputs: [build]
    output_schema: result.schema.json
    validation: [git, diff, --no-index, --quiet, expected.json, "{output}"]
    checks: [scenarios]
    transitions: { success: complete, failure: build }
    limits: { attempts: 3, minutes: 5, spending: 1 }
    after_interruption: { mode: rerun }
"#;

#[test]
fn failed_check_sends_the_repair_to_the_builder() {
    let s = Scratch::new("repair-loop");
    s.start("r", REPAIR_LOOP, "9", &["scope=scope.txt"]);
    assert_eq!(s.next("r")["step"], "build");
    s.submit("r", "build", "{\"expectation\": false}\n", "1");
    let first = s.next("r");
    assert_eq!(first["step"], "check");
    s.submit("r", "check", "{\"scenarios\": 0}\n", "1");

    let order = s.next("r");
    assert_eq!(
        (order["step"].as_str(), order["agent"].as_str()),
        (Some("build"), Some("Rowan")),
        "the check ran again on the output it rejected"
    );
    assert_eq!(order["attempt"], 2);
    let repairs = s.status("r")["repairs"].clone();
    assert_eq!(repairs[0]["role"], "Rowan");

    s.submit("r", "build", "{\"expectation\": true}\n", "1");
    let second = s.next("r");
    assert_eq!(second["step"], "check");
    assert_ne!(
        second["inputs"]["build"], first["inputs"]["build"],
        "the check did not read the rebuilt output"
    );
    s.submit("r", "check", "{\"scenarios\": 1}\n", "1");
    assert_eq!(s.next("r"), "run `r` is complete");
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
    s.start("r", TRIAGE, "9", &["scope=scope.txt"]);
    assert_eq!(s.next("r")["agent"], "Ellis");
    s.submit("r", "triage", r#"{"expectation": true}"#, "1");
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
