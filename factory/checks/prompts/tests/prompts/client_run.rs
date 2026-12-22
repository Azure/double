//! `prompts --run-client-tests` runs the released clients against the pinned emulator image
//! through the acceptance check and keeps the report in the run's client-view folder, so a
//! client run is what the runner's execution wrote, not what an agent claims.
use crate::{
    adapter::{SUITE, script_acceptance},
    late::{STARTED, retain},
    support::{CONTRACT, Checked, Tree, repo},
};
use serde_json::{Value, json};
use std::fs;

/// Where run `oi` keeps the package selection and the controls the client tests read.
const PACKAGE: &str = "runs/oi/steps/integrate-before-double/select-package/1";
const CONTROLS: &str = "runs/oi/steps/integrate-before-double/expose-controls/1";

/// Where the client tests keep their report.
const REPORT: &str = "runs/oi/client-view/client-tests.json";

/// The emulator image the package fixture pins, by digest.
const PINNED: &str = "mcr.microsoft.com/azure-app-configuration/app-configuration-emulator@\
                      sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// A passing official-integration output fixture.
fn returned(step: &str) -> Value {
    let file = repo().join(format!(
        "factory/fixtures/prompts/official-integration/returned/{step}.json"
    ));
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}

/// The controls fixture naming the suite the integration's client tests run.
fn controls() -> Value {
    let mut controls = returned("expose-controls");
    controls["suite"] = json!(SUITE);
    controls
}

/// The acceptance report of a run where every client scenario passed.
fn report(accepted: bool) -> Value {
    json!({
        "run": "stand-in",
        "scenarios": [{ "id": "kv-get", "outcome": if accepted { "passed" } else { "failed" } }],
        "accepted": accepted,
        "reasons": if accepted { json!([]) } else { json!(["required scenario kv-get failed"]) }
    })
}

/// Keeps `package` and `controls` as run `oi`'s accepted outputs, then runs the client tests on
/// them with the environment variables `vars`.
fn run_in(tree: &Tree, package: &Value, controls: &Value, vars: &[(&str, &str)]) -> Checked {
    retain(tree, "runs/oi/record/1.json", r#"{"results":[]}"#, STARTED);
    retain(tree, PACKAGE, &package.to_string(), STARTED);
    retain(tree, CONTROLS, &controls.to_string(), STARTED);
    let state = tree.root.join("state");
    let (package, controls) = (state.join(PACKAGE), state.join(CONTROLS));
    tree.prompts_env(
        &[
            "--run-client-tests",
            "--input",
            "select-package",
            package.to_str().unwrap(),
            "--input",
            "expose-controls",
            controls.to_str().unwrap(),
            "--contract",
            CONTRACT,
        ],
        vars,
    )
}

/// The arguments the acceptance stand-in was started with.
fn acceptance_args(tree: &Tree) -> Vec<String> {
    let args = tree.work().join(SUITE).with_extension("toml.args");
    serde_json::from_slice(&fs::read(args).unwrap()).unwrap()
}

/// Whether `args` give `flag` followed by `value`.
fn gives(args: &[String], flag: &str, value: &str) -> bool {
    args.windows(2)
        .any(|pair| pair[0] == flag && pair[1] == value)
}

/// The client tests run the suite on the image pinned by digest, offline in the build image with
/// the control run, and keep the report the acceptance check wrote under the run's client-view
/// folder, where a scenario cites it.
pub(crate) fn client_tests_keep_their_report_in_the_run() {
    let tree = Tree::new("client-run-pass");
    script_acceptance(&tree, 0, &report(true));
    let ran = run_in(&tree, &returned("select-package"), &controls(), &[]);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let printed: Value = serde_json::from_str(&ran.stdout).unwrap();
    assert_eq!(printed["product"], json!(PINNED));
    assert_eq!(printed["scenarios"], report(true)["scenarios"]);
    let kept = fs::read_to_string(tree.root.join("state").join(REPORT)).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&kept).unwrap(), printed);
    let args = acceptance_args(&tree);
    assert!(gives(&args, "--image", PINNED), "{args:?}");
    assert!(gives(&args, "--suite", SUITE), "{args:?}");
    for flag in ["--control", "--build-image"] {
        assert!(args.iter().any(|arg| arg == flag), "{flag} in {args:?}");
    }
}

