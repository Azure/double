//! `prompts --run-client-tests` runs the released clients against the pinned emulator image
//! through the acceptance check and keeps the report in the run's client-view folder, so a
//! client run is what the runner's execution wrote, not what an agent claims.
use crate::{
    adapter::{SUITE, script_acceptance},
    late::{STARTED, retain},
    protocols::linked,
    stand_in::provisioning_log,
    support::{CONTRACT, Checked, Tree, repo},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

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

/// The acceptance report of a run in which a released client reached the product: it has a run
/// ID and a scenario a runner reported, and every scenario passed when `accepted`.
fn report(accepted: bool) -> Value {
    json!({
        "run": "stand-in",
        "scenarios": [{
            "id": "kv-get",
            "outcome": if accepted { "passed" } else { "failed" },
            "runner": { "name": "client", "image": "client:1", "versions": {} }
        }],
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
    run_client_tests(tree, vars)
}

/// Runs the client tests on run `oi`'s package selection and controls, as they are, with the
/// environment variables `vars`.
fn run_client_tests(tree: &Tree, vars: &[(&str, &str)]) -> Checked {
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
    retain(&tree, REPORT, &report(true).to_string(), STARTED);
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
    let mut absolute = controls();
    absolute["suite"] = json!(tree.work().join(SUITE).to_str().unwrap());
    let mut outside = controls();
    outside["suite"] = json!(format!("tests/../../{SUITE}"));
    for (why, package, controls) in [
        ("no digest", &unpinned, &controls()),
        ("not an image", &installer, &controls()),
        ("no suite", &returned("select-package"), &unsuited),
        ("an absolute suite", &returned("select-package"), &absolute),
        ("a suite outside", &returned("select-package"), &outside),
    ] {
        retain(&tree, REPORT, &report(true).to_string(), STARTED);
        let ran = run_in(&tree, package, controls, &[]);
        unavailable(&tree, &ran, why);
        if ["an absolute suite", "a suite outside"].contains(&why) {
            let refusal = "the controls' suite isn't a repository path";
            assert!(ran.stderr.contains(refusal), "{why}: {}", ran.stderr);
        }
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

/// Scripts the acceptance stand-in [`script_acceptance`] installed with `script`.
fn script(tree: &Tree, script: &Value) {
    let suite = tree.work().join(SUITE);
    fs::write(
        suite.with_extension("toml.stand-in.json"),
        script.to_string(),
    )
    .unwrap();
}

/// Acceptance exits 1 before any client ran when a required scenario doesn't trace, a client
/// version differs, or a boundary probe fails. A report without a run ID, or with no scenario a
/// runner reported, or one that isn't JSON, is no client run: the client tests fail with the
/// report's reasons and leave no report, not even an earlier attempt's.
pub(crate) fn acceptance_failures_before_any_client_ran_are_no_run() {
    let tree = Tree::new("client-run-none-ran");
    script_acceptance(&tree, 0, &report(true));
    let untraced = json!({
        "scenarios": [{ "id": "kv-get", "outcome": "missing" }],
        "accepted": false,
        "reasons": ["required scenarios don't trace to the specification pack; no client ran"]
    });
    let unreached = json!({
        "run": "stand-in",
        "scenarios": [{ "id": "kv-get", "outcome": "failed" }],
        "accepted": false,
        "reasons": ["the product isn't listening"]
    });
    for (why, scripted, reason) in [
        (
            "no run ID",
            json!({ "exit": 1, "report": untraced }),
            "no client ran",
        ),
        (
            "no runner",
            json!({ "exit": 1, "report": unreached }),
            "the product isn't listening",
        ),
        (
            "not JSON",
            json!({ "exit": 1, "report": {}, "raw": "not a report" }),
            "the client tests didn't run",
        ),
    ] {
        script(&tree, &scripted);
        retain(&tree, REPORT, &report(true).to_string(), STARTED);
        let ran = run_in(&tree, &returned("select-package"), &controls(), &[]);
        unavailable(&tree, &ran, why);
        assert!(ran.stderr.contains(reason), "{why}: {}", ran.stderr);
    }
}

/// An acceptance check that exits with a status other than 0, 1, or 2, that is stopped, or that
/// exits 0 without writing a report, ran nothing the client tests can show: they fail and leave
/// no report, not even an earlier attempt's.
pub(crate) fn acceptance_that_stops_abnormally_leaves_no_report() {
    let tree = Tree::new("client-run-abnormal");
    script_acceptance(&tree, 0, &report(true));
    for (why, scripted) in [
        ("exit 3", json!({ "exit": 3, "report": report(true) })),
        (
            "aborted",
            json!({ "exit": 0, "report": report(true), "abort": true }),
        ),
        (
            "no report",
            json!({ "exit": 0, "report": report(true), "write": false }),
        ),
    ] {
        script(&tree, &scripted);
        retain(&tree, REPORT, &report(true).to_string(), STARTED);
        let ran = run_in(&tree, &returned("select-package"), &controls(), &[]);
        unavailable(&tree, &ran, why);
    }
}

/// A run whose client-view folder is a link to another run's is refused before anything is
/// removed or written: whether the acceptance check fails or passes, the other run's report
/// stays as it was, and the client tests fail and say why.
pub(crate) fn client_tests_never_reach_another_run_through_a_link() {
    let tree = Tree::new("client-run-linked");
    script_acceptance(&tree, 0, &report(true));
    let state = tree.root.join("state");
    let other = state.join("runs/other/client-view");
    fs::create_dir_all(&other).unwrap();
    let theirs = other.join("client-tests.json");
    let kept = report(false).to_string();
    fs::write(&theirs, &kept).unwrap();
    fs::create_dir_all(state.join("runs/oi")).unwrap();
    if linked(&state.join("runs/oi/client-view"), &other).is_empty() {
        return;
    }
    never_reaches(&tree, &[(theirs.as_path(), kept.as_str())], "is a link");
}

/// A run folder that is itself a link to another run's folder is refused the same way, before
/// anything is removed or written: the other run's report stays as it was.
pub(crate) fn client_tests_never_reach_another_run_through_a_linked_run() {
    let tree = Tree::new("client-run-linked-run");
    script_acceptance(&tree, 0, &report(true));
    let runs = tree.root.join("state/runs");
    let other = runs.join("other");
    fs::create_dir_all(other.join("client-view")).unwrap();
    let theirs = other.join("client-view/client-tests.json");
    let kept = report(false).to_string();
    fs::write(&theirs, &kept).unwrap();
    if linked(&runs.join("oi"), &other).is_empty() {
        return;
    }
    never_reaches(&tree, &[(theirs.as_path(), kept.as_str())], "is a link");
}

/// A package selection whose path leads into another run's folder, through a link among run
/// `oi`'s steps, is refused before anything is removed or written: the client tests never read
/// one run's selection and keep the report in another, and neither run's report changes.
pub(crate) fn client_tests_read_the_selection_only_in_the_run_that_keeps_the_report() {
    let tree = Tree::new("client-run-redirected-package");
    script_acceptance(&tree, 0, &report(true));
    let state = tree.root.join("state");
    let step = "steps/integrate-before-double/select-package";
    let other = state.join("runs/other");
    fs::create_dir_all(other.join(step)).unwrap();
    fs::create_dir_all(other.join("client-view")).unwrap();
    let theirs = other.join("client-view/client-tests.json");
    let their_report = report(false).to_string();
    fs::write(&theirs, &their_report).unwrap();
    let ours = state.join(REPORT);
    let our_report = json!({ "run": "an earlier attempt" }).to_string();
    retain(&tree, REPORT, &our_report, STARTED);
    let link = state.join("runs/oi").join(step);
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    if linked(&link, &other.join(step)).is_empty() {
        return;
    }
    let reports = [
        (theirs.as_path(), their_report.as_str()),
        (ours.as_path(), our_report.as_str()),
    ];
    never_reaches(&tree, &reports, "outside");
}

/// A run that keeps no package selection at the path given still loses an earlier attempt's
/// report: the client tests clear it, then fail because there is no selection to read.
pub(crate) fn client_tests_without_the_selection_clear_the_run_report() {
    let tree = Tree::new("client-run-no-selection");
    script_acceptance(&tree, 0, &report(true));
    retain(&tree, "runs/oi/record/1.json", r#"{"results":[]}"#, STARTED);
    retain(&tree, CONTROLS, &controls().to_string(), STARTED);
    retain(&tree, REPORT, &report(true).to_string(), STARTED);
    let ran = run_client_tests(&tree, &[]);
    unavailable(&tree, &ran, "no package selection in the run");
}

/// A package selection that is a link leading nowhere, here to a missing selection in another
/// run, can't be shown to be inside run `oi`: the client tests refuse it before they remove
/// anything, so the run's earlier report stays as it was.
pub(crate) fn client_tests_refuse_a_selection_link_that_leads_nowhere() {
    let tree = Tree::new("client-run-dangling-package");
    script_acceptance(&tree, 0, &report(true));
    retain(&tree, "runs/oi/record/1.json", r#"{"results":[]}"#, STARTED);
    retain(&tree, CONTROLS, &controls().to_string(), STARTED);
    let earlier = report(true).to_string();
    retain(&tree, REPORT, &earlier, STARTED);
    let state = tree.root.join("state");
    let elsewhere = state.join("runs/other/steps/integrate-before-double/select-package");
    fs::create_dir_all(&elsewhere).unwrap();
    let link = state.join(PACKAGE);
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    if linked(&link, &elsewhere.join("1")).is_empty() {
        return;
    }
    let ran = run_client_tests(&tree, &[]);
    let now = fs::read_to_string(state.join(REPORT))
        .unwrap_or_else(|error| panic!("the run's earlier report is gone: {error}"));
    assert_eq!(now, earlier, "the run's earlier report changed");
    assert_eq!(ran.code, Some(2), "{}", ran.stderr);
    assert!(ran.stdout.is_empty(), "{}", ran.stdout);
    assert!(
        ran.stderr.contains("a link that leads nowhere"),
        "{}",
        ran.stderr
    );
}

/// The build image's provisioning log, which the acceptance check keeps beside its report and
/// names on standard error before it provisions, stays where the check put it after the client
/// tests return: the path standard error names still opens, with what the check wrote, and is
/// the one the printed and the kept report name in `provision_log`. When provisioning fails
/// before any report, that path still opens too.
pub(crate) fn client_tests_keep_the_provisioning_log() {
    let tree = Tree::new("client-run-provision-log");
    script_acceptance(&tree, 0, &report(true));
    let suite = tree.work().join(SUITE);
    let written = "$ provision.sh system\nreached the configured repository\n";
    fs::write(suite.with_extension("toml.provision-log"), written).unwrap();
    let temp = tree.root.join("temp");
    fs::create_dir_all(&temp).unwrap();
    let temp_text = temp.to_str().unwrap();
    let vars = [
        ("TMPDIR", temp_text),
        ("TMP", temp_text),
        ("TEMP", temp_text),
    ];
    let ran = run_in(&tree, &returned("select-package"), &controls(), &vars);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let log = provisioning_log(&ran.stderr);
    let now = fs::read_to_string(log).unwrap_or_else(|error| panic!("{log} is gone: {error}"));
    assert_eq!(now, written);
    let printed: Value = serde_json::from_str(&ran.stdout).unwrap();
    let kept = fs::read_to_string(tree.root.join("state").join(REPORT)).unwrap();
    let kept: Value = serde_json::from_str(&kept).unwrap();
    assert_eq!(printed["provision_log"], json!(log));
    assert_eq!(kept["provision_log"], json!(log));

    fs::write(suite.with_extension("toml.provision-fails"), "").unwrap();
    let ran = run_in(&tree, &returned("select-package"), &controls(), &vars);
    assert_eq!(ran.code, Some(2), "{}", ran.stderr);
    let log = provisioning_log(&ran.stderr);
    let now = fs::read_to_string(log)
        .unwrap_or_else(|error| panic!("after a failed provisioning, {log} is gone: {error}"));
    assert_eq!(now, written);
}

/// Runs the client tests in run `oi` with an acceptance check that fails and with one that
/// passes, and asserts each is refused with a message that `says` why and leaves every report in
/// `reports` as it was.
fn never_reaches(tree: &Tree, reports: &[(&Path, &str)], says: &str) {
    for (why, exit) in [("a failed acceptance run", 3), ("a client run", 0)] {
        script(tree, &json!({ "exit": exit, "report": report(true) }));
        let ran = run_in(tree, &returned("select-package"), &controls(), &[]);
        assert_eq!(ran.code, Some(2), "{why}: {}", ran.stderr);
        assert!(ran.stdout.is_empty(), "{why}: {}", ran.stdout);
        assert!(ran.stderr.contains(says), "{why}: {}", ran.stderr);
        for (path, kept) in reports {
            let now = fs::read_to_string(path)
                .unwrap_or_else(|error| panic!("{why}: {} is gone: {error}", path.display()));
            assert_eq!(&now, kept, "{why}: {} changed", path.display());
        }
    }
}

/// The client tests hand the acceptance check a report path in a folder they create for that
/// invocation inside the temporary directory, and remove the folder afterward. A report an
/// interrupted earlier run left in the temporary directory is never read: when the check exits
/// without writing a report, the client tests fail and keep nothing.
pub(crate) fn client_tests_read_only_their_own_scratch_report() {
    let tree = Tree::new("client-run-scratch");
    script_acceptance(&tree, 0, &report(true));
    let temp = tree.root.join("temp");
    fs::create_dir_all(&temp).unwrap();
    let temp_text = temp.to_str().unwrap();
    let vars = [
        ("TMPDIR", temp_text),
        ("TMP", temp_text),
        ("TEMP", temp_text),
    ];
    let recorded = tree.work().join(SUITE).with_extension("toml.report-path");

    let ran = run_in(&tree, &returned("select-package"), &controls(), &vars);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let given = PathBuf::from(fs::read_to_string(&recorded).unwrap().trim());
    let folder = given.parent().unwrap().to_path_buf();
    assert_ne!(
        folder,
        temp,
        "the report path {} is shared",
        given.display()
    );
    assert!(
        folder.starts_with(&temp),
        "{} isn't in {}",
        given.display(),
        temp.display()
    );
    assert!(
        !folder.exists(),
        "the scratch folder {} was left",
        folder.display()
    );

    let stale = report(true).to_string();
    fs::create_dir_all(&folder).unwrap();
    fs::write(&given, &stale).unwrap();
    let name = given.file_name().unwrap().to_str().unwrap();
    fs::write(temp.join(name), &stale).unwrap();
    script(
        &tree,
        &json!({ "exit": 0, "report": report(true), "write": false }),
    );
    retain(&tree, REPORT, &stale, STARTED);
    let ran = run_in(&tree, &returned("select-package"), &controls(), &vars);
    unavailable(&tree, &ran, "a stale scratch report and none written");
    let again = PathBuf::from(fs::read_to_string(&recorded).unwrap().trim());
    assert_ne!(
        again.parent(),
        Some(folder.as_path()),
        "the stale folder was reused"
    );
}

/// The image is named by the package selection's digest, whatever the location gives after its
/// name: a registry port stays, a tag goes, and a digest in the location gives way to
/// `package.digest`, the pin select-package records.
pub(crate) fn client_tests_name_the_image_by_the_package_digest() {
    let tree = Tree::new("client-run-names");
    script_acceptance(&tree, 0, &report(true));
    let digest = returned("select-package")["package"]["digest"]
        .as_str()
        .unwrap()
        .to_owned();
    let other = format!("sha256:{}", "f".repeat(64));
    for (location, expected) in [
        (
            "localhost:5000/team/emulator:1.0".to_owned(),
            "localhost:5000/team/emulator",
        ),
        (
            "localhost:5000/team/emulator".to_owned(),
            "localhost:5000/team/emulator",
        ),
        (
            format!("mcr.microsoft.com/x/y:1.0@{other}"),
            "mcr.microsoft.com/x/y",
        ),
        (
            format!("mcr.microsoft.com/x/y@{other}"),
            "mcr.microsoft.com/x/y",
        ),
    ] {
        let mut package = returned("select-package");
        package["package"]["location"] = json!(location);
        let ran = run_in(&tree, &package, &controls(), &[]);
        assert_eq!(ran.code, Some(0), "{location}: {}", ran.stderr);
        let image = format!("{expected}@{digest}");
        let args = acceptance_args(&tree);
        assert!(gives(&args, "--image", &image), "{location}: {args:?}");
    }
}
