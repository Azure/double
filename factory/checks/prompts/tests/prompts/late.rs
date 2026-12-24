//! Build, evaluation, acceptance, and published outputs: what the last four steps must show.
use crate::support::{CONTRACT, Checked, PREVIOUS, Tree, WORKFLOW, fixture, scenario};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    path::Path,
    time::{Duration, SystemTime},
};

/// When the attempt under check began, and file times either side of it, in seconds.
pub(crate) const STARTED: u64 = 1_000_000;
pub(crate) const DURING: u64 = STARTED + 60;
pub(crate) const BEFORE: u64 = STARTED - 60;

const EVIDENCE: &str = "runs/r1/evidence/check-and-repair";

/// Writes `cited`, a path relative to the state directory, last modified at `seconds`.
pub(crate) fn retain(tree: &Tree, cited: &str, text: &str, seconds: u64) {
    let path = tree.root.join("state").join(cited);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
        .unwrap();
}

/// Checks `evaluation` as the runner does in run `r1`: the attempt's prompt is written when it
/// begins, and `record` cites it.
fn check_in_run(tree: &Tree, evaluation: &Value, record: &Value) -> Checked {
    check_in_run_under(CONTRACT, tree, evaluation, record)
}

fn check_in_run_under(contract: &str, tree: &Tree, evaluation: &Value, record: &Value) -> Checked {
    retain(tree, "runs/r1/record/1.json", &record.to_string(), STARTED);
    retain(tree, PROMPT, "Check and repair", STARTED);
    let retained = tree.root.join("state").join(Path::new(OUTPUT));
    tree.check_retained(contract, "check-and-repair", evaluation, &retained)
}

const PROMPT: &str = "runs/r1/dispatch/check-and-repair/1/prompt.md";
const OUTPUT: &str = "runs/r1/steps/check-and-repair/1";

fn pending() -> Value {
    json!({ "pending": { "step": "check-and-repair", "prompt": PROMPT }, "results": [] })
}

/// The fixture evaluation citing this run's files, each last modified at `seconds`, with the
/// record of a package run that exited 0 and built the image the evaluation reports.
fn evaluated(tree: &Tree, seconds: u64) -> Value {
    let evaluation = fixture("check-and-repair");
    let gate = json!({ "exit": 0, "image": evaluation["package"]["image"] });
    evaluated_with(tree, seconds, Some(&gate.to_string()))
}

/// The fixture evaluation as [`evaluated`] writes it, with `gate` as the text of its package
/// record, or with no record file written when `gate` is `None`.
fn evaluated_with(tree: &Tree, seconds: u64, gate: Option<&str>) -> Value {
    let mut evaluation = fixture("check-and-repair");
    for entry in evaluation["scenarios"].as_array_mut().unwrap() {
        let cited = format!("{EVIDENCE}/{}.json", entry["id"].as_str().unwrap());
        retain(tree, &cited, "{}", seconds);
        entry["artifact"] = json!(cited);
    }
    let record = format!("{EVIDENCE}/package.json");
    if let Some(gate) = gate {
        retain(tree, &record, gate, seconds);
    }
    evaluation["package"]["record"] = json!(record);
    evaluation
}

/// The evaluation an attempt reports when its package run never finished, as the App
/// Configuration run's did: the package failed and every scenario is `error`.
fn reported_unrun(evaluation: &mut Value) {
    evaluation["package"]["result"] = json!("failed");
    for entry in evaluation["scenarios"].as_array_mut().unwrap() {
        entry["result"] = json!("error");
    }
}

/// An agent that ran nothing still reports passes and cites evaluation files it never wrote,
/// with no record of a package run of its own.
pub(crate) fn hollow_evaluation_is_named() {
    let tree = Tree::new("hollow");
    let mut hollow = fixture("check-and-repair");
    hollow["package"].as_object_mut().unwrap().remove("record");
    let refused = check_in_run(&tree, &hollow, &pending());
    refused.unfinished(
        "check-and-repair: evaluation-file-missing: rg-create-or-update: \
         runs/check/evaluation/rg-create-or-update.json",
    );
    refused.unfinished("check-and-repair: package-record-missing: ");

    // A file another run wrote is not this run's evaluation.
    let mut borrowed = evaluated(&tree, DURING);
    let other = "runs/r0/evidence/check-and-repair/rg-delete.json";
    retain(&tree, other, "{}", DURING);
    scenario(&mut borrowed, "rg-delete")["artifact"] = json!(other);
    check_in_run(&tree, &borrowed, &pending()).names_own_output(&format!(
        "check-and-repair: evaluation-file-missing: rg-delete: {other}"
    ));
}

/// From contract 48, findings that are all about the evaluation's own output exit with status 4,
/// so the runner checks the step again; under contract 42 the same findings exit with status 1, and
/// a finding that may name a defect in the build, a file from an earlier attempt, keeps status 1.
pub(crate) fn evaluation_output_findings_exit_4_from_contract_48() {
    let tree = Tree::new("own-output");
    let mut hollow = fixture("check-and-repair");
    hollow["package"].as_object_mut().unwrap().remove("record");
    let own = check_in_run_under("48", &tree, &hollow, &pending());
    assert_eq!(own.code, Some(4), "{}", own.stderr);
    assert!(
        own.stderr
            .contains("check-and-repair: package-record-missing: "),
        "{}",
        own.stderr
    );
    let pinned = check_in_run_under("42", &tree, &hollow, &pending());
    pinned.names("check-and-repair: evaluation-file-missing: ");

    let stale = evaluated(&tree, BEFORE);
    let build = check_in_run_under("48", &tree, &stale, &pending());
    build.names("check-and-repair: evaluation-file-stale: ");
    assert_eq!(build.code, Some(1), "{}", build.stderr);
}

