//! The control run that shows the required scenarios test the product: a control product that
//! closes every connection must fail them. Also the capability inventory, run against an engine
//! whose default capabilities each test sets.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

mod support;

use support::DEFAULTS;

/// Files a test writes, removed when the test ends, whether it passes or fails.
struct Scratch(Vec<PathBuf>);

impl Drop for Scratch {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

const IMAGE: &str = "mcr.microsoft.com/azurelinux/base/python@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545";

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// The containers a session of the sample suite starts, in start order: the product, the name
/// recorder, each client's version command, the boundary probe, the sample app, the readiness
/// probe, and the runner.
const ROLES: [&str; 8] = [
    "product",
    "recorder",
    "version-app",
    "version-runner",
    "boundary",
    "app",
    "readiness",
    "runner",
];

/// A path in the temporary directory that names this process and test.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn scratch(test: &str, file: &str) -> PathBuf {
    env::temp_dir().join(format!("control-run-{}-{test}-{file}", std::process::id()))
}

/// The sample suite's text, with its pack path made absolute.
fn sample_suite() -> String {
    let text = fs::read_to_string(fixture("pass.toml")).expect("read the sample suite");
    let pack = fixture("pass-pack.json");
    text.replacen(
        "pack = \"pass-pack.json\"",
        &format!("pack = '{}'", pack.display()),
        1,
    )
}

/// A copy of the sample suite whose runner names the test behind `product-answers` and records
/// why that test failed when the product doesn't answer. The sample's other scenarios keep their
/// outcomes: `app-answers` asks the sample app, and `name-resolves-locally` reports an error, not
/// a failure, when its request gets no answer.
fn named_suite(label: &str) -> PathBuf {
    let mut text = sample_suite();
    let from = r#"{"id": "product-answers", "outcome": outcome("http://127.0.0.1:8080/")}"#;
    assert!(
        text.contains(from),
        "the sample runner reports product-answers"
    );
    let to = r#"{"id": "product-answers", **checked("http://127.0.0.1:8080/"), "tests": ["run.py::test_product_answers"]}"#;
    text = text.replacen(from, to, 1);
    let from = "import json, urllib.request\n";
    assert!(text.contains(from), "the sample runner imports urllib");
    let to = r#"import json, urllib.request

def checked(url):
    try:
        with urllib.request.urlopen(url, timeout=10) as response:
            return {"outcome": "passed" if response.status == 200 else "failed"}
    except OSError as error:
        return {"outcome": "failed", "detail": f"{type(error).__name__}: {error}"}
"#;
    text = text.replacen(from, to, 1);
    let path = scratch(label, "named.toml");
    fs::write(&path, text).expect("write the suite");
    path
}

/// A copy of the sample suite whose runner writes its results only when the product answers, so
/// under control it exits without results.
fn silent_suite(label: &str) -> PathBuf {
    let mut text = sample_suite();
    let from = "with open(\"/tmp/results.json\", \"w\") as results:\n";
    assert!(text.contains(from), "the sample runner writes its results");
    let to = format!(
        "if outcome(\"http://127.0.0.1:8080/\") != \"passed\":\n    raise SystemExit(3)\n{from}"
    );
    text = text.replacen(from, &to, 1);
    let path = scratch(label, "silent.toml");
    fs::write(&path, text).expect("write the suite");
    path
}

