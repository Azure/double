//! The official-integration workflow's step checks, through the shipped `prompts` binary, on the
//! Azure App Configuration emulator 1.2.0 serving the key-value API to azure-appconfiguration
//! 1.7.1.
use crate::{
    support::{Checked, Tree, checked, repo},
    walk::build_runner,
};
use serde_json::{Value, json};
use std::{
    fs,
    process::{Command, Stdio},
};

/// The workflow file, relative to the copy's root.
const WORKFLOW: &str = "factory/workflows/official-integration.yaml";

/// The coverage matrix schema the returned result's matrix follows.
const MATRIX: &str = "factory/schemas/matrix.schema.json";

/// A private copy with the official-integration workflow and the matrix schema beside the
/// service build.
fn tree(test: &str) -> Tree {
    let tree = Tree::new(test);
    for file in [WORKFLOW, MATRIX] {
        fs::copy(repo().join(file), tree.work().join(file)).unwrap();
    }
    tree
}

/// A step's passing fixture output, a workflow input, or with `files/` a file of the workflow
/// cases.
fn fixture(name: &str) -> Value {
    let base = repo().join("factory/fixtures");
    let file = match name {
        "select-scope" => base.join("prompts/official-integration/inputs/select-scope.json"),
        "package-decisions" | "test-decisions" => {
            base.join("prompts/official-integration/inputs/decisions.json")
        }
        _ => match name.strip_prefix("files/") {
            Some(file) => base.join(format!("workflows/official-integration/files/{file}.json")),
            None => base.join(format!("prompts/official-integration/returned/{name}.json")),
        },
    };
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}

/// The inputs each step's validation passes, in the workflow's order.
fn inputs_of(step: &str) -> &'static [&'static str] {
    match step {
        "select-package" => &["select-scope", "package-decisions"],
        "expose-controls" => &["select-package"],
        _ => &[],
    }
}