/// Files written before the attempt began are from an earlier attempt or step.
pub(crate) fn evaluation_from_before_the_attempt_is_named() {
    let tree = Tree::new("earlier");
    let stale = evaluated(&tree, BEFORE);
    let refused = check_in_run(&tree, &stale, &pending());
    refused.unfinished(&format!(
        "check-and-repair: evaluation-file-stale: rg-delete: {EVIDENCE}/rg-delete.json"
    ));
    refused.unfinished(&format!(
        "check-and-repair: package-record-stale: {EVIDENCE}/package.json"
    ));
}

/// Files the attempt wrote pass, both while the attempt is pending and when the runner checks
/// its kept result again.
pub(crate) fn evaluation_written_in_the_attempt_passes() {
    let tree = Tree::new("written");
    let evaluation = evaluated(&tree, DURING);
    check_in_run(&tree, &evaluation, &pending()).passes("check-and-repair");
    check_in_run(&tree, &evaluation, &recorded()).passes("check-and-repair");
}

fn recorded() -> Value {
    json!({ "results": [{ "output": OUTPUT, "prompt": PROMPT }] })
}

/// A kept result is checked again against its attempt, with no attempt pending.
pub(crate) fn recorded_evaluation_from_before_its_attempt_is_named() {
    let tree = Tree::new("recorded-stale");
    let stale = evaluated(&tree, BEFORE);
    check_in_run(&tree, &stale, &recorded()).unfinished(&format!(
        "check-and-repair: evaluation-file-stale: rg-delete: {EVIDENCE}/rg-delete.json"
    ));
}

/// A later attempt's later prompt doesn't make a kept result's files stale.
pub(crate) fn recorded_evaluation_is_not_held_to_a_later_attempt() {
    let tree = Tree::new("recorded-earlier");
    let evaluation = evaluated(&tree, DURING);
    let later = "runs/r1/dispatch/check-and-repair/2/prompt.md";
    retain(&tree, later, "Check and repair", DURING + 60);
    let mut record = recorded();
    record["pending"] = json!({ "step": "check-and-repair", "prompt": later });
    check_in_run(&tree, &evaluation, &record).passes("check-and-repair");
}

/// A package run that hasn't finished leaves no record of its exit: one still waiting for an
/// engine slot wrote nothing, one stopped before it exited left a record without `exit`, and
/// the App Configuration run's waiting gate left only its queue log. Each is an evaluation that
/// didn't run, not a failing build: the check exits 4 and names it, and reports none of the
/// scenario or package results the attempt wrote.
pub(crate) fn unfinished_package_run_is_not_a_failed_build() {
    let tree = Tree::new("unfinished");
    let started = json!({ "command": "cargo test --locked", "started": "2026-12-20T14:12:03Z" });
    for (gate, also) in [
        (None, "package-record-missing"),
        (Some(started.to_string()), "evaluation-unfinished"),
        (
            Some("14:31:46Z waiting: position 3 of 13\n".to_owned()),
            "evaluation-unfinished",
        ),
    ] {
        let mut evaluation = evaluated_with(&tree, DURING, gate.as_deref());
        reported_unrun(&mut evaluation);
        let refused = check_in_run(&tree, &evaluation, &pending());
        refused.unfinished("check-and-repair: evaluation-unfinished: ");
        refused.unfinished(&format!("check-and-repair: {also}: "));
        for judged in ["package-failed", "scenario-failed", "scenario-unevaluated"] {
            assert!(
                !refused.stderr.contains(judged),
                "an unrun evaluation is judged:\n{}",
                refused.stderr
            );
        }
    }
}

/// A record that says the package run exited 0 but built another image, such as the build's,
/// isn't this evaluation's run of the image it reports.
pub(crate) fn package_record_of_another_image_is_unfinished() {
    let tree = Tree::new("other-image");
    let other = format!("sha256:{}", "0".repeat(64));
    let gate = json!({ "exit": 0, "image": other });
    let evaluation = evaluated_with(&tree, DURING, Some(&gate.to_string()));
    check_in_run(&tree, &evaluation, &pending())
        .unfinished("check-and-repair: evaluation-unfinished: ");
}

/// An evaluation whose package run finished fails as it always did: a scenario that ran and
/// failed, or a package run that exited with a failure, is the build's defect.
pub(crate) fn finished_evaluation_keeps_its_failures() {
    let tree = Tree::new("finished-failures");
    let mut failed = evaluated(&tree, DURING);
    scenario(&mut failed, "rg-delete")["result"] = json!("failed");
    let refused = check_in_run(&tree, &failed, &pending());
    refused.names("check-and-repair: scenario-failed: rg-delete: failed");
    assert!(
        !refused.stderr.contains("evaluation-unfinished"),
        "{}",
        refused.stderr
    );

    let gate = json!({ "exit": 101 });
    let broken = evaluated_with(&tree, DURING, Some(&gate.to_string()));
    let refused = check_in_run(&tree, &broken, &pending());
    refused.names("check-and-repair: package-failed: ");
    assert!(
        !refused.stderr.contains("evaluation-unfinished"),
        "{}",
        refused.stderr
    );
}