/// A copy of the named suite in which `product-answers` is the only required scenario, so a
/// control run in which it fails, as it should, adds no reason of its own. The sample's other
/// scenarios are excluded, since `app-answers` never reaches the product and
/// `name-resolves-locally` reports an error, not a failure, without one.
fn product_only_suite(label: &str) -> PathBuf {
    let path = named_suite(label);
    let mut text = fs::read_to_string(&path).expect("read the suite");
    let from = r#"required = ["product-answers", "app-answers", "name-resolves-locally"]"#;
    assert!(text.contains(from), "the sample requires three scenarios");
    text = text.replacen(from, r#"required = ["product-answers"]"#, 1);
    let to = "[excluded]\n\
              app-answers = \"Asks the sample app, not the product.\"\n\
              name-resolves-locally = \"Reports an error, not a failure, without a product.\"\n";
    assert!(
        text.contains("[excluded]\n"),
        "the sample excludes a scenario"
    );
    text = text.replacen("[excluded]\n", to, 1);
    fs::write(&path, text).expect("write the suite");
    path
}

/// The stand-in `podman`, after the lines that set `PATH` and `state`. It records the control
/// run's container name prefix when the check starts the control product and, when `@INJECT@`
/// is `true`, adds `CAP_SYS_PTRACE` to the control product's inspect record.
const PODMAN: &str = r#"if [ "$1" = run ]; then
  prev=
  for arg in "$@"; do
    [ "$prev" = --name ] && name=$arg
    [ "$prev" = /usr/local/bin/acceptance-tools ] && [ "$arg" = control ] && control=1
    prev=$arg
  done
  [ -n "$control" ] && printf '%s\n' "${name%-product}" > "$state/control"
fi
if @INJECT@ && [ "$1 $2" = "container inspect" ] && [ -s "$state/control" ] \
  && [ "$3" = "$(cat "$state/control")-product" ]; then
  record=$(podman "$@") || exit $?
  printf '%s\n' "$record" | sed -e 's/"CapAdd": null/"CapAdd": ["CAP_SYS_PTRACE"]/' \
    -e 's/"CapAdd": \[\]/"CapAdd": ["CAP_SYS_PTRACE"]/'
  exit 0
fi
exec podman "$@"
"#;

/// The stand-in `cargo`, after the lines that set `PATH` and `state`. It runs the real cleanup
/// of the control run and then exits 1.
const CARGO: &str = r#"if [ "$1 $2 $3" = "xtask run cleanup" ] && [ -s "$state/control" ] \
  && [ "double-$4" = "$(cat "$state/control")" ]; then
  cargo "$@" > "$state/cleanup.log" 2>&1 || exit $?
  echo "stand-in cargo failed the control run's cleanup" >&2
  exit 1
fi
exec cargo "$@"
"#;

/// What the stand-ins change about the control session.
#[derive(Clone, Copy)]
enum Fault {
    /// The control product's inspect record lists `CAP_SYS_PTRACE` as added.
    Capability,
    /// The cleanup of the control run removes everything and then exits 1.
    Cleanup,
}

/// Stand-ins for `podman` and `cargo` that the check finds first on its `PATH`. Each passes
/// every call to the real program, found on the test's own `PATH`, except for the one `fault`
/// it adds to the control session. The `podman` stand-in learns which run is the control's when
/// the check starts the control product, the tools program's `control` mode, and records the
/// run's container name prefix in `state`.
struct StandIns {
    bin: PathBuf,
    state: PathBuf,
}

impl StandIns {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn new(test: &str, fault: Fault) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("control-run-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let bin = root.join("bin");
        let state = root.join("state");
        fs::create_dir_all(&bin).expect("create the stand-in folder");
        fs::create_dir_all(&state).expect("create the stand-in state folder");
        let path = env::var("PATH").expect("the test has a PATH");
        let quoted = |text: &str| format!("'{}'", text.replace('\'', r"'\''"));
        let head = format!(
            "#!/bin/sh\nPATH={}; export PATH\nstate={}\n",
            quoted(&path),
            quoted(&state.display().to_string())
        );
        let inject = if matches!(fault, Fault::Capability) {
            "true"
        } else {
            "false"
        };
        let podman = head.clone() + &PODMAN.replace("@INJECT@", inject);
        let cargo = head + CARGO;
        let mut scripts = vec![("podman", podman)];
        if matches!(fault, Fault::Cleanup) {
            scripts.push(("cargo", cargo));
        }
        for (name, script) in scripts {
            let file = bin.join(name);
            fs::write(&file, script).expect("write the stand-in");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&file, fs::Permissions::from_mode(0o755))
                    .expect("make the stand-in executable");
            }
        }
        Self { bin, state }
    }

    /// The `PATH` that puts the stand-ins first.
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn path(&self) -> OsString {
        let mut path = self.bin.clone().into_os_string();
        path.push(":");
        path.push(env::var_os("PATH").expect("the test has a PATH"));
        path
    }

    /// The control run's container name prefix, `double-ID`, which the `podman` stand-in
    /// recorded.
    fn control(&self) -> String {
        fs::read_to_string(self.state.join("control"))
            .expect("the stand-in recorded the control run")
            .trim()
            .to_owned()
    }
}

impl Drop for StandIns {
    fn drop(&mut self) {
        if let Some(root) = self.bin.parent() {
            let _ = fs::remove_dir_all(root);
        }
    }
}

