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

/// The official-integration cases, by file name.
const OFFICIAL_CASES: [&str; 8] = [
    "azure-gap",
    "both-limitation",
    "limitation",
    "outside-scope",
    "repair",
    "repair-limit",
    "success",
    "unavailable",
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

/// Runs the check from `dir` on `workflow` and the case files in `dir/cases`, with each `--with`
/// path in `with`.
fn check_from(dir: &Path, workflow: &Path, with: &[&str]) -> (Output, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_workflows"))
        .current_dir(dir)
        .arg("--workflow")
        .arg(workflow)
        .args(["--fixtures", "cases", "--runner"])
        .arg(runner())
        .args(with.iter().flat_map(|path| ["--with", *path]))
        .env_remove("FACTORY_RUNNER_MINUTE")
        .output()
        .unwrap();
    let report = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    (out, report)
}

/// The delivery workflow, whose plan step passes only when the working directory holds the plan
/// it names.
fn workflow() -> PathBuf {
    root().join("factory/fixtures/workflows/delivery.yaml")
}

/// The plan the delivery workflow's plan step expects.
fn plan() -> PathBuf {
    delivery().join("workdir/plan.json")
}

/// A new scratch directory named after `name`, whose `cases` holds the delivery files and a
/// `success` case that submits its copy of the plan from `files`. It has no `workdir`, so only
/// `--with` puts the plan where the plan step's check reads it.
fn scratch_cases(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", process::id()));
    let _ = fs::remove_dir_all(&dir);
    copy(&delivery().join("files"), &dir.join("cases/files"));
    fs::copy(plan(), dir.join("cases/files/plan.json")).unwrap();
    let text = fs::read(delivery().join("success.json")).unwrap();
    let mut success: Value = serde_json::from_slice(&text).unwrap();
    let output = "/actions/2/submit/output";
    assert_eq!(success.pointer(output), Some(&json!("workdir/plan.json")));
    *success.pointer_mut(output).unwrap() = json!("files/plan.json");
    fs::write(dir.join("cases/success.json"), success.to_string()).unwrap();
    dir
}

/// Writes into `dir` the delivery workflow with `from` replaced by `to`, beside the schemas it
/// names, and returns its path.
fn scratch_workflow(dir: &Path, from: &str, to: &str) -> PathBuf {
    let text = fs::read_to_string(workflow()).unwrap();
    let edited = text.replace(from, to);
    assert_ne!(edited, text);
    let file = dir.join("delivery.yaml");
    fs::write(&file, edited).unwrap();
    let schemas = root().join("factory/fixtures/workflows/schemas");
    copy(&schemas, &dir.join("schemas"));
    file
}

/// Makes `link` a symbolic link to the file `target`.
fn symlink(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(target, link).unwrap();
}

/// Every `--with` path reaches every case. Two cases each need two files: the plan step reads
/// `plan.json` and the write step reads `change.json`. Without either file both cases fail, and
/// with both `--with` paths both cases pass, so the check can't keep one flag or seed one case.
#[test]
fn with_copies_each_path_into_every_working_directory() {
    let dir = scratch_cases("workflows-with");
    fs::copy(plan(), dir.join("plan.json")).unwrap();
    let change = delivery().join("files/change-plain.json");
    fs::copy(change, dir.join("change.json")).unwrap();
    fs::copy(dir.join("cases/success.json"), dir.join("cases/again.json")).unwrap();
    let workflow = scratch_workflow(
        &dir,
        r#"validation: [git, hash-object, "{output}"]"#,
        r#"validation: [git, diff, --no-index, --quiet, change.json, "{output}"]"#,
    );
    let sets: [&[&str]; 4] = [
        &[],
        &["plan.json"],
        &["change.json"],
        &["plan.json", "change.json"],
    ];
    let runs = sets.map(|with| (with, check_from(&dir, &workflow, with)));
    fs::remove_dir_all(&dir).unwrap();
    for (with, (out, report)) in runs {
        let both = with.len() == 2;
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.success(), both, "{with:?}: {stderr}\n{report:#}");
        for name in ["again", "success"] {
            let passed = &case(&report, name)["passed"];
            assert_eq!(passed, both, "{with:?}: {name}: {report:#}");
        }
    }
}

