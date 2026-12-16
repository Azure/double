//! The acceptance check, the run-acceptance step, and the step's schema agree on one report.
//!
//! These tests run the real `acceptance` binary. A suite whose pack leaves out a locked
//! scenario stops before any container starts, so they need no container engine.
use crate::support::{Checked, Tree, checked, fixture, repo};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// The client image the run-acceptance fixture names. The trace path never pulls it.
const CLIENT: &str = "sha256:2b7e0c4a9d1f6e3b8a5c0d7f2e9b4a1c6d3f8e0b5a2c7d4f9e1b6a3c8d0f5e27";

/// Every locked required scenario is required by the suite acceptance ran.
pub(crate) fn acceptance_covers_every_locked_scenario() {
    let tree = Tree::new("suite-incomplete");
    let mut omitted = fixture("run-acceptance");
    omitted["scenarios"]
        .as_array_mut()
        .unwrap()
        .retain(|entry| entry["id"] != "rg-delete");
    tree.check("run-acceptance", &omitted)
        .names("run-acceptance: suite-incomplete: rg-delete");

    let mut excluded = fixture("run-acceptance");
    for entry in excluded["scenarios"].as_array_mut().unwrap() {
        if entry["id"] == "rg-delete" {
            *entry = json!({"id": "rg-delete", "outcome": "skipped",
                "excluded": "Left out of this suite."});
        }
    }
    tree.check("run-acceptance", &excluded)
        .names("run-acceptance: suite-incomplete: rg-delete");
}

/// A report from the real acceptance check meets the step's schema, so its only defect is the
/// rejection itself, and it counts every required scenario.
pub(crate) fn real_acceptance_report_meets_the_step_contract() {
    let tree = Tree::new("real-acceptance");
    let binary = format!("acceptance{}", env::consts::EXE_SUFFIX);
    fs::copy(acceptance_binary(), tree.root.join("bin").join(binary)).unwrap();
    let suite = write_suite(&tree, "rg-delete", |_| {});
    let mut evaluation = fixture("check-and-repair");
    evaluation["package"]["suite"] = json!(suite.to_str().unwrap());
    let evaluation_path = tree.write("evaluation", &evaluation);

    let ran = run_in_checkout(&tree, &evaluation_path);
    assert_eq!(ran.code, Some(1), "{}", ran.stderr);
    let report: Value = serde_json::from_str(&ran.stdout)
        .unwrap_or_else(|e| panic!("report is not JSON ({e}):\n{}", ran.stdout));
    assert_eq!(report["product"], evaluation["package"]["image"]);
    assert_eq!(report["required"], json!(5), "{report:#}");
    assert_eq!(report["missing"], json!(5), "{report:#}");
    assert_eq!(
        report["reasons"],
        json!(["required scenario rg-delete has no case in the specification pack"]),
        "{report:#}"
    );

    let validated = tree.check_with(
        "run-acceptance",
        &report,
        &[("check-and-repair", &evaluation)],
    );
    validated.names("run-acceptance: not-accepted: 0 of 5 required scenarios passed");
    let others: Vec<&str> = validated
        .stderr
        .lines()
        .filter(|line| !line.starts_with("run-acceptance: not-accepted:"))
        .collect();
    assert!(others.is_empty(), "unexpected defects: {others:#?}");
}

/// Each traced scenario's source, client release, API version, and expected result match the
/// locked scenario, and every passed scenario is traced.
pub(crate) fn acceptance_trace_matches_the_locked_scenarios() {
    let tree = Tree::new("trace-mismatch");
    let changes = [
        ("expected_result", json!("Status 200.")),
        (
            "source",
            json!({"location": "https://example.com/other", "version": "1"}),
        ),
        (
            "client",
            json!({"name": "azure-mgmt-resource", "version": "23.0.0"}),
        ),
        ("api_version", json!("2021-04-01")),
    ];
    for (field, value) in changes {
        let mut report = fixture("run-acceptance");
        report["trace"]["rg-create-or-update"][field] = value;
        tree.check("run-acceptance", &report).names(&format!(
            "run-acceptance: trace-mismatch: rg-create-or-update: {field} differs from the locked scenario"
        ));
    }

    let mut untraced = fixture("run-acceptance");
    untraced["trace"]
        .as_object_mut()
        .unwrap()
        .remove("rg-delete");
    tree.check("run-acceptance", &untraced)
        .names("run-acceptance: untraced: rg-delete");
}