/// The capability names Podman lists for `capabilities`, sorted.
fn listed(capabilities: &[&str]) -> Vec<Value> {
    let mut names: Vec<String> = capabilities.iter().map(|c| format!("CAP_{c}")).collect();
    names.sort();
    names.into_iter().map(Value::from).collect()
}

/// Runs the shipped check on `suite` with the engine defaults in `settings`, and returns its
/// exit code and report.
fn check(suite: &Path, report: &Path, settings: &Path, control: bool) -> (Option<i32>, Value) {
    let extra: &[&str] = if control { &["--control"] } else { &[] };
    run_check(suite, report, settings, extra, None)
}

/// Runs the shipped check on `suite` with `extra` arguments, the engine defaults in `settings`,
/// and `stand_ins` first on its `PATH` when given, and returns its exit code and report.
fn run_check(
    suite: &Path,
    report: &Path,
    settings: &Path,
    extra: &[&str],
    stand_ins: Option<&StandIns>,
) -> (Option<i32>, Value) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_acceptance"));
    command
        .args(["--image", IMAGE, "--suite"])
        .arg(suite)
        .arg("--report")
        .arg(report)
        .args(extra)
        .env("CONTAINERS_CONF_OVERRIDE", settings);
    if let Some(stand_ins) = stand_ins {
        command.env("PATH", stand_ins.path());
    }
    let output = command.output().expect("start the acceptance check");
    let stderr = String::from_utf8_lossy(&output.stderr);
    writeln!(io::stdout().lock(), "{}\n{stderr}", output.status).expect("write the run log");
    let report: Value =
        serde_json::from_slice(&fs::read(report).expect("read the report")).expect("JSON");
    (output.status.code(), report)
}

/// Checks that a session's inventory lists exactly the sample's containers for run `run`, in
/// start order, each with no added capability, not privileged, and holding `effective`.
fn assert_inventory(session: &str, run: &Value, inventory: &Value, effective: &[Value]) {
    let run = run
        .as_str()
        .unwrap_or_else(|| panic!("{session}: no run ID"));
    let entries = inventory
        .as_array()
        .unwrap_or_else(|| panic!("{session}: no inventory in {inventory:#}"));
    let names: Vec<&Value> = entries.iter().map(|entry| &entry["container"]).collect();
    let expected: Vec<Value> = ROLES
        .iter()
        .map(|role| json!(format!("double-{run}-{role}")))
        .collect();
    assert_eq!(
        names,
        expected.iter().collect::<Vec<_>>(),
        "{session}: {inventory:#}"
    );
    for entry in entries {
        assert_eq!(entry["capabilities"], json!([]), "{session}: {entry}");
        assert_eq!(entry["privileged"], json!(false), "{session}: {entry}");
        let mut held = entry["effective"]
            .as_array()
            .cloned()
            .unwrap_or_else(|| panic!("{session}: {entry}"));
        held.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        assert_eq!(held, effective, "{session}: {entry}");
    }
}

fn field<'a>(list: &'a Value, id: &str, name: &str) -> &'a Value {
    &list
        .as_array()
        .expect("a list of scenario results")
        .iter()
        .find(|entry| entry["id"] == id)
        .unwrap_or_else(|| panic!("no result for {id}"))[name]
}

