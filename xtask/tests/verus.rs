//! Run the pinned verifier on the production decisions and on deliberate faults.

#[path = "support/verus.rs"]
mod pilot;
#[path = "support/verus_report.rs"]
mod report;

use std::fs;
#[cfg(unix)]
use std::os::unix::fs::symlink;
#[cfg(windows)]
use std::os::windows::fs::symlink_file as symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

use pilot::{PINS, SAMPLE, SAMPLE_TARGET, Scratch};

const DECISION: &str = "azure_double_state::Precondition::check";
const STATE_PROOF: &str = "azure-double-state-proof";
const GRAPH_PAGE: &str = "azure_double::graph::range::page";
const GRAPH_SOURCE: &str = "crates/azure-double/src/graph/range.rs";
const GRAPH_PROOF: &str = "azure-double-graph-proof";
/// The name Verus reports for [`GRAPH_PAGE`], from the proof package's library.
const GRAPH_REPORTED: &str = "azure_double_graph_range::page";
const GUID_PARSE: &str = "azure_double_guid::parse_guid_bytes";
const GUID_FORMAT: &str = "azure_double_guid::format_guid_bytes";
const GUID_SOURCE: &str = "crates/azure-double-guid/src/lib.rs";
const GUID_PROOF: &str = "azure-double-guid-proof";
const SAMPLE_PROOF: &str = "proof-sample-proof";

fn pins(pilot: &Scratch) -> toml::Table {
    pilot.read(PINS).parse().expect("the pins are TOML")
}

fn version(pilot: &Scratch) -> String {
    pins(pilot)["version"]
        .as_str()
        .expect("a pinned version")
        .to_owned()
}

fn verified(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("UTF-8 output");
    let result: Value = serde_json::from_str(stdout.lines().last().expect("the proof summary"))
        .expect("a JSON summary");
    assert!(result["verified"].as_u64().is_some_and(|n| n > 0));
    assert_eq!(result["errors"], 0);
    result
}

/// The verified targets of each root, by proof package.
fn targets(result: &Value) -> Vec<(String, Vec<String>)> {
    let roots = result["roots"].as_array().expect("a result for each root");
    roots
        .iter()
        .map(|root| {
            assert!(root["verified"].as_u64().is_some_and(|n| n > 0), "{root}");
            let functions = root["targets"]
                .as_array()
                .expect("the root's targets")
                .iter()
                .map(|target| {
                    assert_eq!(target["mode"], "exec", "{target}");
                    assert_eq!(target["success"], true, "{target}");
                    target["function"].as_str().expect("a function").to_owned()
                })
                .collect();
            (
                root["package"].as_str().expect("a package").to_owned(),
                functions,
            )
        })
        .collect()
}

/// The repository's own targets, in the order the list names them.
fn listed_targets() -> Vec<(String, Vec<String>)> {
    vec![
        (STATE_PROOF.to_owned(), vec![DECISION.to_owned()]),
        (GRAPH_PROOF.to_owned(), vec![GRAPH_PAGE.to_owned()]),
        (
            GUID_PROOF.to_owned(),
            vec![GUID_PARSE.to_owned(), GUID_FORMAT.to_owned()],
        ),
    ]
}

fn pair_targets() -> Vec<(String, Vec<String>)> {
    let mut targets = listed_targets();
    targets.push((SAMPLE_PROOF.to_owned(), vec![SAMPLE_TARGET.to_owned()]));
    targets
}

#[test]
fn verus_reports_each_listed_production_function() {
    let pilot = Scratch::pilot("verification");
    let result = verified(pilot.command().output().unwrap());
    assert!(result["duration_ms"].as_u64().unwrap() > 0);
    assert_eq!(result["verus"], version(&pilot));
    assert_eq!(targets(&result), listed_targets());
}