/// A run pinned before the contract that tells an unfinished evaluation apart is checked as it
/// was: the package and every scenario fail, and the check exits 1, which sends the run back to
/// the build.
pub(crate) fn earlier_contract_judges_an_unfinished_evaluation() {
    let tree = Tree::new("unfinished-earlier");
    let mut evaluation = evaluated_with(&tree, DURING, Some("14:31:46Z waiting\n"));
    reported_unrun(&mut evaluation);
    let refused = check_in_run_under(PREVIOUS, &tree, &evaluation, &pending());
    refused.names("check-and-repair: package-failed: ");
    refused.names("check-and-repair: scenario-failed: rg-delete: error");
    assert!(
        !refused.stderr.contains("evaluation-unfinished"),
        "{}",
        refused.stderr
    );
}

/// Main's service-build workflow pins its runs to contract 38, and the JSON reading of
/// `package.record` starts at contract 43, so a run pinned to 38 keeps the verdict main gave it.
/// An evaluation whose record is its package command's log, as main's contract 38 prompt asks
/// for, passes under 38 with no `evaluation-unfinished`, and under 43 the same record shows no
/// finished run.
pub(crate) fn a_run_pinned_to_38_keeps_its_evaluation_verdict() {
    let tree = Tree::new("unfinished-pinned-38");
    let log = "running 2 tests\ntest result: ok. 2 passed; 0 failed\n";
    let evaluation = evaluated_with(&tree, DURING, Some(log));
    let pinned = check_in_run_under("38", &tree, &evaluation, &pending());
    assert!(
        !pinned.stderr.contains("evaluation-unfinished"),
        "{}",
        pinned.stderr
    );
    pinned.passes("check-and-repair");
    check_in_run_under("43", &tree, &evaluation, &pending())
        .unfinished("check-and-repair: evaluation-unfinished: ");
}

/// A run pinned before contract 26 isn't asked for `package.record`, but the files its
/// evaluation cites are still checked.
pub(crate) fn earlier_contract_checks_cited_files_without_a_package_record() {
    let tree = Tree::new("contract-25");
    let mut evaluation = evaluated(&tree, DURING);
    evaluation["package"]
        .as_object_mut()
        .unwrap()
        .remove("record");
    check_in_run_under("25", &tree, &evaluation, &pending()).passes("check-and-repair");

    let missing = format!("{EVIDENCE}/never-written.json");
    scenario(&mut evaluation, "rg-delete")["artifact"] = json!(missing);
    check_in_run_under("25", &tree, &evaluation, &pending()).names(&format!(
        "check-and-repair: evaluation-file-missing: rg-delete: {missing}"
    ));
}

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

/// A requirement the use case states with no source to settle it leaves its scenario open. The
/// build keeps the lock: it can't implement the open scenario, but it builds the rest, leaves
/// that one not implemented, and lists the requirement as unresolved, and the step passes. A
/// requirement listed as unresolved can't name a scenario the build implemented.
pub(crate) fn unsourced_requirement_is_unresolved_not_built() {
    let tree = Tree::new("unsourced");
    let mut unresolved = fixture("build-the-fake");
    scenario(&mut unresolved, "rg-created-vs-existing")["reason"] = json!(
        "The use case requires 201 for an existing group, and no source settles it: \
         resources.json at 2e5d83c, L569-L623, describes 200 and 201 identically."
    );
    unresolved["unresolved"] = json!([{
        "requirement": "rg-create-check-list",
        "scenarios": ["rg-created-vs-existing"],
        "reason": "A recorded exchange with Azure that creates a group that already exists."
    }]);
    tree.check("build-the-fake", &unresolved)
        .passes("build-the-fake");

    let mut built = unresolved.clone();
    let entry = scenario(&mut built, "rg-created-vs-existing");
    entry["status"] = json!("implemented");
    entry["tests"] = json!(["tests/acceptance/resource-groups/run.py::test_create_existing"]);
    tree.check("build-the-fake", &built)
        .names("build-the-fake: unlocked-implemented: rg-created-vs-existing");

    let mut misnamed = unresolved;
    misnamed["unresolved"][0]["scenarios"] = json!(["rg-delete"]);
    tree.check("build-the-fake", &misnamed)
        .names("build-the-fake: unresolved-implemented: rg-create-check-list: rg-delete");
}

/// A scenario that waits for an answer the build routed back to discovery may stay unimplemented,
/// and the package may fail while it waits. Without the question, the same result fails.
pub(crate) fn scenario_waiting_for_evidence_may_stay_unimplemented() {
    let tree = Tree::new("needs-evidence");
    let mut waiting = fixture("build-the-fake");
    let sources = scenario(&mut waiting, "rg-created-vs-existing")["sources"].clone();
    let entry = scenario(&mut waiting, "rg-delete");
    entry["status"] = json!("not-implemented");
    entry["tests"] = json!([]);
    entry["reason"] = json!("What does a delete of a missing resource group return?");
    entry["sources"] = sources;
    waiting["package"]["result"] = json!("failed");
    tree.check("build-the-fake", &waiting)
        .names("build-the-fake: locked-not-implemented: rg-delete");

    waiting["needs_evidence"] = json!({ "discover-behavior": [{
        "question": "What does a delete of a missing resource group return?",
        "scenarios": ["rg-delete"]
    }] });
    tree.check("build-the-fake", &waiting)
        .passes("build-the-fake");
}