/// Checks `output` as `step`'s output, with `inputs` replacing the step's fixture inputs.
fn check(tree: &Tree, step: &str, output: &Value, inputs: &[(&str, &Value)]) -> Checked {
    let output = tree.write(step, output).display().to_string();
    let mut args: Vec<String> = ["--workflow", WORKFLOW, "--step", step, "--output", &output]
        .into_iter()
        .map(str::to_owned)
        .collect();
    args.extend(["--contract".to_owned(), "5".to_owned()]);
    for name in inputs_of(step) {
        let value = inputs
            .iter()
            .find(|(given, _)| given == name)
            .map_or_else(|| fixture(name), |(_, value)| (*value).clone());
        let path = tree.write(&format!("input-{name}"), &value);
        args.extend(["--input".to_owned(), (*name).to_owned()]);
        args.push(path.display().to_string());
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    tree.prompts(&args)
}

/// The block a decision clears, for `items` held until `input` decides them.
fn block(items: &[&str], input: &str) -> Value {
    json!({
        "cause": "An item needs a decision.",
        "items": items,
        "input": input,
        "clears": format!("A decision for each item in {input}."),
    })
}

/// The runner validates the workflow: every input resolves, every branch reads a boolean, and
/// every path ends at complete or blocked.
pub(crate) fn official_integration_workflow_is_valid() {
    let tree = tree("official-valid");
    let out = Command::new(build_runner())
        .args(["validate", "--workflow", WORKFLOW])
        .env("PATH", tree.path())
        .env_remove("FACTORY_RUNNER_MINUTE")
        .current_dir(tree.work())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let out = checked(&out);
    assert_eq!(out.code, Some(0), "{}{}", out.stdout, out.stderr);
    assert_eq!(
        out.stdout,
        "workflow `official-integration` is valid: 4 steps\n"
    );
}

/// The service build's call step checks what the workflow returns: the result that passes
/// return-result's check also passes the call step's check.
pub(crate) fn call_step_takes_the_returned_result() {
    let tree = tree("official-call");
    let result = fixture("return-result");
    check(&tree, "return-result", &result, &[]).passes("return-result");
    tree.check_with("official-integration", &result, &[])
        .passes("official-integration");
}

/// Each package and controls fixture passes its checks with its inputs: the step fixtures, and
/// the control-plane scope held for a decision and then decided.
pub(crate) fn package_fixtures_pass() {
    let tree = tree("official-package-fixtures");
    for step in ["select-package", "expose-controls"] {
        check(&tree, step, &fixture(step), &[]).passes(step);
    }
    let scope = fixture("files/select-scope-control-plane");
    let held = fixture("files/select-package-control-plane");
    let package = fixture("files/select-package-control-plane-decided");
    let leave = fixture("files/decisions-control-plane");
    let step = "select-package";
    check(&tree, step, &held, &[("select-scope", &scope)]).passes(step);
    check(
        &tree,
        step,
        &package,
        &[("select-scope", &scope), ("package-decisions", &leave)],
    )
    .passes(step);
}

/// The schema holds a gap to a block, a block to a gap, the digest to its form, and each
/// decision to its kind.
pub(crate) fn package_outputs_follow_their_schemas() {
    let tree = tree("official-package-schemas");
    let step = "select-package";
    let mut unblocked = fixture(step);
    unblocked["gap"] = json!(true);
    check(&tree, step, &unblocked, &[]).names("select-package: evidence-missing: ");
    let mut stray = fixture(step);
    stray["block"] = block(&["MIT License"], "package-decisions");
    check(&tree, step, &stray, &[]).names("select-package: schema-invalid: ");
    let mut tagged = fixture(step);
    tagged["package"]["digest"] = json!("1.2.0");
    check(&tree, step, &tagged, &[]).names("select-package: schema-invalid: /package/digest");
    let rebuilt = json!({ "decisions": [{
        "item": "GetKeyValues",
        "decision": "build-replacement",
        "reason": "The emulator lacks the operation."
    }] });
    let decided = [("package-decisions", &rebuilt)];
    check(&tree, step, &fixture(step), &decided)
        .names("select-package: input-invalid: package-decisions");
}

/// Package selection pins the scope's official implementation, accounts for every scope
/// operation, and holds the run for exactly the items no decision settles. A block names the
/// decisions input only when a decision can settle every item it lists; a package that can't run
/// offline is one no decision settles, so that block names no input.
pub(crate) fn package_selection_holds_undecided_items() {
    let tree = tree("official-package");
    let step = "select-package";
    let mut other = fixture(step);
    other["package"]["version"] = json!("1.1.0");
    check(&tree, step, &other, &[]).names("select-package: package-mismatch: package.version");
    let mut dropped = fixture(step);
    dropped["operations"].as_array_mut().unwrap().pop();
    check(&tree, step, &dropped, &[])
        .names("select-package: operation-unaccounted: DeleteKeyValue");
    let mut terms = fixture(step);
    terms["terms"]["requires_acceptance"] = json!(true);
    check(&tree, step, &terms, &[]).names("select-package: gap-unreported: ");
    terms["gap"] = json!(true);
    terms["block"] = block(&["MIT License"], "package-decisions");
    check(&tree, step, &terms, &[]).passes(step);
    let accepted = json!({ "decisions": [{
        "item": "MIT License",
        "decision": "accept-terms",
        "reason": "The license allows redistribution in tests."
    }] });
    check(&tree, step, &terms, &[("package-decisions", &accepted)])
        .names("select-package: gap-unfounded: ");
    terms["block"]["input"] = json!("test-decisions");
    check(&tree, step, &terms, &[]).names("select-package: block-input: ");
    terms["block"].as_object_mut().unwrap().remove("input");
    check(&tree, step, &terms, &[]).names("select-package: block-input: ");

    let mut offline = fixture(step);
    offline["offline"]["runs"] = json!(false);
    offline["gap"] = json!(true);
    offline["block"] = json!({
        "cause": "The emulator image pulls its configuration from the network at startup.",
        "items": ["offline"],
        "clears": "An official implementation that runs offline, or the double outcome."
    });
    check(&tree, step, &offline, &[]).passes(step);
    offline["block"]["items"] = json!(["offline", "GetKeyValues"]);
    check(&tree, step, &offline, &[]).names("select-package: block-mismatch: ");
    offline["block"]["items"] = json!(["offline"]);
    offline["block"]["input"] = json!("package-decisions");
    check(&tree, step, &offline, &[]).names("select-package: block-input: ");
    let mut mixed = offline.clone();
    mixed["terms"]["requires_acceptance"] = json!(true);
    mixed["block"]["items"] = json!(["MIT License", "offline"]);
    check(&tree, step, &mixed, &[]).names("select-package: block-input: ");
}

/// The command group calls only controls select-package documented, accounts for each one,
/// and turns telemetry off with the documented switch.
pub(crate) fn controls_come_from_the_package() {
    let tree = tree("official-controls");
    let step = "expose-controls";
    let mut invented = fixture(step);
    invented["commands"][0]["control"] = json!("GET http://localhost:8483/metrics");
    check(&tree, step, &invented, &[])
        .names("expose-controls: control-undocumented: GET http://localhost:8483/metrics");
    let mut forgotten = fixture(step);
    forgotten["omitted"].as_array_mut().unwrap().pop();
    check(&tree, step, &forgotten, &[]).names("expose-controls: control-unaccounted: ");
    let mut twice = fixture(step);
    let copy = twice["commands"][0].clone();
    twice["commands"].as_array_mut().unwrap().push(copy);
    check(&tree, step, &twice, &[]).names("expose-controls: command-duplicate: status");
    let mut moved = fixture(step);
    moved["digest"] = json!(format!("sha256:{}", "e".repeat(64)));
    check(&tree, step, &moved, &[]).names("expose-controls: digest-mismatch: ");
    let mut package = fixture("select-package");
    package["telemetry"]["switch"] = json!("-e Telemetry:Enabled=false");
    check(&tree, step, &fixture(step), &[("select-package", &package)])
        .names("expose-controls: telemetry-on: ");
    let mut off = fixture(step);
    off["telemetry_off"] = json!("-e Telemetry:Enabled=false");
    check(&tree, step, &off, &[("select-package", &package)]).passes(step);
}