/// The test names this binary lists for `filter`, as libtest prints them for `--list`.
fn listed_tests(filter: &[&str]) -> Vec<String> {
    let output = Command::new(std::env::current_exe().expect("this test binary"))
        .args(filter)
        .arg("--list")
        .output()
        .expect("list the tests");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.strip_suffix(": test").map(str::to_owned))
        .collect()
}

/// The CI job runs the successful proof through `cargo xtask verus`, then this binary with the
/// filter the workflow writes after `--`. That filter must leave out exactly the successful proof,
/// so the job neither repeats it nor drops a control.
#[test]
fn the_ci_controls_step_runs_every_test_but_the_successful_proof() {
    let workflow = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../.github/workflows/ci-xtask.yml"
    ))
    .unwrap();
    let start = workflow
        .find("--features verus-tests --test verus --")
        .expect("the CI controls step");
    let mut step = String::new();
    for line in workflow[start..].lines() {
        if let Some(continued) = line.trim_end().strip_suffix('\\') {
            step.push_str(continued);
        } else {
            step.push_str(line);
            break;
        }
    }
    let (_, filter) = step
        .split_once(" -- ")
        .expect("arguments for the test binary");
    let filter: Vec<&str> = filter.split_whitespace().collect();
    let all = listed_tests(&[]);
    let successful = "verus_reports_each_listed_production_function";
    assert!(all.iter().any(|name| name == successful), "{all:?}");
    let expected: Vec<String> = all.into_iter().filter(|name| name != successful).collect();
    assert_eq!(listed_tests(&filter), expected, "filter {filter:?}");
}

#[test]
fn verus_reports_each_target_of_a_pair_and_rejects_a_false_postcondition_in_one() {
    let pair = Scratch::pair("pair");
    let result = verified(pair.command().output().unwrap());
    assert_eq!(targets(&result), pair_targets());
    let roots = result["roots"].as_array().unwrap();
    let total: u64 = roots.iter().map(|r| r["verified"].as_u64().unwrap()).sum();
    assert_eq!(result["verified"], total);

    // The state store root still verifies. The sample root's failure stops the command.
    let stderr = pair.rejects(
        SAMPLE,
        "result == a || result == b,",
        "result == a,",
        "postcondition",
    );
    assert!(stderr.contains(SAMPLE_PROOF), "{stderr}");
    assert!(!stderr.contains(STATE_PROOF), "{stderr}");
}

#[test]
fn verus_rejects_each_fault() {
    let pilot = Scratch::pilot("faults");
    let pins = pins(&pilot);
    for (tool, error) in [("version", "Verus"), ("z3", "Z3"), ("rust", "Rust")] {
        pilot.rejects(PINS, pins[tool].as_str().unwrap(), "0.0.0", error);
    }
    pilot.rejects(
        "crates/azure-double-state/verus/Cargo.lock",
        "azure-double-state-proof",
        "other-package",
        "--locked",
    );
    pilot.rejects(
        pilot::SOURCE,
        "let holds =",
        "vstd::prelude::proof! { vstd::prelude::admit(); }\n        let holds =",
        "no-cheating",
    );
    pilot.rejects(
        pilot::SOURCE,
        "found.0 == version.0",
        "found.0 != version.0",
        "postcondition",
    );
    // A continuation after an exact final page breaks the Graph page contract.
    pilot.rejects(
        GRAPH_SOURCE,
        "if count - start > limit {",
        "if count - start >= limit {",
        "postcondition",
    );
    pilot.rejects(
        GUID_SOURCE,
        "parse_guid_bytes_from(bytes, 0, 0)",
        "parse_guid_bytes_from(bytes, 0, 0).map(|value| value ^ 1)",
        "postcondition",
    );
    pilot.rejects(
        GUID_SOURCE,
        "let shift = 4 * (31 - digit_index);",
        "let shift = 4 * (if digit_index == 0 { 30 } else { 31 - digit_index });",
        "precondition not satisfied",
    );
    pilot.rejects(
        pilot::SOURCE,
        "feature = \"verus\", vstd::prelude::verus_spec",
        "any(), vstd::prelude::verus_spec",
        "one successful result for azure_double_state::Precondition::check in exec mode",
    );
}