/// A failed package stands when no question waits on a scenario the build leaves not
/// implemented: a question that names no scenario, only an unknown one, or only implemented ones.
pub(crate) fn question_without_a_waiting_scenario_keeps_the_package_failure() {
    let tree = Tree::new("needs-evidence-idle");
    let mut failed = fixture("build-the-fake");
    failed["package"]["result"] = json!("failed");
    let question = "What does a delete of a missing resource group return?";
    for scenarios in [
        json!(null),
        json!(["rg-missing"]),
        json!(["rg-delete", "rg-list-follows-next-link"]),
    ] {
        let mut asked = json!({ "question": question });
        if !scenarios.is_null() {
            asked["scenarios"] = scenarios.clone();
        }
        failed["needs_evidence"] = json!({ "discover-behavior": [asked] });
        let checked = tree.check("build-the-fake", &failed);
        checked.names("build-the-fake: package-failed");
        if scenarios == json!(["rg-missing"]) {
            checked.names("build-the-fake: unknown-scenario: rg-missing");
        }
    }
}

/// A scenario the build leaves `not-implemented` says why, and cites sources that discovery read
/// to show it. The open case is listed so the coverage matrix can report it, and its reason is
/// what it reports.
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

    let mut blank = explained.clone();
    scenario(&mut blank, "rg-created-vs-existing")["reason"] = json!(" ");
    tree.check("build-the-fake", &blank)
        .names("build-the-fake: reason-missing: rg-created-vs-existing");

    let mut unsourced = explained.clone();
    let entry = scenario(&mut unsourced, "rg-created-vs-existing");
    entry.as_object_mut().unwrap().remove("sources");
    tree.check("build-the-fake", &unsourced)
        .names("build-the-fake: evidence-missing: ");
    tree.check_pinned("build-the-fake", &unsourced, &[])
        .passes("build-the-fake");

    let mut unread = explained;
    scenario(&mut unread, "rg-created-vs-existing")["sources"] =
        json!(["https://example.org/unread.md"]);
    tree.check("build-the-fake", &unread).names(
        "build-the-fake: untraced-source: rg-created-vs-existing: none of its sources is a \
         location discovery read",
    );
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

/// The evaluation holds only the fields its schema defines; an evaluation with another field is
/// refused, and the refusal names the field.
pub(crate) fn evaluation_refuses_an_unlisted_field() {
    let tree = Tree::new("unlisted");
    let evaluation = fixture("check-and-repair");
    tree.check("check-and-repair", &evaluation)
        .passes("check-and-repair");
    tree.check_pinned("check-and-repair", &evaluation, &[])
        .passes("check-and-repair");

    let mut listed = fixture("check-and-repair");
    listed["unlisted"] = json!({ "result": "failed" });
    let refused = tree.check("check-and-repair", &listed);
    refused.names_own_output("check-and-repair: schema-invalid: /: ");
    assert!(refused.stderr.contains("unlisted"), "{}", refused.stderr);
}

/// A locked scenario that didn't pass against the product fails the evaluation.
pub(crate) fn failed_scenario_fails_the_evaluation() {
    let tree = Tree::new("failed");
    let mut failed = fixture("check-and-repair");
    failed["scenarios"][0]["result"] = json!("failed");
    tree.check("check-and-repair", &failed)
        .names("check-and-repair: scenario-failed: rg-create-or-update");
}

/// From contract 51 an evaluation that records a repair for the builder fails, so the run returns
/// to the build with it instead of passing to acceptance with a repair no step reads. Runs on
/// contracts 28 and 48 keep their verdict.
pub(crate) fn recorded_repair_fails_the_evaluation() {
    let tree = Tree::new("repair-open");
    let step = "check-and-repair";
    let mut evaluation = fixture(step);
    evaluation["repairs"] = json!([{
        "defect": "the listener starts only when an environment variable is set",
        "principle": "P5: No environment setup beyond install",
        "role": "Rowan",
        "evidence": "runs/check/evaluation/rg-create-or-update.json"
    }]);
    tree.check(step, &evaluation).names(
        "check-and-repair: repair-open: Rowan: the listener starts only when an environment \
         variable is set (breaks: P5: No environment setup beyond install; evidence: runs/check/evaluation/rg-create-or-update.json)",
    );
    for pinned in ["28", "48"] {
        tree.check_under(Some(pinned), step, &evaluation, &[])
            .passes(step);
    }
}