/// A client run whose scenarios fail still ran: the step passes with the report, and a later
/// step classifies each failure.
pub(crate) fn failed_client_scenarios_are_still_a_run() {
    let tree = Tree::new("client-run-fail");
    script_acceptance(&tree, 1, &report(false));
    let ran = run_in(&tree, &returned("select-package"), &controls(), &[]);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let printed: Value = serde_json::from_str(&ran.stdout).unwrap();
    assert_eq!(printed["accepted"], json!(false));
    assert!(tree.root.join("state").join(REPORT).is_file());
}

/// Asserts the client tests failed because they couldn't run: no output, no report left in the
/// run, and a message that says so.
fn unavailable(tree: &Tree, ran: &Checked, why: &str) {
    assert_eq!(ran.code, Some(2), "{why}: {}", ran.stderr);
    assert!(ran.stdout.is_empty(), "{why}: {}", ran.stdout);
    assert!(
        ran.stderr.contains("the client tests didn't run"),
        "{why}: {}",
        ran.stderr
    );
    assert!(
        !tree.root.join("state").join(REPORT).exists(),
        "{why}: a report was left in the run"
    );
}

/// With no container engine or no local image, the acceptance check can't run and exits 2; the
/// client tests then fail and leave no report, not even an earlier attempt's.
pub(crate) fn client_tests_without_an_engine_fail() {
    let tree = Tree::new("client-run-no-engine");
    script_acceptance(&tree, 2, &report(true));
    retain(&tree, REPORT, &report(true).to_string(), STARTED);
    let ran = run_in(&tree, &returned("select-package"), &controls(), &[]);
    unavailable(&tree, &ran, "acceptance exits 2");
}

/// With no acceptance check on `PATH`, the client tests fail rather than pass.
pub(crate) fn client_tests_without_the_check_fail() {
    let tree = Tree::new("client-run-no-check");
    script_acceptance(&tree, 0, &report(true));
    let path = tree.root.join("empty");
    fs::create_dir_all(&path).unwrap();
    let ran = run_in(
        &tree,
        &returned("select-package"),
        &controls(),
        &[("PATH", path.to_str().unwrap())],
    );
    unavailable(&tree, &ran, "no acceptance on PATH");
}

/// The client tests run only a container image pinned by digest, with the suite the controls
/// name, for a package a run retains.
pub(crate) fn client_tests_need_a_pinned_image_and_a_suite() {
    let tree = Tree::new("client-run-inputs");
    script_acceptance(&tree, 0, &report(true));
    let mut unpinned = returned("select-package");
    unpinned["package"]
        .as_object_mut()
        .unwrap()
        .remove("digest");
    let mut installer = returned("select-package");
    installer["package"]["location"] = json!("app-configuration-emulator");
    let mut unsuited = controls();
    unsuited.as_object_mut().unwrap().remove("suite");
    for (why, package, controls) in [
        ("no digest", &unpinned, &controls()),
        ("not an image", &installer, &controls()),
        ("no suite", &returned("select-package"), &unsuited),
    ] {
        let ran = run_in(&tree, package, controls, &[]);
        unavailable(&tree, &ran, why);
    }

    let package = tree.write("package", &returned("select-package"));
    let controls = tree.write("controls", &controls());
    let ran = tree.prompts(&[
        "--run-client-tests",
        "--input",
        "select-package",
        package.to_str().unwrap(),
        "--input",
        "expose-controls",
        controls.to_str().unwrap(),
        "--contract",
        CONTRACT,
    ]);
    assert_eq!(ran.code, Some(2), "{}", ran.stderr);
    assert!(ran.stdout.is_empty(), "{}", ran.stdout);
    assert!(
        ran.stderr.contains("the client tests didn't run"),
        "outside a run: {}",
        ran.stderr
    );
}
