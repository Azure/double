//! The workflows check runs every fixture case against a runner and names each case that fails.
#![cfg(test)]

use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command, Output},
};

const CASES: [&str; 9] = [
    "budget-increase",
    "changed-input",
    "completed-side-effect",
    "failure",
    "repair",
    "restart",
    "safe-recovery",
    "success",
    "unknown-outcome",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// Builds one target from this workspace and returns the executable Cargo reports for it.
fn build(target: &[&str]) -> PathBuf {
    let out = Command::new(env!("CARGO"))
        .current_dir(root())
        .args(["build", "--locked", "--message-format=json"])
        .args(target)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|message| message["reason"] == "compiler-artifact")
        .find_map(|message| message["executable"].as_str().map(PathBuf::from))
        .unwrap()
}

fn runner() -> PathBuf {
    build(&["-p", "factory-runner", "--bin", "runner"])
}

/// Runs the check with `runner` on the delivery workflow and the case files in `cases`.
fn check(runner: &Path, cases: &Path) -> (Output, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_workflows"))
        .arg("--workflow")
        .arg(root().join("factory/fixtures/workflows/delivery.yaml"))
        .arg("--fixtures")
        .arg(cases)
        .arg("--runner")
        .arg(runner)
        .env_remove("FACTORY_RUNNER_MINUTE")
        .output()
        .unwrap();
    let report = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    (out, report)
}

fn case<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["cases"]
        .as_array()
        .and_then(|cases| cases.iter().find(|case| case["case"] == name))
        .unwrap_or_else(|| panic!("the report has no case `{name}`: {report}"))
}

fn delivery() -> PathBuf {
    root().join("factory/fixtures/workflows/delivery")
}

/// Copies every file and folder under `from` into `to`.
fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn workflows_check_all_cases() {
    let (out, report) = check(&runner(), &delivery());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}\n{report:#}");
    let names: BTreeSet<&str> = report["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|case| case["case"].as_str())
        .collect();
    assert_eq!(names, BTreeSet::from(CASES));
    for name in CASES {
        let case = case(&report, name);
        assert_eq!(case["passed"], true, "{case:#}");
        assert_ne!(case["transitions"], json!([]), "{case:#}");
    }
    assert_eq!(
        case(&report, "success")["transitions"],
        json!(["plan -> write", "write -> publish", "publish -> complete"])
    );
    let changed = case(&report, "changed-input");
    assert!(
        changed["transitions"]
            .as_array()
            .unwrap()
            .contains(&json!("plan -> write (reused)")),
        "{changed:#}"
    );
    assert_eq!(
        changed["reused"],
        json!([{ "step": "plan", "attempt": 1, "spent": 2 }])
    );
    assert_eq!(
        (report["passed"].as_u64(), report["failed"].as_u64()),
        (Some(9), Some(0))
    );
}

/// Cases whose expectations differ from what the runner does fail by name, and the case that
/// matches still passes.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn workflows_check_names_each_failed_case() {
    let cases = env::temp_dir().join(format!("factory-workflows-cases-{}", process::id()));
    let _ = fs::remove_dir_all(&cases);
    for folder in ["files", "workdir"] {
        copy(&delivery().join(folder), &cases.join(folder));
    }
    let success: Value =
        serde_json::from_slice(&fs::read(delivery().join("success.json")).unwrap()).unwrap();
    let mut write_first = success.clone();
    write_first["actions"][1] = json!({ "next": { "dispatch": { "step": "write" } } });
    let mut no_write = success.clone();
    no_write["transitions"] = json!(["plan -> publish", "publish -> complete"]);
    for (name, case) in [
        ("success", &success),
        ("write-first", &write_first),
        ("no-write", &no_write),
    ] {
        fs::write(cases.join(format!("{name}.json")), case.to_string()).unwrap();
    }
    let (out, report) = check(&runner(), &cases);
    fs::remove_dir_all(&cases).unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}\n{report:#}");
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines.len(), 2, "{stderr}");
    assert_eq!(
        lines[0],
        "case `no-write` failed: the run recorded transitions [\"plan -> write\", \
         \"write -> publish\", \"publish -> complete\"], expected [\"plan -> publish\", \
         \"publish -> complete\"]"
    );
    assert!(
        lines[1].starts_with("case `write-first` failed: action 2 (next): `next` printed ")
            && lines[1].ends_with(", expected {\"dispatch\":{\"step\":\"write\"}}"),
        "{stderr}"
    );
    assert_eq!(case(&report, "success")["passed"], true, "{report:#}");
    assert_eq!(
        (report["passed"].as_u64(), report["failed"].as_u64()),
        (Some(1), Some(2))
    );
}