/// From contract 51 only a repair for the builder, whom the runner sends an evaluation that fails
/// with one, fails the evaluation, whether its role is the builder's agent, its step, or the
/// builder. A repair for another role, even one that mentions the builder, would loop on a build
/// that can't make it, so it passes, and the published result must carry it as its own follow-up,
/// with the repair's defect as the item and its evidence as the source.
pub(crate) fn repair_for_another_role_becomes_a_follow_up() {
    let tree = Tree::new("repair-follow-up");
    let step = "check-and-repair";
    let mut evaluation = fixture(step);
    let defect = "the expected status contradicts the cited specification";
    evaluation["repairs"] = json!([{
        "defect": defect,
        "principle": "P13: Evidence decides",
        "role": "scenario review",
        "evidence": "runs/check/evaluation/rg-create-or-update.json"
    }]);
    tree.check(step, &evaluation).passes(step);

    let publish = "publish-results";
    let inputs = [(step, &evaluation)];
    tree.check_with(publish, &fixture(publish), &inputs)
        .names("publish-results: follow-up-dropped: the expected status contradicts");
    tree.check_under(Some("48"), publish, &fixture(publish), &inputs)
        .passes(publish);
    let mut result = fixture(publish);
    result["follow_ups"] = json!([{
        "item": defect,
        "reason": "Only scenario review changes a locked expected result.",
        "source": "runs/check/evaluation/rg-create-or-update.json"
    }]);
    tree.check_with(publish, &result, &inputs).passes(publish);
    result["follow_ups"][0]["source"] = json!("runs/check/evaluation/rg-delete.json");
    tree.check_with(publish, &result, &inputs)
        .names("publish-results: follow-up-dropped: the expected status contradicts");

    let mut twice = evaluation.clone();
    let mut second = twice["repairs"][0].clone();
    second["evidence"] = json!("runs/check/evaluation/rg-delete.json");
    twice["repairs"].as_array_mut().unwrap().push(second);
    let inputs = [(step, &twice)];
    result["follow_ups"][0]["source"] = json!("runs/check/evaluation/rg-create-or-update.json");
    tree.check_with(publish, &result, &inputs)
        .names("publish-results: follow-up-dropped: the expected status contradicts");
    let mut other = result["follow_ups"][0].clone();
    other["source"] = json!("runs/check/evaluation/rg-delete.json");
    let mut both = result.clone();
    both["follow_ups"].as_array_mut().unwrap().push(other);
    tree.check_with(publish, &both, &inputs).passes(publish);

    let mut same = evaluation.clone();
    let repeated = same["repairs"][0].clone();
    same["repairs"].as_array_mut().unwrap().push(repeated);
    let inputs = [(step, &same)];
    tree.check_with(publish, &result, &inputs)
        .names("publish-results: follow-up-dropped: the expected status contradicts");
    let mut copies = result.clone();
    let copy = copies["follow_ups"][0].clone();
    copies["follow_ups"].as_array_mut().unwrap().push(copy);
    tree.check_with(publish, &copies, &inputs).passes(publish);

    for role in ["scenario review after the builder", "build-the-fakes"] {
        evaluation["repairs"][0]["role"] = json!(role);
        tree.check(step, &evaluation).passes(step);
        let inputs = [(step, &evaluation)];
        tree.check_with(publish, &fixture(publish), &inputs)
            .names("publish-results: follow-up-dropped: the expected status contradicts");
    }

    for role in [
        "rowan",
        "the builder",
        "build-the-fake",
        "The builder (Rowan)",
    ] {
        evaluation["repairs"][0]["role"] = json!(role);
        tree.check(step, &evaluation).names(&format!(
            "check-and-repair: repair-open: {role}: the expected status"
        ));
        let inputs = [(step, &evaluation)];
        tree.check_with(publish, &fixture(publish), &inputs)
            .passes(publish);
    }
}

/// From contract 51 a repair for the builder that names no design principle or value it breaks
/// doesn't fail the evaluation, and the published result must carry it as a follow-up. A blank
/// name is refused.
pub(crate) fn repair_without_a_principle_becomes_a_follow_up() {
    let tree = Tree::new("repair-uncited");
    let (step, publish) = ("check-and-repair", "publish-results");
    let mut evaluation = fixture(step);
    let defect = "the module could be split in two";
    let evidence = "runs/check/evaluation/rg-create-or-update.json";
    evaluation["repairs"] = json!([{ "defect": defect, "role": "Rowan", "evidence": evidence }]);
    tree.check(step, &evaluation).passes(step);
    let inputs = [(step, &evaluation)];
    tree.check_with(publish, &fixture(publish), &inputs)
        .names("publish-results: follow-up-dropped: the module could be split in two");
    let mut result = fixture(publish);
    result["follow_ups"] = json!([{
        "item": defect,
        "reason": "The repair names no design principle or value.",
        "source": evidence
    }]);
    tree.check_with(publish, &result, &inputs).passes(publish);

    evaluation["repairs"][0]["principle"] = json!("Consistency");
    tree.check(step, &evaluation)
        .names("check-and-repair: repair-open: Rowan: the module could be split in two");
    evaluation["repairs"][0]["principle"] = json!(" ");
    tree.check(step, &evaluation)
        .names_own_output("check-and-repair: schema-invalid: /repairs/0/principle: ");
}

/// Work the build can't do is a follow-up: it doesn't fail the evaluation, and the
/// published result carries it to the pull request. An earlier contract refuses the field.
pub(crate) fn follow_up_reaches_the_published_result() {
    let tree = Tree::new("follow-ups");
    let follow_up = json!({
        "item": "Compare startup with cargo xtask bench on an idle machine",
        "reason": "No factory step runs on dedicated hardware.",
        "source": ".github/instructions/code.instructions.md"
    });
    let mut evaluation = fixture("check-and-repair");
    evaluation["follow_ups"] = json!([follow_up]);
    tree.check("check-and-repair", &evaluation)
        .passes("check-and-repair");

    let step = "publish-results";
    let inputs = [("check-and-repair", &evaluation)];
    tree.check_with(step, &fixture(step), &inputs)
        .names("publish-results: follow-up-dropped: Compare startup with cargo xtask bench");
    let mut result = fixture(step);
    result["follow_ups"] = json!([follow_up]);
    tree.check_with(step, &result, &inputs).passes(step);
    for pinned in ["28", "48"] {
        let refused = tree.check_under(Some(pinned), step, &result, &inputs);
        refused.names("publish-results: schema-invalid: /: ");
        assert!(refused.stderr.contains("follow_ups"), "{}", refused.stderr);
    }
    let refused = tree.check_under(Some("48"), "check-and-repair", &evaluation, &[]);
    refused.names_own_output("check-and-repair: schema-invalid: /: ");
    assert!(refused.stderr.contains("follow_ups"), "{}", refused.stderr);
    result["follow_ups"][0]["reason"] = json!("Not needed.");
    tree.check_with(step, &result, &inputs)
        .names("publish-results: follow-up-dropped: Compare startup with cargo xtask bench");
    tree.check_under(Some("28"), step, &fixture(step), &inputs)
        .passes(step);
    for pinned in ["28", "48"] {
        tree.check_lacking(
            Some(pinned),
            step,
            &fixture(step),
            &[],
            &["check-and-repair"],
        )
        .passes(step);
    }
    tree.check_lacking(Some("51"), step, &fixture(step), &[], &["check-and-repair"])
        .names("publish-results: input-missing: check-and-repair");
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
        .names_own_output("check-and-repair: generated-value-seen: eastus");
}