#[test]
fn control_product_needs_a_recorded_failure_for_each_required_scenario() {
    let test = "control";
    let suite = named_suite(test);
    let report = scratch(test, "report.json");
    let _scratch = Scratch(vec![suite.clone(), report.clone()]);
    let (code, report) = check(&suite, &report, &support::defaults(), true);
    assert_eq!(code, Some(1), "{report:#}");

    let tested = report["scenarios"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["id"] == "product-answers")
        .unwrap();
    assert_eq!(tested["tests"], json!(["run.py::test_product_answers"]));

    // Only product-answers records a failure under control. The sample's app-answers asks the
    // sample app, not the product, so it passes, and name-resolves-locally reports an error.
    // Neither shows that its test fails without the product.
    let control = &report["control"]["scenarios"];
    assert_eq!(
        field(control, "app-answers", "outcome"),
        "passed",
        "{report:#}"
    );
    assert_eq!(
        field(control, "name-resolves-locally", "outcome"),
        "error",
        "{report:#}"
    );
    assert_eq!(
        field(control, "product-answers", "outcome"),
        "failed",
        "{report:#}"
    );
    let detail = field(control, "product-answers", "detail")
        .as_str()
        .expect("the control records why product-answers failed");
    assert!(
        detail.to_lowercase().contains("connection"),
        "product-answers failed because the product closed the connection: {report:#}"
    );
    assert!(
        report["control"]["environment"]["boundary"]["findings"].is_array(),
        "the control records its own boundary: {report:#}"
    );

    // Each session lists every container it started. With Podman's default capabilities none
    // adds a capability, holds CAP_NET_ADMIN or CAP_SYS_ADMIN, or runs privileged, so neither
    // session adds a reason, and the only ones left are the control's verdicts on app-answers
    // and name-resolves-locally.
    let defaults = listed(&DEFAULTS);
    assert_inventory("product", &report["run"], &report["inventory"], &defaults);
    assert_inventory(
        "control",
        &report["control"]["run"],
        &report["control"]["inventory"],
        &defaults,
    );
    assert_eq!(
        report["reasons"],
        json!([
            "required scenario app-answers passed against a control product that closes every connection, so its test never reaches the product",
            "required scenario name-resolves-locally had an error against a control product that closes every connection; only a recorded failure shows that its test needs the product",
        ])
    );
}

#[test]
fn control_in_which_no_runner_gave_results_is_rejected() {
    let test = "silent";
    let suite = silent_suite(test);
    let report = scratch(test, "report.json");
    let _scratch = Scratch(vec![suite.clone(), report.clone()]);
    let (code, report) = check(&suite, &report, &support::defaults(), true);
    assert_eq!(code, Some(1), "{report:#}");

    // The product run gave results, so only the control's lack of them is a reason.
    let reasons = report["reasons"].as_array().expect("a list of reasons");
    assert_eq!(reasons.len(), 1, "{report:#}");
    let reason = reasons[0].as_str().unwrap();
    assert!(
        reason.starts_with(
            "no runner gave results against the control product: runner gave no results \
             (exit status 3): "
        ),
        "{report:#}"
    );
    for id in ["product-answers", "app-answers", "name-resolves-locally"] {
        assert_eq!(
            field(&report["control"]["scenarios"], id, "outcome"),
            "missing",
            "{report:#}"
        );
    }
}

#[test]
fn a_held_capability_alone_rejects_the_run() {
    // An engine whose defaults give every container CAP_NET_ADMIN. The check requests nothing,
    // the sample's scenarios all pass, and the inventory's findings are the only reasons. The
    // check's own `podman inspect` reads the same settings, and Podman lists as added only what
    // goes beyond the engine's defaults, so the record adds nothing and the capability shows
    // only in the effective set.
    let test = "held";
    let suite = named_suite(test);
    let report = scratch(test, "report.json");
    let mut capabilities = DEFAULTS.to_vec();
    capabilities.push("NET_ADMIN");
    let settings = support::settings(test, &capabilities);
    let _scratch = Scratch(vec![suite.clone(), report.clone(), settings.clone()]);
    let (code, report) = check(&suite, &report, &settings, false);
    assert_eq!(code, Some(1), "{report:#}");
    assert_eq!(report["accepted"], json!(false), "{report:#}");
    assert_eq!(report["passed"], json!(3), "{report:#}");

    let held = listed(&capabilities);
    assert_inventory("product", &report["run"], &report["inventory"], &held);
    // Each reason names only the denied capability; the inventory keeps the whole set.
    let run = report["run"].as_str().unwrap();
    let expected: Vec<String> = ROLES
        .iter()
        .map(|role| format!("double-{run}-{role} holds capabilities [\"CAP_NET_ADMIN\"]"))
        .collect();
    assert_eq!(report["reasons"], json!(expected), "{report:#}");
}

