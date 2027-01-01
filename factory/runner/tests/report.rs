//! `runner report` run as a program on state folders made by the test.
#![cfg(test)]

use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU32, Ordering},
};

const WORKFLOW: &str = r#"
name: sample
inputs: [scope]
required_checks: []
start: a
steps:
  - id: a
    kind: command
    command: [git, hash-object, "{input:scope}"]
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: b, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
  - id: b
    kind: command
    command: [git, hash-object, "{input:a}"]
    inputs: [a]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: c, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
  - id: c
    kind: command
    command: [git, hash-object, "{input:b}"]
    inputs: [b]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
"#;

/// A state folder under the system temporary directory, removed when the test ends.
struct State {
    root: PathBuf,
}

impl State {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its scratch directories"
    )]
    fn new(name: &str) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "runner-report-{name}-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("runs")).unwrap();
        Self { root }
    }

    fn run(&self, name: &str) -> PathBuf {
        self.root.join("runs").join(name)
    }

    /// Writes record version 1 for the run, with the steps in `passed` passed.
    fn record(&self, name: &str, status: &str, current: &str, passed: &[&str], changed: &[Value]) {
        self.record_in(WORKFLOW, name, status, current, passed, changed);
    }

    fn record_in(
        &self,
        workflow: &str,
        name: &str,
        status: &str,
        current: &str,
        passed: &[&str],
        changed: &[Value],
    ) {
        let results: Vec<Value> = passed
            .iter()
            .map(|step| {
                json!({"step": step, "attempt": 1, "inputs": {}, "output": null, "validation": [],
                    "passed": true, "next": "b", "spent": 0})
            })
            .collect();
        let invocations: Vec<Value> = changed
            .iter()
            .map(|change| json!({"command": ["runner"], "at": "2030-01-03T01:00:00Z", "changed": change}))
            .collect();
        let record = json!({
            "run": name, "workflow": workflow,
            "workdir": "/home/someone/secret-workdir",
            "status": status, "current": current, "inputs": {},
            "budget": {"authorized": 0, "spent": 0, "reserved": 0},
            "pending": null, "blocked": null, "results": results,
            "transitions": [], "repairs": [], "invocations": invocations,
        });
        let dir = self.run(name).join("record");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("1.json"), record.to_string()).unwrap();
    }

    /// Writes a dispatch attempt; `nano` is the usage it reports, or none for no usage file.
    fn attempt(&self, run: &Path, step: &str, attempt: u32, nano: Option<u64>, started: &str) {
        assert!(
            run.starts_with(&self.root),
            "a dispatch belongs under the state folder"
        );
        let dir = run.join("dispatch").join(step).join(attempt.to_string());
        fs::create_dir_all(&dir).unwrap();
        if let Some(nano) = nano {
            let usage = json!({"totalNanoAiu": nano, "sessionStartTime": started});
            fs::write(dir.join("usage.json"), usage.to_string()).unwrap();
        }
    }

    fn report(&self, json: bool) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_runner"));
        command
            .current_dir(&self.root)
            .args(["report", "--state", "."]);
        if json {
            command.arg("--json");
        }
        command.output().unwrap()
    }
}

impl Drop for State {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn stdout(out: &Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout.clone()).unwrap()
}

/// The cells of the table row for `run`.
fn row(table: &str, run: &str) -> Vec<String> {
    let line = table
        .lines()
        .find(|line| line.starts_with('|') && line.split('|').any(|cell| cell.trim() == run))
        .unwrap_or_else(|| panic!("no row for {run} in\n{table}"));
    let cells: Vec<&str> = line.trim_matches('|').split(" | ").collect();
    cells.iter().map(|cell| cell.trim().to_owned()).collect()
}

/// Two runs of one service: a complete one and one with a single step passed.
fn two_runs() -> State {
    let state = State::new("two");
    let done = state.run("alpha-1");
    state.record("alpha-1", "complete", "c", &["a", "b", "c"], &[]);
    state.attempt(
        &done,
        "a",
        1,
        Some(2_000_000_000),
        "2030-01-02T03:05:00.000Z",
    );
    state.attempt(
        &done,
        "b",
        1,
        Some(1_000_000_000),
        "2030-01-02T04:00:00.000Z",
    );
    state.attempt(&done, "b", 2, None, "2030-01-02T04:30:00.000Z");
    state.attempt(
        &done,
        "c",
        1,
        Some(3_500_000_000),
        "2030-01-02T05:00:00.000Z",
    );
    fs::write(
        done.join("guard-ledger.jsonl"),
        "{\"step\":\"b\",\"at\":\"2030-01-02T04:00:00.1234567Z\"}\n\
         {\"step\":\"a\",\"at\":\"2030-01-02T03:04:05.5Z\"}\n",
    )
    .unwrap();
    let live = state.run("alpha-2");
    state.record(
        "alpha-2",
        "running",
        "b",
        &["a"],
        &[json!({"acted": {"action": 1}})],
    );
    state.attempt(
        &live,
        "a",
        1,
        Some(2_000_000_000),
        "2030-01-03T00:00:00.000Z",
    );
    state
}

