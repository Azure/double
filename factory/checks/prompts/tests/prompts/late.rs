//! Build, evaluation, acceptance, and published outputs: what the last four steps must show.
use crate::support::{Tree, fixture, scenario};
use serde_json::json;

pub(crate) fn build_never_changes_an_expectation() {
    let tree = Tree::new("expectation");
    let mut build = fixture("build-the-fake");
    scenario(&mut build, "rg-delete")["expected_result"] = json!("DELETE returns 200.");
    tree.check("build-the-fake", &build)
        .names("build-the-fake: changed-expectation: rg-delete");

    let mut skipped = fixture("build-the-fake");
    let entry = scenario(&mut skipped, "rg-delete");
    entry["status"] = json!("not-implemented");
    entry["tests"] = json!([]);
    tree.check("build-the-fake", &skipped)
        .names("build-the-fake: locked-not-implemented: rg-delete");
}

/// A scenario the build leaves `not-implemented` says why, with the source that shows it. The
/// open case is listed so the coverage matrix can report it, and its reason is what it reports.
pub(crate) fn unimplemented_scenario_needs_a_reason() {
    let tree = Tree::new("reason");
    let mut explained = fixture("build-the-fake");
    scenario(&mut explained, "rg-created-vs-existing")["reason"] = json!(
        "Open in the locked scenarios: resources.json at 2e5d83c, L569-L623, describes 200 \
         and 201 identically, and no recording shows which one Azure returns."
    );
    tree.check("build-the-fake", &explained)
        .passes("build-the-fake");

    let mut unexplained = explained.clone();
    let entry = scenario(&mut unexplained, "rg-created-vs-existing");
    entry.as_object_mut().unwrap().remove("reason");
    tree.check("build-the-fake", &unexplained)
        .names("build-the-fake: reason-missing: rg-created-vs-existing");

    let mut blank = explained;
    scenario(&mut blank, "rg-created-vs-existing")["reason"] = json!(" ");
    tree.check("build-the-fake", &blank)
        .names("build-the-fake: reason-missing: rg-created-vs-existing");
}

/// A test cited by two implemented scenarios is evidence for at most one of them, so each
/// implemented scenario names its own behavior test, under every contract.
pub(crate) fn implemented_scenarios_cite_their_own_tests() {
    let tree = Tree::new("shared-test");
    let test =
        "tests/acceptance/resource-groups/run.py::test_delete_then_check_existence_is_absent";
    let mut shared = fixture("build-the-fake");
    scenario(&mut shared, "rg-create-or-update")["tests"] = json!([test]);
    let named =
        format!("build-the-fake: implemented-shared-test: {test}: rg-create-or-update, rg-delete");
    tree.check("build-the-fake", &shared).names(&named);
    tree.check_pinned("build-the-fake", &shared, &[])
        .names(&named);
}

/// The evaluation runs the locked scenarios against the built product and nothing else, so it
/// passes without any `faulty_examples`. An evaluation that still lists them is refused, so a
/// repair removes the field.
pub(crate) fn evaluation_lists_no_faulty_examples() {
    let tree = Tree::new("no-faulty");
    let evaluation = fixture("check-and-repair");
    assert!(
        evaluation.get("faulty_examples").is_none(),
        "{evaluation:#}"
    );
    tree.check("check-and-repair", &evaluation)
        .passes("check-and-repair");
    tree.check_pinned("check-and-repair", &evaluation, &[])
        .passes("check-and-repair");

    let mut listed = fixture("check-and-repair");
    listed["faulty_examples"] = json!({
        "constants": { "result": "failed", "failing": ["rg-create-or-update"] }
    });
    let refused = tree.check("check-and-repair", &listed);
    refused.names("check-and-repair: schema-invalid: /: ");
    assert!(
        refused.stderr.contains("faulty_examples"),
        "{}",
        refused.stderr
    );
}

/// A locked scenario that didn't pass against the product fails the evaluation.
pub(crate) fn failed_scenario_fails_the_evaluation() {
    let tree = Tree::new("failed");
    let mut failed = fixture("check-and-repair");
    failed["scenarios"][0]["result"] = json!("failed");
    tree.check("check-and-repair", &failed)
        .names("check-and-repair: scenario-failed: rg-create-or-update");
}

/// The evaluation runs the locked scenarios, and the suite excludes an open one, so a result
/// for an open scenario is reported without failing the evaluation.
pub(crate) fn open_scenario_result_is_not_a_failure() {
    let tree = Tree::new("open-result");
    let mut evaluation = fixture("check-and-repair");
    evaluation["scenarios"].as_array_mut().unwrap().push(json!({
        "id": "rg-created-vs-existing",
        "result": "skipped",
        "artifact": "runs/check/evaluation/rg-created-vs-existing.json"
    }));
    tree.check("check-and-repair", &evaluation)
        .passes("check-and-repair");

    evaluation["scenarios"][0]["result"] = json!("skipped");
    tree.check("check-and-repair", &evaluation)
        .names("check-and-repair: scenario-failed: rg-create-or-update: skipped");
}

/// A value generated at execution time that already appears in the locked scenarios could have
/// been written into the fake, so it proves nothing.
pub(crate) fn generated_value_in_scenarios_fails() {
    let tree = Tree::new("generated");
    let mut evaluation = fixture("check-and-repair");
    evaluation["generated"][0]["value"] = json!("eastus");
    tree.check("check-and-repair", &evaluation)
        .names("check-and-repair: generated-value-seen: eastus");
}

pub(crate) fn acceptance_accepts_the_evaluated_image() {
    let tree = Tree::new("acceptance");
    let mut report = fixture("run-acceptance");
    report["product"] = json!(format!("sha256:{}", "0".repeat(64)));
    tree.check("run-acceptance", &report)
        .names("run-acceptance: image-mismatch: ");

    let mut rejected = fixture("run-acceptance");
    rejected["passed"] = json!(4);
    rejected["failed"] = json!(1);
    rejected["scenarios"][4]["outcome"] = json!("failed");
    rejected["accepted"] = json!(false);
    rejected["reasons"] = json!(["required scenario rg-delete failed"]);
    tree.check("run-acceptance", &rejected)
        .names("run-acceptance: not-accepted: ");
}

/// No reference run is authorized, so no published scenario may claim Azure validation, and
/// every scenario is listed as open.
pub(crate) fn published_azure_validation_is_earned() {
    let tree = Tree::new("published-azure");
    let mut result = fixture("publish-results");
    for outcome in result["outcomes"].as_array_mut().unwrap() {
        if outcome["id"] == "rg-delete" {
            outcome["azure_validated"] = json!(true);
            outcome["level"] = json!("reference-compared");
        }
    }
    result["azure_validated_open"]
        .as_array_mut()
        .unwrap()
        .retain(|id| id != "rg-delete");
    let checked = tree.check("publish-results", &result);
    checked.names("publish-results: azure-validation-promoted: rg-delete");
    checked.names("publish-results: unearned-level: rg-delete");
}

pub(crate) fn published_counts_match_acceptance() {
    let tree = Tree::new("published-counts");
    let mut result = fixture("publish-results");
    result["passed"] = json!(4);
    tree.check("publish-results", &result)
        .names("publish-results: count-mismatch: passed");
}