/// The real acceptance check traces a pack whose expected result differs from the locked
/// scenario, and the step names the difference. The pack leaves out rg-delete, so no container
/// starts.
pub(crate) fn real_acceptance_trace_matches_the_locked_scenarios() {
    let tree = Tree::new("real-trace-mismatch");
    let binary = format!("acceptance{}", env::consts::EXE_SUFFIX);
    fs::copy(acceptance_binary(), tree.root.join("bin").join(binary)).unwrap();
    let suite = write_suite(&tree, "rg-delete", |case| {
        if case["id"] == "rg-create-or-update" {
            case["expected_result"] = json!("Status 200 with an empty body.");
        }
    });
    let mut evaluation = fixture("check-and-repair");
    evaluation["package"]["suite"] = json!(suite.to_str().unwrap());
    let evaluation_path = tree.write("evaluation", &evaluation);

    let ran = run_in_checkout(&tree, &evaluation_path);
    assert_eq!(ran.code, Some(1), "{}", ran.stderr);
    let report: Value = serde_json::from_str(&ran.stdout)
        .unwrap_or_else(|e| panic!("report is not JSON ({e}):\n{}", ran.stdout));
    let checked = tree.check_with(
        "run-acceptance",
        &report,
        &[("check-and-repair", &evaluation)],
    );
    checked.names(
        "run-acceptance: trace-mismatch: rg-create-or-update: expected_result differs from the \
         locked scenario",
    );
    let mismatches = checked
        .stderr
        .lines()
        .filter(|line| line.starts_with("run-acceptance: trace-mismatch:"))
        .count();
    assert_eq!(mismatches, 1, "{}", checked.stderr);
}

/// A runner's unknown outcome, which the acceptance check reports as given and counts as an
/// error, fails the step as a rejection and not as a malformed report.
pub(crate) fn unknown_runner_outcome_is_a_rejection() {
    let tree = Tree::new("unknown-outcome");
    let mut report = fixture("run-acceptance");
    report["passed"] = json!(4);
    report["errors"] = json!(1);
    report["accepted"] = json!(false);
    report["reasons"] = json!(["required scenario rg-delete had an error: unknown outcome flaky"]);
    for entry in report["scenarios"].as_array_mut().unwrap() {
        if entry["id"] == "rg-delete" {
            entry["outcome"] = json!("flaky");
        }
    }
    let checked = tree.check("run-acceptance", &report);
    checked.names("run-acceptance: not-accepted: 4 of 5 required scenarios passed");
    let others: Vec<&str> = checked
        .stderr
        .lines()
        .filter(|line| !line.starts_with("run-acceptance: not-accepted:"))
        .collect();
    assert!(others.is_empty(), "unexpected defects: {others:#?}");
}

/// Builds the acceptance check in the directory that holds this test's own build, where the
/// workspace build has usually left it, and returns the executable.
fn acceptance_binary() -> PathBuf {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let out = Command::new(cargo)
        .args(["build", "--quiet", "--locked", "--offline", "-j", "6"])
        .args(["-p", "factory-acceptance-check", "--bin", "acceptance"])
        .arg("--message-format=json")
        .arg("--manifest-path")
        .arg(repo().join("Cargo.toml"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|message| {
            message["target"]["name"] == "acceptance" && message["executable"].is_string()
        })
        .unwrap()["executable"]
        .as_str()
        .map(PathBuf::from)
        .unwrap()
}

/// Writes the suite and pack the check-and-repair step prepares: the pack copies each locked
/// scenario's case after `edit`, here less `left_out`, and the suite requires every locked
/// required scenario. Returns the suite's path.
fn write_suite(tree: &Tree, left_out: &str, edit: impl Fn(&mut Value)) -> PathBuf {
    let scenarios = fixture("write-and-validate-scenarios");
    let locked: Vec<&Value> = scenarios["scenarios"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["locked"] == json!(true))
        .collect();
    let required: Vec<&str> = locked
        .iter()
        .filter(|entry| entry["required"] == json!(true))
        .map(|entry| entry["case"]["id"].as_str().unwrap())
        .collect();
    let pack: Vec<Value> = locked
        .iter()
        .filter(|entry| entry["case"]["id"] != left_out)
        .map(|entry| {
            let mut case = entry["case"].clone();
            edit(&mut case);
            json!({ "case": case })
        })
        .collect();
    let dir = tree.root.join("suite");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("pack.json"),
        json!({ "scenarios": pack }).to_string(),
    )
    .unwrap();
    let required = serde_json::to_string(&required).unwrap();
    let suite = dir.join("suite.toml");
    fs::write(
        &suite,
        format!(
            "name = \"resource-groups\"\nversion = \"1\"\npack = \"pack.json\"\n\
             tools = \"{CLIENT}\"\nhosts = [\"management.azure.com\"]\nrequired = {required}\n\n\
             [product]\nready = 8443\n\n[[client]]\nname = \"python\"\nimage = \"{CLIENT}\"\n\
             results = \"/tmp/results.json\"\nargs = [\"python3\", \"/acceptance/run.py\"]\n\
             versions = {{ azure-mgmt-resource = \"23.1.1\" }}\n\
             version_command = [\"python3\", \"/acceptance/versions.py\"]\n"
        ),
    )
    .unwrap();
    suite
}

/// Runs `prompts --run-acceptance` from the repository checkout, as the runner does from a
/// service worktree, so the check can run the pack validator.
fn run_in_checkout(tree: &Tree, evaluation: &Path) -> Checked {
    let out = Command::new(env!("CARGO_BIN_EXE_prompts"))
        .args(["--run-acceptance", "--evaluation"])
        .arg(evaluation)
        .current_dir(repo())
        .env("PATH", tree.path())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    checked(&out)
}