#[test]
fn a_complete_and_an_unfinished_run_show_their_bars_credits_attempts_and_start() {
    let table = stdout(&two_runs().report(false));
    let done = row(&table, "alpha-1");
    assert_eq!(done[0], "alpha");
    assert_eq!(done[2], "complete");
    assert_eq!(done[3], "[###] 3/3");
    assert_eq!(done[5], "6.50");
    assert_eq!(done[6], "4");
    assert_eq!(done[7], "2030-01-02T03:04:05Z");
    assert_eq!(done[8], "none left");
    let live = row(&table, "alpha-2");
    assert_eq!(live[2], "running");
    assert_eq!(live[3], "[#>.] 1/3");
    assert_eq!(live[4], "b");
    assert_eq!(live[5], "2.00");
    assert_eq!(live[6], "1");
    // No ledger: the start is the earlier of the dispatch and the record's command, and the
    // run has been going for one hour with one step passed and two to go.
    assert_eq!(live[7], "2030-01-03T00:00:00Z");
    assert_eq!(live[8], "~4.00 credits, ~2h 0m");
    assert!(table.contains("Estimate"), "{table}");
}

#[test]
fn a_run_with_a_restore_command_is_reported_and_status_reads_it() {
    let state = State::new("restore");
    let run = state.run("beta-1");
    let restore = json!({"restore": {"record": 3, "step": "a", "reason": "rolled back by hand"}});
    let unknown = json!({"mystery": {"x": 1}});
    state.record("beta-1", "running", "a", &[], &[restore, unknown]);
    state.attempt(
        &run,
        "a",
        1,
        Some(1_000_000_000),
        "2030-01-04T00:00:00.000Z",
    );
    let table = stdout(&state.report(false));
    let cells = row(&table, "beta-1");
    assert_eq!(cells[2], "running");
    assert_eq!(cells[5], "1.00");
    assert!(cells[9].contains("mystery"), "{cells:?}");
    assert!(!table.contains("rolled back"), "{table}");
    for command in ["status", "summary"] {
        let out = Command::new(env!("CARGO_BIN_EXE_runner"))
            .current_dir(&state.root)
            .args([command, "--state", ".", "--run", "beta-1"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{command}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn backup_copies_inside_a_run_folder_are_not_counted() {
    let state = State::new("backup");
    let run = state.run("gamma-1");
    state.record("gamma-1", "running", "a", &[], &[]);
    state.attempt(
        &run,
        "a",
        1,
        Some(1_000_000_000),
        "2030-01-04T00:00:00.000Z",
    );
    let backup = run.join("state-before-restore-20300104T000000Z");
    state.attempt(
        &backup,
        "a",
        1,
        Some(7_000_000_000),
        "2030-01-04T00:00:00.000Z",
    );
    state.attempt(
        &backup,
        "a",
        2,
        Some(7_000_000_000),
        "2030-01-04T00:10:00.000Z",
    );
    fs::create_dir_all(run.join("operator").join("dispatch").join("a").join("1")).unwrap();
    let table = stdout(&state.report(false));
    let cells = row(&table, "gamma-1");
    assert_eq!(cells[5], "1.00", "{table}");
    assert_eq!(cells[6], "1", "{table}");
}

/// A link in a run's folder can lead to the credits, attempts, and times of another run, so the
/// report counts only the run's own folders and files.
#[cfg(unix)]
#[test]
fn links_in_a_run_folder_are_not_followed() {
    use std::os::unix::fs::symlink;

    let state = State::new("links");
    let elsewhere = state.root.join("elsewhere");
    let started = "2030-01-04T00:00:00Z";
    state.attempt(&elsewhere, "a", 1, Some(7_000_000_000), started);
    state.attempt(&elsewhere, "build/verify", 1, Some(7_000_000_000), started);
    fs::write(
        elsewhere.join("guard-ledger.jsonl"),
        json!({ "at": started }).to_string(),
    )
    .unwrap();
    for (name, link, attempts) in [
        ("dispatch-1", "dispatch", "0"),
        ("step-1", "dispatch/a", "0"),
        ("call-1", "dispatch/build", "0"),
        ("attempt-1", "dispatch/a/1", "0"),
        // The attempt is the run's own; only its usage is not.
        ("usage-1", "dispatch/a/1/usage.json", "1"),
        ("ledger-1", "guard-ledger.jsonl", "0"),
    ] {
        state.record(name, "running", "a", &[], &[]);
        let place = state.run(name).join(link);
        fs::create_dir_all(place.parent().unwrap()).unwrap();
        symlink(elsewhere.join(link), &place).unwrap();
        assert!(place.exists(), "{link} leads to the other run");

        let table = stdout(&state.report(false));
        let cells = row(&table, name);
        assert_eq!(cells[5], "0.00", "{table}");
        assert_eq!(cells[6], attempts, "{table}");
        assert_eq!(cells[7], "-", "{table}");
    }
}

#[test]
fn the_report_prints_no_absolute_path() {
    let state = two_runs();
    let restore = json!({"restore": {"record": 1, "step": "a"}});
    state.record("alpha-3", "running", "a", &[], &[restore]);
    for json in [false, true] {
        let text = stdout(&state.report(json));
        let root = state.root.to_string_lossy().into_owned();
        assert!(!text.contains(&root), "{text}");
        assert!(!text.contains("secret-workdir"), "{text}");
        assert!(!text.contains("/home"), "{text}");
        assert!(!text.contains(":\\"), "{text}");
        assert!(
            !text
                .split_whitespace()
                .any(|word| word.len() > 1 && word.starts_with('/')),
            "{text}"
        );
    }
}

#[test]
fn json_matches_the_table() {
    let state = two_runs();
    let table = stdout(&state.report(false));
    let report: Value = serde_json::from_str(&stdout(&state.report(true))).unwrap();
    let runs = report["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 2);
    for run in runs {
        let cells = row(&table, run["run"].as_str().unwrap());
        assert_eq!(cells[0], run["service"].as_str().unwrap());
        assert_eq!(cells[2], run["status"].as_str().unwrap());
        let steps = format!("{}/{}", run["steps_passed"], run["steps_total"]);
        assert!(cells[3].ends_with(&steps), "{cells:?}");
        assert_eq!(cells[5], format!("{:.2}", run["credits"].as_f64().unwrap()));
        assert_eq!(cells[6], run["attempts"].to_string());
        assert_eq!(cells[7], run["started"].as_str().unwrap());
    }
    let live = runs.iter().find(|run| run["run"] == "alpha-2").unwrap();
    assert_eq!(live["estimate"]["credits"].as_f64().unwrap(), 4.0);
    assert_eq!(live["estimate"]["seconds"], 7200);
    assert_eq!(live["credits"].as_f64().unwrap(), 2.0);
}

#[test]
fn folders_without_a_record_are_counted_and_not_listed() {
    let state = two_runs();
    fs::create_dir_all(state.run("notes-only-1")).unwrap();
    let table = stdout(&state.report(false));
    assert!(
        table.contains("1 folders under `runs` have no record"),
        "{table}"
    );
    assert!(!table.contains("notes-only-1"), "{table}");
}

const BRANCHING: &str = r#"
name: branching
inputs: [scope]
required_checks: []
start: a
steps:
  - id: a
    kind: command
    command: [git, hash-object, "{input:scope}"]
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions:
      success: b
      failure: blocked
      branches:
        - when: /other
          to: z
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
  - id: z
    kind: command
    command: [git, hash-object, "{input:a}"]
    inputs: [a]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
  - id: b
    kind: command
    command: [git, hash-object, "{input:a}"]
    inputs: [a]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
"#;

#[test]
fn the_start_is_the_earliest_of_the_ledger_the_record_and_the_dispatches() {
    let state = State::new("start");
    let run = state.run("delta-1");
    state.record(
        "delta-1",
        "running",
        "b",
        &["a"],
        &[json!({"acted": {"action": 1}})],
    );
    state.attempt(
        &run,
        "a",
        1,
        Some(2_000_000_000),
        "2030-01-03T03:00:00.000Z",
    );
    fs::write(
        run.join("guard-ledger.jsonl"),
        "{\"step\":\"a\",\"at\":\"2030-01-03T05:00:00Z\"}\n",
    )
    .unwrap();
    let cells = row(&stdout(&state.report(false)), "delta-1");
    // The record's command at 01:00 precedes the ledger's 05:00: four hours, one step, two to go.
    assert_eq!(cells[7], "2030-01-03T01:00:00Z");
    assert_eq!(cells[8], "~4.00 credits, ~8h 0m");
}

#[test]
fn the_estimate_counts_only_the_steps_the_run_takes() {
    let state = State::new("branch");
    let run = state.run("eps-1");
    state.record_in(
        BRANCHING,
        "eps-1",
        "running",
        "b",
        &["a"],
        &[json!({"acted": {"action": 1}})],
    );
    state.attempt(
        &run,
        "a",
        1,
        Some(2_000_000_000),
        "2030-01-03T00:00:00.000Z",
    );
    let cells = row(&stdout(&state.report(false)), "eps-1");
    // a and b are the path; z is a branch this run doesn't take.
    assert_eq!(cells[3], "[#>] 1/2");
    assert_eq!(cells[8], "~2.00 credits, ~1h 0m");
}

/// A workflow whose default path from `a` is `a`, `b`, `c` and whose branch is `a`, `z`.
const LONG_DEFAULT: &str = r#"
name: long-default
inputs: [scope]
required_checks: []
start: a
steps:
  - id: a
    kind: command
    command: [git, hash-object, "{input:scope}"]
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions:
      success: b
      failure: blocked
      branches:
        - when: /other
          to: z
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
  - id: b
    kind: command
    command: [git, hash-object, "{input:a}"]
    inputs: [a]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: c, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
  - id: c
    kind: command
    command: [git, hash-object, "{input:b}"]
    inputs: [b]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
  - id: z
    kind: command
    command: [git, hash-object, "{input:a}"]
    inputs: [a]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
"#;

/// Rewrites a field of the run's record version 1.
fn patch(state: &State, run: &str, change: impl FnOnce(&mut Value)) {
    let file = state.run(run).join("record").join("1.json");
    let mut record: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    change(&mut record);
    fs::write(file, record.to_string()).unwrap();
}

#[test]
fn a_taken_branch_counts_before_its_target_has_a_result() {
    let state = State::new("taken");
    let run = state.run("kappa-1");
    state.record_in(
        LONG_DEFAULT,
        "kappa-1",
        "running",
        "z",
        &["a"],
        &[json!({"acted": {"action": 1}})],
    );
    patch(&state, "kappa-1", |record| {
        record["results"][0]["next"] = json!("z");
    });
    state.attempt(
        &run,
        "a",
        1,
        Some(2_000_000_000),
        "2030-01-03T00:00:00.000Z",
    );
    let cells = row(&stdout(&state.report(false)), "kappa-1");
    // The run took the branch to z, which has no result yet: a and z, not a, b and c.
    assert_eq!(cells[3], "[#>] 1/2");
    assert_eq!(cells[4], "z");
    assert_eq!(cells[8], "~2.00 credits, ~1h 0m");
}

#[test]
fn a_path_that_supply_replaced_is_not_counted() {
    let state = State::new("replaced");
    let run = state.run("mu-1");
    state.record_in(LONG_DEFAULT, "mu-1", "running", "b", &["a"], &[]);
    let moved = |to: &str| json!({"from": "a", "to": to, "passed": true, "reused": false});
    patch(&state, "mu-1", |record| {
        // The run routed a to z, then supply restarted the walk and a routed to b instead.
        record["transitions"] = json!([moved("z"), moved("b")]);
        record["walk"] = json!(1);
    });
    state.attempt(
        &run,
        "a",
        1,
        Some(2_000_000_000),
        "2030-01-03T00:00:00.000Z",
    );
    let cells = row(&stdout(&state.report(false)), "mu-1");
    // z never ran and the current walk doesn't go there: a, b and c.
    assert_eq!(cells[3], "[#>.] 1/3");
    assert_eq!(cells[4], "b");
}

#[test]
fn identifiers_that_parse_but_are_not_valid_are_not_printed() {
    let state = State::new("identifiers");
    state.record("nu-1", "running", "a", &[], &[]);
    patch(&state, "nu-1", |record| {
        record["current"] = json!("/home/secret-user/step");
    });
    state.record("nu-2", "running", "a", &[], &[]);
    patch(&state, "nu-2", |record| {
        record["pending"] = json!({"step": "C:\\secret-user\\step", "attempt": 1,
            "inputs": {}, "reserved": 0});
    });
    state.record_in(
        &WORKFLOW.replacen("name: sample", "name: /home/secret-user/flow", 1),
        "nu-3",
        "running",
        "a",
        &[],
        &[],
    );
    for json in [false, true] {
        let text = stdout(&state.report(json));
        assert!(!text.contains("secret-user"), "{text}");
    }
    let table = stdout(&state.report(false));
    for run in ["nu-1", "nu-2"] {
        let cells = row(&table, run);
        assert_eq!(cells[4], "-", "{table}");
        assert!(cells[9].contains("not in the workflow"), "{table}");
    }
    assert!(
        row(&table, "nu-3")[9].contains("workflow name is not valid"),
        "{table}"
    );
}

#[test]
fn a_step_that_has_not_run_since_supply_takes_its_success_transition() {
    let state = State::new("fresh");
    let run = state.run("xi-1");
    state.record_in(LONG_DEFAULT, "xi-1", "running", "a", &["a"], &[]);
    patch(&state, "xi-1", |record| {
        // a passed and routed to z; supply then changed an input, so the walk starts again at a.
        record["results"][0]["next"] = json!("z");
        record["transitions"] = json!([{"from": "a", "to": "z", "passed": true, "reused": false}]);
        record["walk"] = json!(1);
    });
    state.attempt(
        &run,
        "a",
        1,
        Some(2_000_000_000),
        "2030-01-03T00:00:00.000Z",
    );
    let cells = row(&stdout(&state.report(false)), "xi-1");
    // Nothing has run in the new walk, so a is not known to route to z: a, b and c.
    assert_eq!(cells[3], "[#>.] 1/3");
    assert_eq!(cells[4], "a");
}

/// A workflow that declares a step whose id is not a valid identifier.
const BAD_ID: &str = r#"
name: bad-id
inputs: [scope]
required_checks: []
start: "/home/secret-user/step"
steps:
  - id: "/home/secret-user/step"
    kind: command
    command: [git, hash-object, "{input:scope}"]
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
"#;

#[test]
fn a_declared_step_id_that_is_not_valid_is_not_printed() {
    let state = State::new("badid");
    let id = "/home/secret-user/step";
    state.record_in(BAD_ID, "omicron-1", "running", id, &[], &[]);
    state.record_in(BAD_ID, "omicron-2", "running", "x", &[], &[]);
    patch(&state, "omicron-2", |record| {
        record["pending"] = json!({"step": id, "attempt": 1, "inputs": {}, "reserved": 0});
    });
    for json in [false, true] {
        let text = stdout(&state.report(json));
        assert!(!text.contains("secret-user"), "{text}");
    }
    let table = stdout(&state.report(false));
    for run in ["omicron-1", "omicron-2"] {
        let cells = row(&table, run);
        assert_eq!(cells[4], "-", "{table}");
        assert!(cells[9].contains("not in the workflow"), "{table}");
    }
}
#[test]
fn an_unreadable_row_prints_no_value_from_the_bad_record_or_workflow() {
    let state = State::new("badpath");
    state.record("lambda-1", "running", "a", &[], &[]);
    patch(&state, "lambda-1", |record| {
        record["status"] = json!("/home/secret-user/status");
    });
    state.record_in(
        "name: x\nunknown_/home/secret-user/flow: 1\n",
        "lambda-2",
        "running",
        "a",
        &[],
        &[],
    );
    state.record("lambda-3", "running", "a", &[], &[]);
    patch(&state, "lambda-3", |record| {
        record["workflow"] = json!("start: C:\\secret-user\\flow\nsteps: 5\n");
    });
    for json in [false, true] {
        let text = stdout(&state.report(json));
        assert!(!text.contains("secret-user"), "{text}");
        assert!(text.matches("unreadable").count() >= 3, "{text}");
    }
    let table = stdout(&state.report(false));
    assert!(
        row(&table, "lambda-1")[9].contains("record is not valid"),
        "{table}"
    );
    assert!(
        row(&table, "lambda-2")[9].contains("workflow is not valid"),
        "{table}"
    );
}

/// A workflow whose second step calls `checks`, which calls `probes`.
const CALLING: &str = r"
name: calling
inputs: []
required_checks: []
start: a
steps:
  - id: a
    kind: command
    transitions: { success: build }
  - id: build
    kind: workflow
    workflow: checks
    transitions: { success: complete }
";

const CHECKS: &str = r"
name: checks
inputs: []
required_checks: []
start: verify
steps:
  - id: verify
    kind: command
    transitions: { success: deeper }
  - id: deeper
    kind: workflow
    workflow: probes
    transitions: { success: complete }
";

const PROBES: &str = r"
name: probes
inputs: []
required_checks: []
start: probe
steps:
  - id: probe
    kind: command
    transitions: { success: complete }
";

/// A run of `CALLING` stopped at `current`, which is also its pending step when `pending` is set.
fn stopped_in_a_call(state: &State, run: &str, current: &str, pending: bool) {
    state.record_in(CALLING, run, "running", current, &["a"], &[]);
    patch(state, run, |record| {
        record["results"][0]["next"] = json!("build");
        record["children"] = json!({"checks": CHECKS, "probes": PROBES});
        if pending {
            record["current"] = json!("build");
            record["pending"] = json!({"step": current, "attempt": 1, "inputs": {}, "reserved": 0});
        }
    });
}

#[test]
fn a_step_inside_a_called_workflow_is_shown_with_its_call_step() {
    let state = State::new("called");
    let steps = [
        ("pi-1", "build/verify", false),
        ("pi-2", "build/deeper/probe", false),
        ("pi-3", "build/verify", true),
    ];
    for (run, step, pending) in steps {
        stopped_in_a_call(&state, run, step, pending);
    }
    let table = stdout(&state.report(false));
    let document: Value = serde_json::from_str(&stdout(&state.report(true))).unwrap();
    for (at, (run, step, _)) in steps.into_iter().enumerate() {
        let cells = row(&table, run);
        assert_eq!(cells[3], "[#>] 1/2", "{table}");
        assert_eq!(cells[4], step, "{table}");
        assert_eq!(document["runs"][at]["current_step"], step);
        assert_eq!(document["runs"][at]["notes"], json!([]));
    }
    assert!(!table.contains("Note"), "{table}");
}

#[test]
fn attempts_inside_called_workflows_are_counted() {
    let state = State::new("nested");
    stopped_in_a_call(&state, "sigma-1", "build/deeper/probe", false);
    let run = state.run("sigma-1");
    for (step, nano, started) in [
        ("a", 1_000_000_000, "2030-01-03T01:00:00Z"),
        ("build/verify", 2_000_000_000, "2030-01-03T00:00:00Z"),
        ("build/deeper/probe", 4_000_000_000, "2030-01-03T03:00:00Z"),
        // Neither an attempt's own files nor a folder that is not a step's holds a dispatch.
        ("build/verify/1/copy", 8_000_000_000, "2030-01-03T09:00:00Z"),
        ("build/verify.saved", 8_000_000_000, "2030-01-03T09:00:00Z"),
        ("Verify-old", 8_000_000_000, "2030-01-03T09:00:00Z"),
        ("2-verify", 8_000_000_000, "2030-01-03T09:00:00Z"),
        ("build/Verify-old", 8_000_000_000, "2030-01-03T09:00:00Z"),
        ("build/2-verify", 8_000_000_000, "2030-01-03T09:00:00Z"),
    ] {
        state.attempt(&run, step, 1, Some(nano), started);
    }
    let cells = row(&stdout(&state.report(false)), "sigma-1");
    assert_eq!(cells[5], "7.00");
    assert_eq!(cells[6], "3");
    assert_eq!(cells[7], "2030-01-03T00:00:00Z");
    // One of two steps passed in the three hours since the called workflow's first dispatch.
    assert_eq!(cells[8], "~7.00 credits, ~3h 0m");
}

#[test]
fn a_call_path_the_workflows_do_not_declare_is_not_shown() {
    let state = State::new("undeclared");
    let steps = [
        "build/nope",
        "nope/verify",
        "a/verify",
        "build/probe",
        "build/verify/probe",
        "build/",
    ];
    for (at, step) in steps.into_iter().enumerate() {
        stopped_in_a_call(&state, &format!("rho-{at}"), step, false);
    }
    let table = stdout(&state.report(false));
    let document: Value = serde_json::from_str(&stdout(&state.report(true))).unwrap();
    for at in 0..steps.len() {
        let cells = row(&table, &format!("rho-{at}"));
        assert_eq!(cells[4], "-", "{table}");
        assert!(cells[9].contains("not in the workflow"), "{table}");
        assert_eq!(document["runs"][at]["current_step"], Value::Null);
    }
}

#[test]
fn a_running_run_with_every_step_passed_has_nothing_left_to_estimate() {
    let state = State::new("allpassed");
    let run = state.run("zeta-1");
    state.record("zeta-1", "running", "c", &["a", "b", "c"], &[]);
    state.attempt(
        &run,
        "a",
        1,
        Some(1_000_000_000),
        "2030-01-03T00:00:00.000Z",
    );
    let cells = row(&stdout(&state.report(false)), "zeta-1");
    assert_eq!(cells[2], "running");
    assert_eq!(cells[3], "[###] 3/3");
    assert_eq!(cells[8], "~0.00 credits, ~0m");
}

fn runner(state: &State, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_runner"))
        .current_dir(&state.root)
        .args(args)
        .output()
        .unwrap()
}

/// Every command that changes or drives a run, with the flags it needs.
const WRITING: [&[&str]; 9] = [
    &["next"],
    &["run", "--", "true"],
    &[
        "submit", "--step", "a", "--output", "out.json", "--spent", "0",
    ],
    &["supply", "--input", "scope=scope.txt"],
    &["authorize", "--amount", "5"],
    &["settle"],
    &["revalidate"],
    &["pin"],
    &[
        "act", "--by", "x", "--action", "y", "--reason", "z", "--commit", "c",
    ],
];

/// The files in the run's record folder.
fn versions(state: &State, run: &str) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(state.run(run).join("record"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn an_abandoned_run_is_read_and_no_command_changes_it() {
    let state = State::new("abandoned");
    state.record("eta-1", "abandoned", "b", &["a"], &[]);
    let cells = row(&stdout(&state.report(false)), "eta-1");
    assert_eq!(cells[2], "abandoned");
    assert_eq!(cells[8], "none left");
    let out = runner(&state, &["summary", "--state", ".", "--run", "eta-1"]);
    assert!(
        stdout(&out).contains("Terminal state: abandoned."),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(
        runner(&state, &["status", "--state", ".", "--run", "eta-1"])
            .status
            .success()
    );
    for command in WRITING {
        let mut args = vec![command[0], "--state", ".", "--run", "eta-1"];
        args.extend_from_slice(&command[1..]);
        let out = runner(&state, &args);
        let error = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(!out.status.success(), "{command:?} succeeded");
        assert!(error.contains("was abandoned"), "{command:?}: {error}");
        assert_eq!(versions(&state, "eta-1"), ["1.json"], "{command:?}");
    }
}

#[test]
fn an_unknown_kind_is_read_and_a_command_that_writes_refuses_it() {
    let state = State::new("unknown");
    let restore = json!({"restore": {"record": 3, "step": "a", "reason": "by hand"}});
    let unknown = json!({"mystery": {"x": 1}});
    state.record("theta-1", "running", "a", &[], &[restore, unknown]);
    let out = runner(&state, &["summary", "--state", ".", "--run", "theta-1"]);
    let text = stdout(&out);
    assert!(
        text.contains("Restored the run from record version 3, back to step `a`"),
        "{text}"
    );
    assert!(
        text.contains("Recorded a change of kind `mystery` that this runner doesn't describe"),
        "{text}"
    );
    for command in WRITING {
        let mut args = vec![command[0], "--state", ".", "--run", "theta-1"];
        args.extend_from_slice(&command[1..]);
        let out = runner(&state, &args);
        let error = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(!out.status.success(), "{command:?} succeeded");
        assert!(error.contains("`mystery`"), "{command:?}: {error}");
        assert_eq!(versions(&state, "theta-1"), ["1.json"], "{command:?}");
    }
}

#[test]
fn a_malformed_known_kind_is_rejected() {
    let state = State::new("malformed");
    state.record(
        "iota-1",
        "running",
        "a",
        &[],
        &[json!({"input": {"name": 5}})],
    );
    for command in ["status", "summary"] {
        let out = runner(&state, &[command, "--state", ".", "--run", "iota-1"]);
        let error = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(!out.status.success(), "{command} succeeded");
        assert!(error.contains("not valid"), "{command}: {error}");
    }
    let table = stdout(&state.report(false));
    assert!(row(&table, "iota-1")[9].contains("not valid"), "{table}");
}