/// Builds a stand-in for cargo-verus beside links to the configured solver and driver.
#[expect(
    clippy::disallowed_methods,
    reason = "the test uses the configured Verus installation"
)]
fn worker(report: &str) -> Scratch {
    let tools = Scratch::new("xtask-verus", "worker");
    let solver = PathBuf::from(std::env::var_os("VERUS_Z3_PATH").expect("set VERUS_Z3_PATH"));
    for tool in ["z3", "verus"] {
        symlink(solver.with_file_name(tool), tools.path(tool)).expect("link the Verus tools");
    }
    let build = Command::new("rustc")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/verus_worker.rs"))
        .args(["--edition=2024", "-o"])
        .arg(tools.path("cargo-verus"))
        .env("DOUBLE_TEST_VERUS_REPORT", report)
        .output()
        .expect("run rustc");
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    tools
}

fn rejected(output: &Output, expected: &str) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains(expected), "expected {expected}: {stderr}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout
            .lines()
            .all(|line| serde_json::from_str::<Value>(line).is_err()),
        "{stdout}"
    );
    stderr
}

/// The reduced results that the stand-in prints for the repository's own roots.
fn listed_reports(version: &str) -> Scratch {
    let reports = Scratch::new("xtask-verus", "reports");
    let state = report::root(version);
    fs::write(
        reports.path("crates_azure-double-state_verus_Cargo.toml"),
        format!("{}{state}", report::DEPENDENCY),
    )
    .expect("the state store report");
    fs::write(
        reports.path("crates_azure-double_verus_Cargo.toml"),
        report::with(version, &[GRAPH_REPORTED]).to_string(),
    )
    .expect("the Graph report");
    fs::write(
        reports.path("crates_azure-double-guid_verus_Cargo.toml"),
        report::with(version, &[GUID_PARSE, GUID_FORMAT]).to_string(),
    )
    .expect("the GUID report");
    reports
}

#[test]
fn verus_rejects_an_input_change_during_verification() {
    let pilot = Scratch::pilot("input-change");
    let version = version(&pilot);
    let tools = worker("");
    let reports = listed_reports(&version);

    let mut check = pilot.command();
    check
        .env("VERUS_Z3_PATH", tools.path("z3"))
        .env("DOUBLE_TEST_VERUS_REPORTS", reports.as_ref())
        .env_remove("DOUBLE_TEST_VERUS_EDIT");
    let accepted = verified(check.output().unwrap());
    let state = &report::root(&version)["verification-results"]["verified"];
    let production_targets: usize = listed_targets()
        .iter()
        .map(|(_, functions)| functions.len())
        .sum();
    assert_eq!(
        accepted["verified"],
        state.as_u64().unwrap() + production_targets as u64 - 1
    );

    let source = pilot.path(pilot::SOURCE);
    let before = fs::read(&source).unwrap();
    let output = check
        .env("DOUBLE_TEST_VERUS_EDIT", &source)
        .output()
        .unwrap();
    assert!(
        fs::read(&source).unwrap() != before,
        "the worker did not edit the source"
    );
    rejected(&output, "The proof inputs changed during verification.");
}