/// A `--with` directory is copied whole to the same relative path. With the plan step reading
/// `plans/plan.json`, the `success` case fails without `--with plans` and passes with it.
#[test]
fn with_copies_a_directory_whole() {
    let dir = scratch_cases("workflows-with-directory");
    fs::create_dir_all(dir.join("plans")).unwrap();
    fs::copy(plan(), dir.join("plans/plan.json")).unwrap();
    let nested_workflow =
        scratch_workflow(&dir, "--quiet, plan.json,", "--quiet, plans/plan.json,");
    let (without, missing) = check_from(&dir, &nested_workflow, &[]);
    let (with, copied) = check_from(&dir, &nested_workflow, &["plans"]);
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(without.status.code(), Some(1), "{missing:#}");
    assert_eq!(case(&missing, "success")["passed"], false, "{missing:#}");
    let stderr = String::from_utf8_lossy(&with.stderr);
    assert!(with.status.success(), "{stderr}\n{copied:#}");
    assert_eq!(case(&copied, "success")["passed"], true, "{copied:#}");
}

/// A `--with` path that doesn't exist fails each case before it starts, and the failure names
/// the path.
#[test]
fn with_path_that_is_missing_fails_each_case() {
    let dir = scratch_cases("workflows-with-missing");
    let (out, report) = check_from(&dir, &workflow(), &["missing.json"]);
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(out.status.code(), Some(1), "{report:#}");
    assert_eq!(case(&report, "success")["passed"], false, "{report:#}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.starts_with("case `success` failed: cannot copy `")
            && stderr.contains("missing.json`: "),
        "{stderr}"
    );
}

/// A `--with` path that is empty or absolute, or has a `.` or `..` part, is a usage error that
/// names the path and says how to write it. A path below the current directory is accepted, so
/// the check goes on and fails only because the fixtures directory is missing.
#[test]
fn with_paths_stay_below_the_current_directory() {
    let run = |path: &str| {
        Command::new(env!("CARGO_BIN_EXE_workflows"))
            .current_dir(root())
            .args(["--workflow", "w.yaml", "--fixtures", "f", "--with", path])
            .output()
            .unwrap()
    };
    assert_eq!(run("factory").status.code(), Some(1));
    for path in [
        "../factory",
        "/factory",
        "",
        "./factory",
        "factory/../factory",
        "factory/./checks",
        "factory/.",
    ] {
        let out = run(path);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{path}: {stderr}");
        let refusal = format!(
            "--with `{path}`: write the path relative to the current directory and below it, \
             without `.` or `..` parts\nusage: workflows "
        );
        assert!(stderr.starts_with(&refusal), "{path}: {stderr}");
    }
}

/// A `submit` writes each name in `writes` below the run's folder, and a name with an empty, `.`,
/// or `..` part, a backslash, or an absolute one, fails the case before it submits and names the
/// file.
#[test]
fn submit_writes_only_plain_names_below_the_run() {
    let dir = scratch_cases("workflows-writes");
    fs::copy(plan(), dir.join("plan.json")).unwrap();
    let success = dir.join("cases/success.json");
    let case_with = |writes: &[&str]| {
        let mut case: Value = serde_json::from_slice(&fs::read(&success).unwrap()).unwrap();
        case["actions"][2]["submit"]["writes"] = json!(writes);
        fs::write(&success, case.to_string()).unwrap();
        check_from(&dir, &workflow(), &["plan.json"])
    };
    let plain = case_with(&["client-view/list.json"]);
    let refused = [
        "client-view//list.json",
        "client-view/./list.json",
        "client-view\\list.json",
        "./list.json",
        "client-view/",
        "../list.json",
        "/list.json",
        "",
    ]
    .map(|name| (name, case_with(&[name])));
    fs::remove_dir_all(&dir).unwrap();
    let (out, report) = plain;
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}\n{report:#}");
    for (name, (out, report)) in refused {
        assert_eq!(out.status.code(), Some(1), "{name}: {report:#}");
        assert_eq!(
            case(&report, "success")["passed"],
            false,
            "{name}: {report:#}"
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains(&format!(
                "cannot write `{name}`: name it below the run's folder"
            )),
            "{name}: {stderr}"
        );
    }
}