#[test]
fn a_control_inventory_finding_alone_rejects_the_check() {
    // The product passes its one required scenario and the control fails it, as it should. The
    // stand-in `podman` makes the control product's record list an added capability, so that
    // finding, which only the control session has, is the only reason.
    let test = "control-finding";
    let suite = product_only_suite(test);
    let report = scratch(test, "report.json");
    let _scratch = Scratch(vec![suite.clone(), report.clone()]);
    let stand_ins = StandIns::new(test, Fault::Capability);
    let settings = support::defaults();
    let (code, report) = run_check(&suite, &report, &settings, &["--control"], Some(&stand_ins));
    assert_eq!(code, Some(1), "{report:#}");
    assert_eq!(report["passed"], json!(1), "{report:#}");
    let control = stand_ins.control();
    assert_eq!(
        control,
        format!("double-{}", report["control"]["run"].as_str().unwrap()),
        "{report:#}"
    );
    assert_eq!(
        field(
            &report["control"]["scenarios"],
            "product-answers",
            "outcome"
        ),
        "failed",
        "{report:#}"
    );
    assert_eq!(
        report["reasons"],
        json!([format!(
            "the control session: {control}-product adds capabilities [\"CAP_SYS_PTRACE\"]"
        )]),
        "{report:#}"
    );
}

#[test]
fn a_failed_control_cleanup_alone_rejects_the_check() {
    // The stand-in `cargo` runs the real cleanup of the control run and then exits 1, so the
    // failed cleanup is the only reason, and nothing of the control run is left behind.
    let test = "control-cleanup";
    let suite = product_only_suite(test);
    let report = scratch(test, "report.json");
    let _scratch = Scratch(vec![suite.clone(), report.clone()]);
    let stand_ins = StandIns::new(test, Fault::Cleanup);
    let settings = support::defaults();
    let (code, report) = run_check(&suite, &report, &settings, &["--control"], Some(&stand_ins));
    assert_eq!(code, Some(1), "{report:#}");
    let id = report["control"]["run"].as_str().expect("the control ran");
    assert_eq!(stand_ins.control(), format!("double-{id}"), "{report:#}");
    assert_eq!(
        field(
            &report["control"]["scenarios"],
            "product-answers",
            "outcome"
        ),
        "failed",
        "{report:#}"
    );
    assert_eq!(
        report["reasons"],
        json!([format!(
            "the control session's cleanup failed: \"cargo\" \"xtask\" \"run\" \"cleanup\" \
             \"{id}\" \"--runtime\" \"podman\" exited with exit status: 1: stand-in cargo \
             failed the control run's cleanup"
        )]),
        "{report:#}"
    );
    let label = format!("label=org.azure.double.run={id}");
    let left = Command::new("podman")
        .args(["container", "ls", "-a", "-q", "--filter", &label])
        .output()
        .expect("list the control run's containers");
    assert!(left.status.success());
    assert!(
        left.stdout.is_empty(),
        "the real cleanup removed the control run's containers"
    );
}

#[test]
fn a_held_capability_alone_rejects_a_replay() {
    // An engine whose defaults give every container CAP_NET_ADMIN. The demonstration runs, and
    // the inventory's findings are the only reasons.
    let test = "replay-held";
    let plan = scratch(test, "plan.json");
    fs::write(
        &plan,
        json!({"setup": [], "demonstrations": ["echo replayed"]}).to_string(),
    )
    .expect("write the plan");
    let report = scratch(test, "report.json");
    let mut capabilities = DEFAULTS.to_vec();
    capabilities.push("NET_ADMIN");
    let settings = support::settings(test, &capabilities);
    let _scratch = Scratch(vec![plan.clone(), report.clone(), settings.clone()]);
    let replay = ["--replay", plan.to_str().expect("a UTF-8 path")];
    let (code, report) = run_check(&fixture("pass.toml"), &report, &settings, &replay, None);
    assert_eq!(code, Some(1), "{report:#}");
    assert_eq!(report["replayed"], json!(false), "{report:#}");
    let shown = &report["demonstrations"][0];
    assert_eq!(shown["status"], json!(0), "{report:#}");
    assert_eq!(
        shown["output"].as_str().map(str::trim),
        Some("replayed"),
        "{report:#}"
    );
    let run = report["run"].as_str().expect("the replay has a run ID");
    let roles = ["product", "recorder", "boundary", "demonstrations"];
    let names: Vec<String> = roles.iter().map(|r| format!("double-{run}-{r}")).collect();
    let listed: Vec<&str> = report["inventory"]
        .as_array()
        .expect("the replay lists its containers")
        .iter()
        .filter_map(|entry| entry["container"].as_str())
        .collect();
    assert_eq!(listed, names, "{report:#}");
    let expected: Vec<String> = names
        .iter()
        .map(|name| format!("{name} holds capabilities [\"CAP_NET_ADMIN\"]"))
        .collect();
    assert_eq!(report["reasons"], json!(expected), "{report:#}");
}