/// Each case replaces the sample root's report while the repository's own roots pass.
#[test]
fn verus_requires_one_result_for_each_target_in_its_own_root() {
    let pair = Scratch::pair("roots");
    let version = version(&pair);
    let tools = worker("");
    let reports = listed_reports(&version);
    let check = |state: &[&str], sample: &[&str], edit: Option<&Path>| {
        let state = report::with(&version, state);
        fs::write(
            reports.path("crates_azure-double-state_verus_Cargo.toml"),
            format!("{}{state}", report::DEPENDENCY),
        )
        .unwrap();
        fs::write(
            reports.path("crates_proof-sample_verus_Cargo.toml"),
            report::with(&version, sample).to_string(),
        )
        .unwrap();
        let mut command = pair.command();
        command
            .env("VERUS_Z3_PATH", tools.path("z3"))
            .env("DOUBLE_TEST_VERUS_REPORTS", reports.as_ref())
            .env_remove("DOUBLE_TEST_VERUS_EDIT");
        if let Some(path) = edit {
            command.env("DOUBLE_TEST_VERUS_EDIT", path);
        }
        command.output().unwrap()
    };

    let accepted = verified(check(&[DECISION], &[SAMPLE_TARGET], None));
    assert_eq!(targets(&accepted), pair_targets());
    let total: u64 = pair_targets()
        .iter()
        .map(|(_, functions)| functions.len() as u64)
        .sum();
    assert_eq!(accepted["verified"], total);

    // A missing result, a duplicate, a result in the other root, and another package's result.
    let failure = format!("{SAMPLE_PROOF} (crates/proof-sample/verus/Cargo.toml)");
    for (state, sample) in [
        (&[DECISION][..], &["proof_sample::smaller"][..]),
        (&[DECISION][..], &[SAMPLE_TARGET, SAMPLE_TARGET][..]),
        (
            &[DECISION, SAMPLE_TARGET][..],
            &["proof_sample::smaller"][..],
        ),
        (&[DECISION][..], &[DECISION][..]),
    ] {
        let stderr = rejected(&check(state, sample, None), &failure);
        assert!(stderr.contains(SAMPLE_TARGET), "{stderr}");
        assert!(!stderr.contains(STATE_PROOF), "{stderr}");
    }

    let source = pair.path(SAMPLE);
    let before = fs::read(&source).unwrap();
    let output = check(&[DECISION], &[SAMPLE_TARGET], Some(&source));
    assert!(
        fs::read(&source).unwrap() != before,
        "the worker did not edit the sample"
    );
    rejected(&output, "The proof inputs changed during verification.");
}

/// The sample's source is a module, so the library root that declares it is an input too.
#[test]
fn verus_rejects_a_change_to_the_module_file_that_declares_the_source() {
    let pair = Scratch::pair("module-change");
    let library = pair.read(SAMPLE);
    pair.write("crates/proof-sample/src/copy.rs", &library);
    pair.write(SAMPLE, &format!("{library}\nmod copy;\n"));
    pair.write(
        "crates/proof-sample/verus/Cargo.toml",
        &pair
            .read("crates/proof-sample/verus/Cargo.toml")
            .replace("../src/lib.rs", "../src/copy.rs"),
    );
    pair.write(
        PINS,
        &pair
            .read(PINS)
            .replace("proof-sample/src/lib.rs", "proof-sample/src/copy.rs")
            .replace(SAMPLE_TARGET, "proof_sample::copy::larger"),
    );
    let version = version(&pair);
    let tools = worker("");
    let reports = listed_reports(&version);
    fs::write(
        reports.path("crates_proof-sample_verus_Cargo.toml"),
        report::with(&version, &[SAMPLE_TARGET]).to_string(),
    )
    .unwrap();
    let mut check = pair.command();
    check
        .env("VERUS_Z3_PATH", tools.path("z3"))
        .env("DOUBLE_TEST_VERUS_REPORTS", reports.as_ref())
        .env_remove("DOUBLE_TEST_VERUS_EDIT");
    let accepted = verified(check.output().unwrap());
    assert_eq!(
        targets(&accepted)[3],
        (
            SAMPLE_PROOF.to_owned(),
            vec!["proof_sample::copy::larger".to_owned()]
        )
    );

    let declaring = pair.path(SAMPLE);
    let before = fs::read(&declaring).unwrap();
    let output = check
        .env("DOUBLE_TEST_VERUS_EDIT", &declaring)
        .output()
        .unwrap();
    assert!(
        fs::read(&declaring).unwrap() != before,
        "the worker did not edit the declaring file"
    );
    rejected(&output, "The proof inputs changed during verification.");
}