/// The copy stays below the current directory. A `--with` path that is a symbolic link to a
/// file outside it, or a copied directory that holds such a link, fails each case before it
/// starts and names the link, so nothing is read through it. A link that stays below the
/// current directory is copied as the file it points to.
#[test]
fn with_refuses_links_that_leave_the_current_directory() {
    let dir = scratch_cases("workflows-with-links");
    let outside = dir.with_file_name(format!("workflows-with-outside-{}", process::id()));
    let _ = fs::remove_dir_all(&outside);
    fs::create_dir_all(&outside).unwrap();
    fs::copy(plan(), outside.join("plan.json")).unwrap();
    symlink(&outside.join("plan.json"), &dir.join("plan.json"));
    let top = check_from(&dir, &workflow(), &["plan.json"]);

    fs::create_dir_all(dir.join("kept")).unwrap();
    fs::copy(plan(), dir.join("kept/plan.json")).unwrap();
    fs::create_dir_all(dir.join("plans")).unwrap();
    symlink(&dir.join("kept/plan.json"), &dir.join("plans/plan.json"));
    let nested_workflow =
        scratch_workflow(&dir, "--quiet, plan.json,", "--quiet, plans/plan.json,");
    let (inside, kept) = check_from(&dir, &nested_workflow, &["plans"]);
    symlink(&outside.join("plan.json"), &dir.join("plans/secret.json"));
    let nested = check_from(&dir, &nested_workflow, &["plans"]);
    fs::remove_dir_all(&dir).unwrap();
    fs::remove_dir_all(&outside).unwrap();

    let stderr = String::from_utf8_lossy(&inside.stderr);
    assert!(inside.status.success(), "{stderr}\n{kept:#}");
    let links = [
        (top, PathBuf::from("plan.json")),
        (nested, Path::new("plans").join("secret.json")),
    ];
    for ((out, report), link) in links {
        let link = link.display();
        assert_eq!(out.status.code(), Some(1), "{link}: {report:#}");
        assert_eq!(case(&report, "success")["passed"], false, "{report:#}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.starts_with("case `success` failed: cannot copy `")
                && stderr.contains(&format!("{link}` resolves to `"))
                && stderr.contains("`, outside the current directory"),
            "{link}: {stderr}"
        );
    }
}

/// Plays the official-integration workflow from the repository with the real `prompts` check on
/// `PATH`, as its validations and its `run-client-tests` command call it, and the `acceptance`
/// example in place of the acceptance check, so the client tests run without a container engine.
/// `--with` copies the workflow, its schemas, the shared schemas, and its prompts into each
/// case's working directory.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn official_integration_cases_pass() {
    let prompts = build(&["-p", "factory-prompts-check", "--bin", "prompts"]);
    let acceptance = build(&["-p", "factory-workflows-check", "--example", "acceptance"]);
    let stand_in = env::temp_dir().join(format!("workflows-acceptance-{}", process::id()));
    fs::create_dir_all(&stand_in).unwrap();
    fs::copy(
        &acceptance,
        stand_in.join(format!("acceptance{}", env::consts::EXE_SUFFIX)),
    )
    .unwrap();
    let mut path = vec![stand_in.clone(), prompts.parent().unwrap().to_path_buf()];
    path.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
    let out = Command::new(env!("CARGO_BIN_EXE_workflows"))
        .current_dir(root())
        .args([
            "--workflow",
            "factory/workflows/official-integration.yaml",
            "--fixtures",
            "factory/fixtures/workflows/official-integration",
        ])
        .args(["--with", "factory/workflows/official-integration.yaml"])
        .args(["--with", "factory/workflows/schemas"])
        .args(["--with", "factory/schemas/matrix.schema.json"])
        .args(["--with", "factory/schemas/pack.schema.json"])
        .args(["--with", "factory/prompts/official-integration"])
        .arg("--runner")
        .arg(runner())
        .env("PATH", env::join_paths(path).unwrap())
        .env_remove("FACTORY_RUNNER_MINUTE")
        .output()
        .unwrap();
    fs::remove_dir_all(&stand_in).unwrap();
    let report: Value = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}\n{report:#}");
    for name in OFFICIAL_CASES {
        assert_eq!(case(&report, name)["passed"], true, "{report:#}");
    }
    assert_eq!(
        (report["passed"].as_u64(), report["failed"].as_u64()),
        (Some(8), Some(0))
    );

    // Clearing a block reuses each passed step whose inputs didn't change.
    let resumed = json!([
        { "step": "select-package", "attempt": 1, "spent": 1 },
        { "step": "expose-controls", "attempt": 1, "spent": 1 },
        { "step": "run-client-tests", "attempt": 1, "spent": 0 }
    ]);
    assert_eq!(case(&report, "limitation")["reused"], resumed);
    let exhausted = &case(&report, "repair-limit")["reused"];
    assert_eq!(exhausted[0], resumed[0], "{exhausted:#}");
    assert_eq!(exhausted[1]["step"], "expose-controls", "{exhausted:#}");
    assert_eq!(exhausted[1]["attempt"], 3, "{exhausted:#}");
    assert_eq!(exhausted[2]["step"], "run-client-tests", "{exhausted:#}");

    // Client tests that can't run fail their step with no report, and the integration repairs.
    let unavailable = case(&report, "unavailable");
    assert_eq!(
        unavailable["transitions"][2], "run-client-tests -> expose-controls (failed)",
        "{unavailable:#}"
    );

    // A package decision is an input of package selection, so that step runs again.
    let gap = case(&report, "azure-gap");
    assert_eq!(gap["reused"], json!([]), "{gap:#}");
    assert_eq!(
        gap["transitions"][0], "select-package -> blocked",
        "{gap:#}"
    );
}
