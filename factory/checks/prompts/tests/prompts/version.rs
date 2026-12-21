//! The version-update workflow's step checks, through the shipped `prompts` binary, on a
//! released client that adds an API version for operations the emulator already covers:
//! azure-mgmt-resource 23.3.0, whose default api-version is 2024-11-01, after a run tested
//! 23.1.1 at 2022-09-01.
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
pub(crate) const WORKFLOW: &str = "factory/workflows/version-update.yaml";

/// The step prompts the runner expands for the workflow's agent steps.
const PROMPTS: &str = "factory/prompts/version-update";

/// The commit a service-build run that resolved a difference tested.
pub(crate) const RESOLVED_COMMIT: &str = "a41d0c7e93b25f8e1c6d4a0b7e2f9c3d5a8b1e60";

/// A private copy with the version-update workflow and its prompts beside the service build.
pub(crate) fn tree(test: &str) -> Tree {
    let tree = Tree::new(test);
    let to = tree.work().join(WORKFLOW);
    fs::copy(repo().join(WORKFLOW), to).unwrap();
    let prompts = tree.work().join(PROMPTS);
    fs::create_dir_all(&prompts).unwrap();
    for entry in fs::read_dir(repo().join(PROMPTS)).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), prompts.join(entry.file_name())).unwrap();
    }
    tree
}

/// A step's passing fixture output, or a workflow input. `tested` is the service-build run's
/// published result; `resolve-difference` is a service-build result for the candidate.
pub(crate) fn fixture(name: &str) -> Value {
    let base = repo().join("factory/fixtures/prompts");
    let file = match name {
        "candidate" => base.join("version-update/inputs/candidate.json"),
        "tested" => base.join("service-build/returned/publish-results.json"),
        "references" => base.join("service-build/inputs/references.json"),
        "resolve-difference" => return resolved(),
        _ => base.join(format!("version-update/returned/{name}.json")),
    };
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}

/// The service build's result after it resolved the difference for the candidate versions.
fn resolved() -> Value {
    let mut result = fixture("tested");
    let candidate = fixture("candidate");
    result["commit"] = json!(RESOLVED_COMMIT);
    result["versions"] = json!({ "api": candidate["api"], "clients": candidate["clients"] });
    result["pull_request"] = json!({
        "title": "Support azure-mgmt-resource 23.3.0 for resource groups",
        "body": "## Description\n\nResource groups answer azure-mgmt-resource 23.3.0 at api-version 2024-11-01. All 5 required scenarios passed with the released client.\n"
    });
    result
}

/// A comparison that found a behavior change in rg-delete and asks the service build to
/// resolve it for the candidate versions.
pub(crate) fn changed() -> Value {
    let mut comparison = fixture("compare-versions");
    comparison["changes"][0]["behavior_change"] = json!(true);
    comparison["changes"][0]["reason"] = json!(
        "The candidate run failed rg-delete while the tested client passed it, and the only \
         difference for ResourceGroups_Delete is the location header the candidate contract \
         declares for 202."
    );
    comparison["behavior_changed"] = json!(true);
    comparison["resolve"] = json!({
        "use_case": "A Python application deletes a resource group through azure-mgmt-resource 23.3.0 at api-version 2024-11-01 and waits for the deletion to finish, as the 202 response's location header tells the client.",
        "versions": { "api": ["2024-11-01"], "clients": { "azure-mgmt-resource": "23.3.0" } }
    });
    comparison
}

/// The inputs each step's validation passes, in the workflow's order.
fn inputs_of(step: &str) -> &'static [&'static str] {
    match step {
        "compare-versions" => &["candidate", "tested"],
        "prepare-candidate" => &["compare-versions", "tested"],
        "exercise-candidate" => &["prepare-candidate", "compare-versions"],
        "resolve-difference" => &["compare-versions"],
        "record-coverage" => &[
            "compare-versions",
            "prepare-candidate",
            "exercise-candidate",
            "tested",
        ],
        _ => &[],
    }
}

/// The step contract the workflow's validations pass.
const CONTRACT: &str = "12";

/// Checks `output` as `step`'s output under the workflow's contract, with `inputs` replacing
/// the step's fixture inputs.
pub(crate) fn check(tree: &Tree, step: &str, output: &Value, inputs: &[(&str, &Value)]) -> Checked {
    check_under(CONTRACT, tree, step, output, inputs)
}