/// A short generated value inside a longer identifier, here `18` in a GUID, isn't a copy of it.
pub(crate) fn generated_value_inside_an_identifier_passes() {
    let tree = Tree::new("generated-inside");
    let mut evaluation = fixture("check-and-repair");
    evaluation["generated"][0]["value"] = json!("18");
    let mut scenarios = fixture("write-and-validate-scenarios");
    scenarios["scenarios"][0]["case"]["initial_state"] =
        json!("The job runs task D9BAFED4-0B18-4F58-968D-86655B4D2CE9.");
    tree.check_with(
        "check-and-repair",
        &evaluation,
        &[("write-and-validate-scenarios", &scenarios)],
    )
    .passes("check-and-repair");
}

/// A generated value is seen when a scenario field holds it, as a string or a number, or a longer
/// string holds it as a whole token.
pub(crate) fn generated_value_copied_into_a_scenario_fails() {
    let tree = Tree::new("generated-copied");
    let mut evaluation = fixture("check-and-repair");
    evaluation["generated"][0]["value"] = json!("18");
    for copy in [
        json!("18"),
        json!(18),
        json!("The script exits with code 18."),
        json!("D9BAFED4-0B18-4F58 exits 18"),
    ] {
        let mut scenarios = fixture("write-and-validate-scenarios");
        scenarios["scenarios"][0]["case"]["initial_state"] = copy;
        tree.check_with(
            "check-and-repair",
            &evaluation,
            &[("write-and-validate-scenarios", &scenarios)],
        )
        .names_own_output("check-and-repair: generated-value-seen: 18");
    }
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

/// The published result records the transport inventory discovery recorded, so the next update
/// run compares against what this build analyzed. A run pinned to a workflow from before
/// contract 15 passes publication no discovery and publishes no inventory.
pub(crate) fn published_transports_match_discovery() {
    let tree = Tree::new("published-transports");
    let step = "publish-results";
    tree.check(step, &fixture(step)).passes(step);

    let mut missing = fixture(step);
    missing.as_object_mut().unwrap().remove("transports");
    let checked = tree.check(step, &missing);
    checked.names("publish-results: transports-mismatch: ");
    tree.check_under(Some("5"), step, &missing, &[])
        .passes(step);
    tree.check_lacking(Some("14"), step, &missing, &[], &["discover-behavior"])
        .passes(step);
    tree.check_lacking(
        Some("15"),
        step,
        &fixture(step),
        &[],
        &["discover-behavior"],
    )
    .names("publish-results: input-missing: discover-behavior");

    let mut moved = fixture(step);
    moved["transports"][0]["transports"][0]["ports"] = json!([8443]);
    tree.check(step, &moved)
        .names("publish-results: transports-mismatch: ");
}

/// The published inventory lists each published client exactly once, so the next update run
/// accepts it as its tested inventory.
pub(crate) fn published_inventory_lists_each_client_once() {
    let tree = Tree::new("published-inventory-clients");
    let step = "publish-results";
    let mut repeated = fixture(step);
    let entry = repeated["transports"][0].clone();
    repeated["transports"].as_array_mut().unwrap().push(entry);
    tree.check(step, &repeated).names(
        "publish-results: transport-inventory-duplicate: published azure-mgmt-resource 23.1.1",
    );

    let mut repeated_discovery = fixture("discover-behavior");
    let client = repeated_discovery["clients"][0].clone();
    repeated_discovery["clients"]
        .as_array_mut()
        .unwrap()
        .push(client);
    tree.check_with(
        step,
        &repeated,
        &[("discover-behavior", &repeated_discovery)],
    )
    .names("publish-results: transport-inventory-duplicate: published azure-mgmt-resource 23.1.1");

    // Discovery recorded client A twice and never client B, so publishing A and B would make B's
    // unverified inventory the next update's baseline.
    let second = json!({ "language": "Python", "package": "azure-identity", "version": "1.19.0" });
    let mut both = fixture(step);
    both["versions"]["clients"]
        .as_array_mut()
        .unwrap()
        .push(second.clone());
    let mut other = both["transports"][0].clone();
    other["client"] = second;
    both["transports"].as_array_mut().unwrap().push(other);
    let checked = tree.check_with(step, &both, &[("discover-behavior", &repeated_discovery)]);
    checked.names(
        "publish-results: transport-inventory-duplicate: discovered azure-mgmt-resource 23.1.1",
    );
    checked.names("publish-results: transports-mismatch: ");
}

/// A scenario id that the locked scenarios don't define is named in the build, the evaluation,
/// and the published result.
pub(crate) fn unknown_scenario_is_named() {
    let tree = Tree::new("unknown-scenario");
    let mut build = fixture("build-the-fake");
    let mut extra = scenario(&mut build, "rg-delete").clone();
    extra["id"] = json!("rg-move");
    build["scenarios"].as_array_mut().unwrap().push(extra);
    tree.check("build-the-fake", &build)
        .names("build-the-fake: unknown-scenario: rg-move");

    let mut evaluation = fixture("check-and-repair");
    evaluation["scenarios"][0]["id"] = json!("rg-move");
    tree.check("check-and-repair", &evaluation)
        .names("check-and-repair: unknown-scenario: rg-move");

    let mut result = fixture("publish-results");
    let mut outcome = result["outcomes"][0].clone();
    outcome["id"] = json!("rg-move");
    result["outcomes"].as_array_mut().unwrap().push(outcome);
    tree.check("publish-results", &result)
        .names("publish-results: unknown-scenario: rg-move");
}

/// The build accounts for every scenario.
pub(crate) fn build_lists_every_scenario() {
    let tree = Tree::new("scenario-missing");
    let mut build = fixture("build-the-fake");
    build["scenarios"]
        .as_array_mut()
        .unwrap()
        .retain(|entry| entry["id"] != "rg-list-follows-next-link");
    tree.check("build-the-fake", &build)
        .names("build-the-fake: scenario-missing: rg-list-follows-next-link");
}

/// A scenario that isn't locked isn't implemented.
pub(crate) fn unlocked_scenario_is_not_implemented() {
    let tree = Tree::new("unlocked-implemented");
    let mut build = fixture("build-the-fake");
    let entry = scenario(&mut build, "rg-created-vs-existing");
    entry["status"] = json!("implemented");
    entry["tests"] = json!(["services/resource-groups/tests/scenarios.rs::put_twice"]);
    tree.check("build-the-fake", &build)
        .names("build-the-fake: unlocked-implemented: rg-created-vs-existing");
}

/// An implemented scenario names the tests that exercise it.
pub(crate) fn implemented_scenario_is_tested() {
    let tree = Tree::new("untested");
    let mut build = fixture("build-the-fake");
    scenario(&mut build, "rg-delete")["tests"] = json!([]);
    tree.check("build-the-fake", &build)
        .names("build-the-fake: untested: rg-delete");
}

/// A package that didn't pass fails the build and the evaluation, naming its command.
pub(crate) fn failed_package_is_named() {
    let tree = Tree::new("package-failed");
    let mut build = fixture("build-the-fake");
    build["package"]["result"] = json!("failed");
    tree.check("build-the-fake", &build)
        .names("build-the-fake: package-failed: cargo test --locked -p resource-groups");

    let mut evaluation = fixture("check-and-repair");
    evaluation["package"]["result"] = json!("failed");
    tree.check("check-and-repair", &evaluation)
        .names("check-and-repair: package-failed: cargo test --locked -p resource-groups");
}

/// The evaluation runs every locked required scenario.
pub(crate) fn locked_required_scenario_is_evaluated() {
    let tree = Tree::new("scenario-unevaluated");
    let mut evaluation = fixture("check-and-repair");
    evaluation["scenarios"]
        .as_array_mut()
        .unwrap()
        .retain(|entry| entry["id"] != "rg-delete");
    tree.check("check-and-repair", &evaluation)
        .names("check-and-repair: scenario-unevaluated: rg-delete");
}

/// Each published outcome is the one acceptance reported, and keeps the scenario's required flag.
pub(crate) fn published_outcome_matches_acceptance() {
    let tree = Tree::new("outcome-mismatch");
    let mut result = fixture("publish-results");
    for outcome in result["outcomes"].as_array_mut().unwrap() {
        if outcome["id"] == "rg-delete" {
            outcome["outcome"] = json!("failed");
            outcome["level"] = json!("implemented");
        }
        if outcome["id"] == "rg-list-follows-next-link" {
            outcome["required"] = json!(false);
        }
    }
    let checked = tree.check("publish-results", &result);
    checked.names("publish-results: outcome-mismatch: rg-delete: published failed");
    checked.names("publish-results: outcome-mismatch: rg-list-follows-next-link: required");
}

/// Every scenario is reported or excluded.
pub(crate) fn every_scenario_is_reported() {
    let tree = Tree::new("scenario-unreported");
    let mut result = fixture("publish-results");
    result["outcomes"]
        .as_array_mut()
        .unwrap()
        .retain(|outcome| outcome["id"] != "rg-created-vs-existing");
    tree.check("publish-results", &result)
        .names("publish-results: scenario-unreported: rg-created-vs-existing");
}

/// The check identifies excluded scenarios still open against Azure, as well as extra IDs.
pub(crate) fn open_azure_validation_is_listed() {
    let tree = Tree::new("azure-validation-unreported");
    let mut result = fixture("publish-results");
    result["outcomes"]
        .as_array_mut()
        .unwrap()
        .retain(|entry| entry["id"] != "rg-delete");
    result["excluded"] = json!([{"id": "rg-delete", "reason": "Not in the offline suite."}]);
    tree.check("publish-results", &result)
        .passes("publish-results");

    let open = result["azure_validated_open"].as_array_mut().unwrap();
    open.retain(|id| id != "rg-delete");
    open.push(json!("not-a-scenario"));
    let checked = tree.check("publish-results", &result);
    checked.names(
        r#"publish-results: azure-validation-unreported: missing from azure_validated_open: "rg-delete""#,
    );
    checked.names(
        r#"publish-results: azure-validation-unreported: remove from azure_validated_open: "not-a-scenario""#,
    );
}

/// An invalid open ID is quoted on one line even when schema validation also rejects it.
pub(crate) fn malformed_open_azure_validation_id_is_escaped() {
    let tree = Tree::new("malformed-open-azure-validation-id");
    let mut result = fixture("publish-results");
    let open = result["azure_validated_open"].as_array_mut().unwrap();
    open.retain(|id| id != "rg-delete");
    open.push(json!("extra\nscenario"));

    let checked = tree.check("publish-results", &result);
    checked.names("publish-results: schema-invalid: ");
    let removal = r#"publish-results: azure-validation-unreported: remove from azure_validated_open: "extra\nscenario""#;
    assert!(
        checked.stderr.lines().any(|line| line == removal),
        "expected one escaped removal line in:\n{}",
        checked.stderr
    );
    checked.names(
        r#"publish-results: azure-validation-unreported: missing from azure_validated_open: "rg-delete""#,
    );
}

/// A scenario a recorded Azure run validated is published as Azure-validated.
pub(crate) fn earned_azure_validation_is_published() {
    let tree = Tree::new("azure-validation-misreported");
    let mut scenarios = fixture("write-and-validate-scenarios");
    let entry = scenario(&mut scenarios, "rg-delete");
    entry["validation"]["kind"] = json!("recorded");
    entry["azure_validated"] = json!(true);
    let mut result = fixture("publish-results");
    result["azure_validated_open"]
        .as_array_mut()
        .unwrap()
        .retain(|id| id != "rg-delete");
    tree.check_with(
        "publish-results",
        &result,
        &[("write-and-validate-scenarios", &scenarios)],
    )
    .names("publish-results: azure-validation-misreported: rg-delete");
}

/// A result that acceptance didn't accept is published with `gap` set.
pub(crate) fn rejected_acceptance_flags_a_gap() {
    let tree = Tree::new("gap-unflagged");
    let mut rejected = fixture("run-acceptance");
    rejected["accepted"] = json!(false);
    rejected["reasons"] = json!(["the released client timed out"]);
    tree.check_with(
        "publish-results",
        &fixture("publish-results"),
        &[("run-acceptance", &rejected)],
    )
    .names("publish-results: gap-unflagged: ");
}

/// A missing required property and output that isn't JSON are also about the evaluation's own
/// output, so under contract 48 they exit with status 4 too.
pub(crate) fn unreadable_evaluation_exits_4_from_contract_48() {
    let tree = Tree::new("own-output-unreadable");
    let mut bare = fixture("check-and-repair");
    bare.as_object_mut().unwrap().remove("seed");
    let missing = check_in_run_under("48", &tree, &bare, &pending());
    assert_eq!(missing.code, Some(4), "{}", missing.stderr);
    assert!(
        missing
            .stderr
            .contains("check-and-repair: evidence-missing: "),
        "{}",
        missing.stderr
    );
    check_in_run_under("42", &tree, &bare, &pending())
        .names("check-and-repair: evidence-missing: ");

    let output = tree.root.join("files").join("check-and-repair.json");
    fs::write(&output, "{ \"commit\": ").unwrap();
    let unparsed = tree.prompts(&[
        "--workflow",
        WORKFLOW,
        "--step",
        "check-and-repair",
        "--output",
        output.to_str().unwrap(),
        "--contract",
        "48",
    ]);
    assert_eq!(unparsed.code, Some(4), "{}", unparsed.stderr);
    assert!(
        unparsed
            .stderr
            .contains("check-and-repair: output-not-json: "),
        "{}",
        unparsed.stderr
    );
}

/// From contract 48 a missing or invalid verdict is left to the schema, so the findings are all
/// about the evaluation's own output and exit 4. A valid verdict that isn't `passed`, even beside
/// such a finding, names a defect in the build and exits 1; under contract 42 a missing verdict
/// still fails as the build's.
pub(crate) fn unreadable_verdicts_exit_4_from_contract_48() {
    let tree = Tree::new("own-output-verdicts");
    let evaluation = evaluated(&tree, DURING);
    let with = |edit: &dyn Fn(&mut Value)| {
        let mut changed = evaluation.clone();
        edit(&mut changed);
        changed
    };
    let own = [
        with(&|value| {
            value["package"].as_object_mut().unwrap().remove("result");
        }),
        with(&|value| value["package"]["result"] = json!("bogus")),
        with(&|value| {
            value["scenarios"][0]
                .as_object_mut()
                .unwrap()
                .remove("result");
        }),
        with(&|value| value["scenarios"][0]["result"] = json!("bogus")),
    ];
    for changed in &own {
        let checked = check_in_run_under("48", &tree, changed, &pending());
        assert_eq!(checked.code, Some(4), "{changed}\n{}", checked.stderr);
        assert!(!checked.stderr.contains("-failed: "), "{}", checked.stderr);
    }

    let mut skipped = with(&|value| value["scenarios"][0]["result"] = json!("skipped"));
    skipped["seed"] = json!("not hexadecimal");
    let mixed = check_in_run_under("48", &tree, &skipped, &pending());
    mixed.names("check-and-repair: scenario-failed: ");
    let mut failed = with(&|value| value["package"]["result"] = json!("failed"));
    failed.as_object_mut().unwrap().remove("seed");
    check_in_run_under("48", &tree, &failed, &pending())
        .names("check-and-repair: package-failed: ");

    check_in_run_under("42", &tree, &own[0], &pending())
        .names("check-and-repair: package-failed: ");
    check_in_run_under("42", &tree, &own[2], &pending())
        .names("check-and-repair: scenario-failed: ");
}
