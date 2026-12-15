//! The run record survives restarts, and only checks advance a run.
#![cfg(test)]

use serde_json::Value;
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

    fn start(&self, run: &str, workflow: &str, inputs: &[&str]) {
        let file = format!("{run}.yaml");
        fs::write(self.work.join(&file), workflow).unwrap();
        let mut rest = vec!["--workflow", &file];
        for input in inputs {
            rest.extend(["--input", input]);
        }
        self.ok(run, "start", &rest);
    }

    fn status(&self, run: &str) -> Value {
        serde_json::from_str(&self.ok(run, "status", &[])).unwrap()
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
        "runner start --state <dir> --run <id> --workflow <file> [--input <name>=<file>]...",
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
    let changed = s.root.join("scope.txt");
    fs::write(&changed, "gadgets\n").unwrap();
    let input = format!("scope={}", changed.to_str().unwrap());
    assert_eq!(
        s.ok("r", "supply", &["--input", &input]),
        "input `scope` changed\n"
    );
    assert!(s.state.join("runs/r/record").read_dir().unwrap().count() > 1);
    assert_eq!(git(&s.work, &["status", "--porcelain", "--ignored"]), "");
}

#[test]
fn failed_write_changes_nothing() {
    let s = Scratch::new("write");
    s.start("r", SAMPLE, &["scope=scope.txt"]);
    let record = s.state.join("runs/r/record");
    let obstruction = record.join("2.json");
    fs::create_dir(&obstruction).unwrap();
    let changed = s.root.join("scope.txt");
    fs::write(&changed, "gadgets\n").unwrap();
    let input = format!("scope={}", changed.to_str().unwrap());
    let state = s.state.to_str().unwrap();
    let args = ["supply", "--state", state, "--run", "r", "--input", &input];
    assert_eq!(s.runner(&args).status.code(), Some(1));

    fs::remove_dir(&obstruction).unwrap();
    assert_eq!(s.status("r")["inputs"]["scope"], 1);
    s.ok("r", "supply", &["--input", &input]);
    assert_eq!(s.status("r")["inputs"]["scope"], 2);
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
