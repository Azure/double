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

/// An implemented scenario that names no test has nothing to prove it: the build is refused,
/// and acceptance doesn't count a passed result as backing it.
pub(crate) fn implemented_claim_with_no_tests_is_unproven() {
    let tree = Tree::new("no-tests");
    let mut build = fixture("build-the-fake");
    scenario(&mut build, "rg-delete")["tests"] = json!([]);
    tree.check("build-the-fake", &build)
        .names("build-the-fake: untested: rg-delete");
    tree.check_with(
        "run-acceptance",
        &fixture("run-acceptance"),
        &[("build-the-fake", &build)],
    )
    .names("run-acceptance: implemented-untested: rg-delete");
}

/// A scenario in which the fake issues a token names the library that validates the token's
/// signature, pinned to one released version that discovery recorded, like any released client.
pub(crate) fn token_validator_is_a_pinned_client() {
    let tree = Tree::new("validator");
    let validator = json!({
        "language": "C#",
        "package": "Microsoft.IdentityModel.JsonWebTokens",
        "version": "8.25.0"
    });
    let mut discovery = fixture("discover-behavior");
    let mut recorded = discovery["clients"][0].clone();
    recorded["client"] = validator.clone();
    recorded["repository"] = json!(
        "https://github.com/AzureAD/azure-activedirectory-identitymodel-extensions-for-dotnet"
    );
    discovery["clients"].as_array_mut().unwrap().push(recorded);

    let mut build = fixture("build-the-fake");
    scenario(&mut build, "rg-delete")["validator"] = validator;
    tree.check_with(
        "build-the-fake",
        &build,
        &[("discover-behavior", &discovery)],
    )
    .passes("build-the-fake");

    tree.check("build-the-fake", &build).names(
        "build-the-fake: validator-unpinned: rg-delete: C# Microsoft.IdentityModel.JsonWebTokens \
         8.25.0",
    );

    let mut ranged = build;
    scenario(&mut ranged, "rg-delete")["validator"]["version"] = json!("8.*");
    tree.check_with(
        "build-the-fake",
        &ranged,
        &[("discover-behavior", &discovery)],
    )
    .names("build-the-fake: schema-invalid: ");
}

/// The test validator for tokens the fake issues stays a client from scope to build: scope
/// records it, discovery analyzes it, and the build's `validator` names it. A validator that scope
/// never recorded, and so discovery never analyzed, still fails the build.
pub(crate) fn issued_token_validator_is_handed_from_scope_to_build() {
    let tree = Tree::new("validator-handoff");
    let validator = json!({
        "language": "C#",
        "package": "Microsoft.IdentityModel.JsonWebTokens",
        "version": "8.25.0"
    });
    let mut scope = fixture("select-scope");
    scope["clients"]
        .as_array_mut()
        .unwrap()
        .push(validator.clone());
    tree.check("select-scope", &scope).passes("select-scope");

    let mut discovery = fixture("discover-behavior");
    tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)])
        .names(
            "discover-behavior: client-unanalyzed: Microsoft.IdentityModel.JsonWebTokens 8.25.0",
        );
    let mut recorded = discovery["clients"][0].clone();
    recorded["client"] = validator.clone();
    recorded["repository"] = json!(
        "https://github.com/AzureAD/azure-activedirectory-identitymodel-extensions-for-dotnet"
    );
    discovery["clients"].as_array_mut().unwrap().push(recorded);
    tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)])
        .passes("discover-behavior");

    let mut build = fixture("build-the-fake");
    scenario(&mut build, "rg-delete")["validator"] = validator;
    tree.check_with(
        "build-the-fake",
        &build,
        &[("discover-behavior", &discovery)],
    )
    .passes("build-the-fake");
    tree.check_with(
        "build-the-fake",
        &build,
        &[("discover-behavior", &fixture("discover-behavior"))],
    )
    .names(
        "build-the-fake: validator-unpinned: rg-delete: C# Microsoft.IdentityModel.JsonWebTokens \
         8.25.0",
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

/// Checks `report` as a contract 1 run validates `run-acceptance`: with the output alone, no
/// inputs and no contract.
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

/// A contract 1 run is held to the same proof. Its build names each claim's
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

/// Only a recorded failure under control shows that a claim's tests depend on the product. A
/// skip, an error, or no result at all shows nothing, so each fails the claim.
pub(crate) fn implemented_claim_needs_a_recorded_control_failure() {
    let tree = Tree::new("control-inconclusive");
    tree.check("run-acceptance", &fixture("run-acceptance"))
        .passes("run-acceptance");
    for outcome in ["skipped", "error", "missing"] {
        let mut report = fixture("run-acceptance");
        entry(&mut report["control"]["scenarios"], "rg-delete")["outcome"] = json!(outcome);
        tree.check("run-acceptance", &report).names(&format!(
            "run-acceptance: implemented-inconclusive: rg-delete: {outcome} under the control \
             product, not a recorded failure"
        ));
    }
    let mut absent = fixture("run-acceptance");
    absent["control"]["scenarios"]
        .as_array_mut()
        .unwrap()
        .retain(|entry| entry["id"] != "rg-delete");
    tree.check("run-acceptance", &absent).names(
        "run-acceptance: implemented-inconclusive: rg-delete: no result under the control product",
    );
}

/// `prompts --run-acceptance` asks the check for the product run and the control run, and
/// nothing else.
pub(crate) fn adapter_runs_the_product_and_the_control() {
    let tree = Tree::new("adapter-control");
    let suite = script_acceptance(&tree, 0, &fixture("run-acceptance"));
    let evaluation = fixture("check-and-repair");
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
