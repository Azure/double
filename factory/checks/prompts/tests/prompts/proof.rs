//! An implemented claim is proven by named tests that run through the released client against
//! the built fake: acceptance runs them, and a control product that answers nothing fails them.
use crate::{
    adapter::script_acceptance,
    support::{Tree, WORKFLOW, fixture, scenario},
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

/// A crate-wide command proves nothing about one scenario; each claim names its own tests.
pub(crate) fn implemented_claim_names_its_test() {
    let tree = Tree::new("test-unnamed");
    let mut build = fixture("build-the-fake");
    scenario(&mut build, "rg-delete")["tests"] =
        json!(["cargo test -p azure-double-resource-groups"]);
    tree.check("build-the-fake", &build).names(
        "build-the-fake: test-unnamed: rg-delete: cargo test -p azure-double-resource-groups",
    );
}

/// The entry for `id` in a report's list of scenario results.
fn entry<'a>(list: &'a mut Value, id: &str) -> &'a mut Value {
    list.as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|entry| entry["id"] == id)
        .unwrap()
}

/// A run store as the runner keeps one: each earlier step's accepted output, and the record
/// that cites them. Returns where the runner retains `run-acceptance`'s output.
fn store(tree: &Tree, run: &str) -> PathBuf {
    let dir = tree.root.join("state").join("runs").join(run);
    let mut results = Vec::new();
    for (attempt, step) in [
        "write-and-validate-scenarios",
        "build-the-fake",
        "check-and-repair",
    ]
    .into_iter()
    .enumerate()
    {
        let cited = format!("runs/{run}/steps/{step}/1/output.json");
        let path = tree.root.join("state").join(&cited);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, fixture(step).to_string()).unwrap();
        results.push(json!({
            "step": step, "attempt": attempt + 1, "inputs": {}, "output": cited,
            "validation": [], "passed": true, "next": "", "spent": 0
        }));
    }
    fs::create_dir_all(dir.join("record")).unwrap();
    let record = json!({ "run": run, "results": results });
    fs::write(dir.join("record").join("7.json"), record.to_string()).unwrap();
    let output = dir.join("steps/run-acceptance/1/output.json");
    fs::create_dir_all(output.parent().unwrap()).unwrap();
    output
}

/// Checks `report` as a run pinned to the first workflow validates `run-acceptance`: with the
/// output alone, no inputs and no contract.
fn pinned_acceptance(tree: &Tree, output: &PathBuf, report: &Value) -> crate::support::Checked {
    fs::write(output, report.to_string()).unwrap();
    let args = [
        "--workflow",
        WORKFLOW,
        "--step",
        "run-acceptance",
        "--output",
    ];
    let mut args = args.to_vec();
    args.push(output.to_str().unwrap());
    tree.prompts(&args)
}

/// A run pinned to the first workflow is held to the same proof. Its build names each claim's
/// tests, and its `run-acceptance` validation, which passes only the output, reads the build
/// and the evaluation the run accepted from the run's record.
pub(crate) fn pinned_runs_prove_implemented_claims() {
    let tree = Tree::new("pinned-proof");
    let mut build = fixture("build-the-fake");
    scenario(&mut build, "rg-delete")["tests"] =
        json!(["cargo test -p azure-double-resource-groups"]);
    tree.check_pinned("build-the-fake", &build, &[]).names(
        "build-the-fake: test-unnamed: rg-delete: cargo test -p azure-double-resource-groups",
    );

    let output = store(&tree, "pinned-1");
    pinned_acceptance(&tree, &output, &fixture("run-acceptance")).passes("run-acceptance");
    let mut stub = fixture("run-acceptance");
    entry(&mut stub["control"]["scenarios"], "rg-delete")["outcome"] = json!("passed");
    pinned_acceptance(&tree, &output, &stub)
        .names("run-acceptance: implemented-unreached: rg-delete");
    let mut untested = fixture("run-acceptance");
    entry(&mut untested["scenarios"], "rg-delete")["tests"] = json!([]);
    pinned_acceptance(&tree, &output, &untested)
        .names("run-acceptance: implemented-untested: rg-delete");

    let outside = tree.root.join("files").join("run-acceptance.json");
    pinned_acceptance(&tree, &outside, &fixture("run-acceptance"))
        .names("run-acceptance: proof-inputs-missing: ");
}

/// An accepted report backs each implemented claim with a passed result that ran the claim's
/// named tests, and the control run shows those tests reached the product.
pub(crate) fn implemented_claim_needs_its_tests_run() {
    let tree = Tree::new("implemented-untested");
    let mut untested = fixture("run-acceptance");
    entry(&mut untested["scenarios"], "rg-delete")["tests"] = json!([]);
    tree.check("run-acceptance", &untested)
        .names("run-acceptance: implemented-untested: rg-delete");

    let mut stub = fixture("run-acceptance");
    entry(&mut stub["control"]["scenarios"], "rg-delete")["outcome"] = json!("passed");
    tree.check("run-acceptance", &stub)
        .names("run-acceptance: implemented-unreached: rg-delete");

    let mut uncontrolled = fixture("run-acceptance");
    uncontrolled.as_object_mut().unwrap().remove("control");
    tree.check("run-acceptance", &uncontrolled)
        .names("run-acceptance: control-missing: ");
}

/// `prompts --run-acceptance` asks the check for the product run and the control run, and
/// nothing else. An evaluation kept from an earlier run may still list faulty fake images;
/// the check is given none of them.
pub(crate) fn adapter_runs_the_product_and_the_control() {
    let tree = Tree::new("adapter-control");
    let suite = script_acceptance(&tree, 0, &fixture("run-acceptance"));
    let mut evaluation = fixture("check-and-repair");
    evaluation["faulty_examples"] = json!({
        "constants": {
            "image": "sha256:626d26beb25fa1c024f2f6ec6d0dfb74b3e9fe691e148f2ba1115cd2ce9c0d73",
            "result": "failed",
            "failing": ["rg-create-or-update"]
        }
    });
    let path = tree.write("evaluation", &evaluation);
    let ran = tree.prompts(&["--run-acceptance", "--evaluation", path.to_str().unwrap()]);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let args: Vec<String> =
        serde_json::from_slice(&fs::read(suite.with_extension("toml.args")).unwrap()).unwrap();
    let flags: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|arg| arg.starts_with("--"))
        .collect();
    assert_eq!(
        flags,
        ["--image", "--suite", "--report", "--control"],
        "{args:?}"
    );
    assert_eq!(args.len(), 7, "{args:?}");
}

/// An acceptance report needs no faulty results, and a report an earlier check wrote with
/// them still proves the build's claims.
pub(crate) fn acceptance_reports_no_faulty_results() {
    let tree = Tree::new("no-faulty-results");
    let report = fixture("run-acceptance");
    assert!(report.get("faulty").is_none(), "{report:#}");
    let mut listed = fixture("check-and-repair");
    listed["faulty_examples"] = json!({
        "constants": {
            "image": "sha256:626d26beb25fa1c024f2f6ec6d0dfb74b3e9fe691e148f2ba1115cd2ce9c0d73",
            "result": "failed",
            "failing": ["rg-create-or-update"]
        }
    });
    tree.check_with("run-acceptance", &report, &[("check-and-repair", &listed)])
        .passes("run-acceptance");

    let mut earlier = fixture("run-acceptance");
    earlier["faulty"] = json!({
        "constants": { "run": "faulty-0c2d", "accepted": false, "passed": 2, "required": 5 }
    });
    tree.check("run-acceptance", &earlier)
        .passes("run-acceptance");
}