/// Checks `output` as `step`'s output under `contract`.
fn check_under(
    contract: &str,
    tree: &Tree,
    step: &str,
    output: &Value,
    inputs: &[(&str, &Value)],
) -> Checked {
    let output = tree.write(step, output).display().to_string();
    let mut args: Vec<String> = ["--workflow", WORKFLOW, "--step", step, "--output", &output]
        .into_iter()
        .map(str::to_owned)
        .collect();
    args.extend(["--contract".to_owned(), contract.to_owned()]);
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

/// The runner validates the workflow: every input resolves, every branch reads a boolean, and
/// no path completes without the candidate run and the coverage record.
pub(crate) fn version_update_workflow_is_valid() {
    let tree = tree("version-valid");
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
    assert_eq!(out.stdout, "workflow `version-update` is valid: 5 steps\n");
}

/// Each step's fixture passes its checks, and so does a comparison that found a change.
pub(crate) fn every_version_step_fixture_passes() {
    let tree = tree("version-fixtures");
    for step in [
        "compare-versions",
        "prepare-candidate",
        "exercise-candidate",
        "record-coverage",
    ] {
        check(&tree, step, &fixture(step), &[]).passes(step);
    }
    let changed = changed();
    check(&tree, "compare-versions", &changed, &[]).passes("compare-versions");
    let resolved = fixture("resolve-difference");
    check(
        &tree,
        "resolve-difference",
        &resolved,
        &[("compare-versions", &changed)],
    )
    .passes("resolve-difference");
}

/// A comparison describes the versions the run was given, against the commit they were tested
/// at, and names only scenarios the tested run reported.
pub(crate) fn comparison_matches_the_versions_given() {
    let tree = tree("version-compare");
    let step = "compare-versions";
    let mut other = fixture(step);
    other["candidate"]["clients"][0]["version"] = json!("23.2.0");
    check(&tree, step, &other, &[]).names("compare-versions: version-mismatch: ");
    let mut moved = fixture(step);
    moved["tested"]["commit"] = json!(RESOLVED_COMMIT);
    check(&tree, step, &moved, &[]).names("compare-versions: version-mismatch: ");
    let mut unknown = fixture(step);
    unknown["affected"] = json!(["rg-delete", "rg-purge"]);
    check(&tree, step, &unknown, &[]).names("compare-versions: unknown-scenario: rg-purge");
    let mut invalid = fixture("candidate");
    invalid["clients"][0]["version"] = json!(">=23.3.0");
    check(&tree, step, &fixture(step), &[("candidate", &invalid)])
        .names("compare-versions: input-invalid: candidate");
}

/// Both sides cite their contract and their client source at a pinned version or commit.
pub(crate) fn comparison_cites_both_sides() {
    let tree = tree("version-sources");
    let step = "compare-versions";
    let mut missing = fixture(step);
    missing["sources"].as_array_mut().unwrap().pop();
    check(&tree, step, &missing, &[]).names("compare-versions: source-missing: candidate client");
    let mut unpinned = fixture(step);
    let source = &mut unpinned["sources"][2]["source"];
    source.as_object_mut().unwrap().remove("commit");
    source["retrieved_on"] = json!("2025-03-03");
    check(&tree, step, &unpinned, &[])
        .names("compare-versions: source-unpinned: candidate contract");
}

/// A behavior change sets the comparison's flag and asks the service build for exactly the
/// candidate versions.
pub(crate) fn behavior_change_needs_a_resolution() {
    let tree = tree("version-resolve");
    let step = "compare-versions";
    let mut unflagged = changed();
    unflagged["behavior_changed"] = json!(false);
    unflagged.as_object_mut().unwrap().remove("resolve");
    check(&tree, step, &unflagged, &[]).names("compare-versions: behavior-flag-mismatch: ");
    let mut unresolved = changed();
    unresolved.as_object_mut().unwrap().remove("resolve");
    check(&tree, step, &unresolved, &[]).names("compare-versions: resolve-missing: ");
    let mut tested = changed();
    tested["resolve"]["versions"]["clients"] = json!({ "azure-mgmt-resource": "23.1.1" });
    check(&tree, step, &tested, &[]).names("compare-versions: resolve-version-mismatch: ");
}

/// The client versions a comparison hands the service build accept the same compact prerelease
/// a candidate client version does, and the separated form still passes.
pub(crate) fn resolve_client_version_accepts_compact_prerelease() {
    let tree = tree("version-resolve-prerelease");
    let step = "compare-versions";
    let mut comparison = changed();
    let mut candidate = fixture("candidate");

    for version in ["1.10.0-b1", "1.10.0b1", "1.10.0rc2"] {
        candidate["clients"][0]["version"] = json!(version);
        comparison["candidate"]["clients"][0]["version"] = json!(version);
        comparison["resolve"]["versions"]["clients"]["azure-mgmt-resource"] = json!(version);
        check(&tree, step, &comparison, &[("candidate", &candidate)]).passes(step);
    }

    let mut comparison = changed();
    for version in [json!("1.10.0b"), json!("1.10"), json!(110)] {
        comparison["resolve"]["versions"]["clients"]["azure-mgmt-resource"] = version;
        let checked = check(&tree, step, &comparison, &[]);
        let invalid: Vec<&str> = checked
            .stderr
            .lines()
            .filter(|line| line.contains("schema-invalid"))
            .collect();
        assert_eq!(invalid.len(), 1, "{}", checked.stderr);
        assert!(
            invalid[0].starts_with(
                "compare-versions: schema-invalid: /resolve/versions/clients/azure-mgmt-resource: "
            ),
            "{}",
            checked.stderr
        );
    }
}

/// The candidate keeps every scenario the tested run required and every affected one, built
/// for the candidate client.
pub(crate) fn candidate_keeps_every_required_scenario() {
    let tree = tree("version-prepare");
    let step = "prepare-candidate";
    let mut dropped = fixture(step);
    dropped["scenarios"].as_array_mut().unwrap().pop();
    check(&tree, step, &dropped, &[])
        .names("prepare-candidate: required-scenario-dropped: rg-delete");
    let mut open = fixture(step);
    open["scenarios"]
        .as_array_mut()
        .unwrap()
        .push(json!("rg-created-vs-existing"));
    check(&tree, step, &open, &[]).passes(step);
    let mut tested = fixture(step);
    tested["clients"][0]["version"] = json!("23.1.1");
    check(&tree, step, &tested, &[]).names("prepare-candidate: version-mismatch: ");
    let mut failed = fixture(step);
    failed["package"]["result"] = json!("failed");
    check(&tree, step, &failed, &[]).names("prepare-candidate: package-failed: ");
}

/// The candidate run proves the candidate client and API version on the prepared image, and
/// the control run shows the scenarios reached the product.
pub(crate) fn candidate_run_uses_the_candidate_client() {
    let tree = tree("version-exercise");
    let step = "exercise-candidate";
    let mut old = fixture(step);
    old["clients"][0]["versions"] = json!({ "azure-mgmt-resource": "23.1.1" });
    check(&tree, step, &old, &[]).names("exercise-candidate: candidate-client-not-run: ");
    let mut api = fixture(step);
    api["trace"]["rg-delete"]["api_version"] = json!("2022-09-01");
    check(&tree, step, &api, &[]).names("exercise-candidate: candidate-api-not-run: rg-delete");
    let mut other = fixture(step);
    other["product"] = json!(format!("sha256:{}", "e".repeat(64)));
    check(&tree, step, &other, &[]).names("exercise-candidate: product-mismatch: ");
    let mut control = fixture(step);
    control["control"]["scenarios"][4]["outcome"] = json!("passed");
    check(&tree, step, &control, &[]).names("exercise-candidate: control-passed: rg-delete");
    let mut failed = fixture(step);
    failed["scenarios"][4]["outcome"] = json!("failed");
    check(&tree, step, &failed, &[]).names("exercise-candidate: scenario-not-passed: rg-delete");
}

/// From contract 12 a case's `api_version` lists each version its request sends, and the
/// candidate run proves the candidate API when any listed version is one the candidate names.
/// Contract 11 and earlier compare the whole `api_version` as one version.
pub(crate) fn candidate_run_reads_each_listed_api_version() {
    let tree = tree("version-api-list");
    let step = "exercise-candidate";
    let mut both = fixture(step);
    both["trace"]["rg-delete"]["api_version"] = json!("2022-09-01, 2024-11-01");
    check(&tree, step, &both, &[]).passes(step);
    check_under("11", &tree, step, &both, &[])
        .names("exercise-candidate: candidate-api-not-run: rg-delete");
    let mut neither = fixture(step);
    neither["trace"]["rg-delete"]["api_version"] = json!("2021-04-01, 2022-09-01");
    check(&tree, step, &neither, &[]).names("exercise-candidate: candidate-api-not-run: rg-delete");
    check_under("11", &tree, step, &fixture(step), &[]).passes(step);
    for given in ["2024-11-01,", "omitted, 2024-11-01"] {
        let mut malformed = fixture(step);
        malformed["trace"]["rg-delete"]["api_version"] = json!(given);
        check(&tree, step, &malformed, &[]).names(&format!(
            "exercise-candidate: api-version-malformed: rg-delete: `{given}`: "
        ));
    }
}

/// The candidate's control run shows a scenario reached the product only with a recorded
/// failure. A skip, an error, or no result under control is a defect.
pub(crate) fn candidate_control_needs_a_recorded_failure() {
    let tree = tree("version-control");
    let step = "exercise-candidate";
    for outcome in ["skipped", "error", "missing"] {
        let mut control = fixture(step);
        control["control"]["scenarios"][4]["outcome"] = json!(outcome);
        check(&tree, step, &control, &[]).names(&format!(
            "exercise-candidate: control-inconclusive: rg-delete: {outcome} under the control \
             product, not a recorded failure"
        ));
    }
    let mut absent = fixture(step);
    absent["control"]["scenarios"]
        .as_array_mut()
        .unwrap()
        .retain(|entry| entry["id"] != "rg-delete");
    check(&tree, step, &absent, &[]).names(
        "exercise-candidate: control-inconclusive: rg-delete: no result under the control product",
    );
}

/// The service build's answer covers the candidate versions with every required scenario
/// passed, or reports the gap that stops the update.
pub(crate) fn resolution_reports_the_candidate_or_a_gap() {
    let tree = tree("version-resolved");
    let step = "resolve-difference";
    let changed = changed();
    let given = [("compare-versions", &changed)];
    let mut tested = fixture(step);
    tested["versions"] = fixture("tested")["versions"].clone();
    check(&tree, step, &tested, &given).names("resolve-difference: resolve-version-mismatch: ");
    let mut short = fixture(step);
    short["passed"] = json!(4);
    check(&tree, step, &short, &given).names("resolve-difference: resolve-unproven: ");
    let mut gap = fixture(step);
    gap["gap"] = json!(true);
    gap["gaps"] = json!([]);
    check(&tree, step, &gap, &given).names("resolve-difference: gap-unexplained: ");
}

/// Support is recorded only from a candidate run where every required scenario passed, and
/// the tested version's row stays as the tested run published it.
pub(crate) fn coverage_keeps_prior_results() {
    let tree = tree("version-coverage");
    let step = "record-coverage";
    let mut report = fixture("exercise-candidate");
    report["scenarios"][4]["outcome"] = json!("failed");
    let mut unproven = fixture(step);
    unproven["results"][4]["outcome"] = json!("failed");
    check(&tree, step, &unproven, &[("exercise-candidate", &report)])
        .names("record-coverage: support-unproven: rg-delete");
    let mut changed = fixture(step);
    changed["matrix"][0]["passed"] = json!(4);
    check(&tree, step, &changed, &[]).names("record-coverage: prior-result-changed: ");
    let mut dropped = fixture(step);
    dropped["matrix"].as_array_mut().unwrap().remove(0);
    check(&tree, step, &dropped, &[]).names("record-coverage: prior-result-missing: ");
    let mut moved = fixture(step);
    moved["matrix"][1]["commit"] = json!(RESOLVED_COMMIT);
    check(&tree, step, &moved, &[]).names("record-coverage: candidate-row-mismatch: ");
    let mut results = fixture(step);
    results["results"][4]["outcome"] = json!("skipped");
    check(&tree, step, &results, &[]).names("record-coverage: result-mismatch: rg-delete");
}
