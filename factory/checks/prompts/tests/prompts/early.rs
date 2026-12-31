//! Scope, discovery, and scenario outputs: what the first three steps must show.
use crate::{
    owned::{commit, git},
    support::{
        BEFORE_CLIENT_ROUTE, CLIENT_ROUTE, ROUTING, Tree, WORKFLOW, authorized, both_scope,
        fixture, inputs_of, official_scope, scenario,
    },
};
use serde_json::{Value, json};
use std::fs;

const STEPS: &[&str] = &[
    "select-scope",
    "discover-behavior",
    "write-and-validate-scenarios",
    "build-protocol-crates",
    "build-the-fake",
    "check-and-repair",
    "run-acceptance",
    "write-service-docs",
    "replay-demonstrations",
    "publish-results",
];

/// Each step's fixture output passes with the fixture inputs it reads. The references input
/// authorizes no reference run, so this is also the path where scenarios lock from the
/// contract and Azure validation stays open.
pub(crate) fn every_step_fixture_passes() {
    let tree = Tree::new("pass");
    for step in STEPS {
        let mut output = fixture(step);
        // The crate step's check reads the service worktree, so the copy is a Git repository at
        // the commit the step returns.
        // It also verifies the start, on the unchanged all-HTTP path too, so the workflow's
        // target base is passed, and a check without one fails.
        if *step == "build-protocol-crates" {
            git(&tree.work(), &["init", "--quiet"]);
            let head = commit(&tree.work(), "Base");
            output["base"] = json!(head);
            output["commit"] = json!(head);
            let target = json!(head);
            // Returning the start unchanged takes discovery that shows every operation uses HTTP.
            let discovery = fixture("discover-behavior");
            let inputs = [("discover-behavior", &discovery), ("target-base", &target)];
            tree.check_with(step, &output, &inputs).passes(step);
            // Only a new target base fixes these findings, so the check exits 5 and names the
            // input on standard output.
            let unknown = json!("refs/heads/no-such-branch");
            let inputs = [("discover-behavior", &discovery), ("target-base", &unknown)];
            for checked in [
                tree.check_with(step, &output, &inputs),
                tree.check(step, &output),
            ] {
                assert_eq!(checked.code, Some(5), "{}", checked.stderr);
                assert!(
                    checked
                        .stderr
                        .starts_with(&format!("{step}: target-base-unresolved: ")),
                    "{}",
                    checked.stderr
                );
                assert_eq!(checked.stderr.lines().count(), 1, "{}", checked.stderr);
                assert_eq!(checked.stdout, "target-base\n");
            }
            // Before contract 53 the step lists its protocols in `crates`.
            let mut legacy = output.clone();
            legacy["crates"] = legacy["protocols"].take();
            legacy.as_object_mut().unwrap().remove("protocols");
            let checked = tree.check_lacking(
                Some("12"),
                step,
                &legacy,
                &[("target-base", &target)],
                &["discover-behavior"],
            );
            checked.names(&format!("{step}: discovery-missing: "));
            assert_eq!(checked.stderr.lines().count(), 1, "{}", checked.stderr);
            for malformed in [
                json!({ "contract": {} }),
                json!({ "contract": { "operations": "none" } }),
                json!({ "contract": { "operations": ["HEAD /"] } }),
            ] {
                let inputs = [("discover-behavior", &malformed), ("target-base", &target)];
                let checked = tree.check_with(step, &output, &inputs);
                checked.names(&format!("{step}: discovery-missing: "));
                assert_eq!(checked.stderr.lines().count(), 1, "{}", checked.stderr);
            }
            continue;
        }
        tree.check(step, &output).passes(step);
    }
}

/// Scope accepts a published compact prerelease without changing the existing version rules.
pub(crate) fn scope_client_version_accepts_compact_prerelease() {
    let tree = Tree::new("scope-client-version");
    let step = "select-scope";
    let mut scope = fixture(step);

    scope["clients"][0]["version"] = json!("2.0.0-preview.4");
    tree.check(step, &scope).passes(step);

    for version in [json!("1.0.0b"), json!(123)] {
        scope["clients"][0]["version"] = version;
        let checked = tree.check(step, &scope);
        checked.names("select-scope: schema-invalid: /clients/0/version: ");
        assert_eq!(checked.stderr.lines().count(), 1, "{}", checked.stderr);
    }

    scope["clients"][0]["version"] = json!("1.0.0b1");
    tree.check(step, &scope).passes(step);
}

/// A discovery dependency accepts the same compact prerelease a client version does, and the
/// separated form still passes.
pub(crate) fn discovery_dependency_version_accepts_compact_prerelease() {
    let tree = Tree::new("discovery-dependency-version");
    let step = "discover-behavior";
    let mut discovery = fixture(step);

    for version in ["1.10.0-b1", "1.10.0b1", "1.10.0rc2"] {
        discovery["clients"][0]["dependencies"][0]["version"] = json!(version);
        tree.check(step, &discovery).passes(step);
    }

    for version in [json!("1.10.0b"), json!("1.10"), json!(110)] {
        discovery["clients"][0]["dependencies"][0]["version"] = version;
        let checked = tree.check(step, &discovery);
        checked.names("discover-behavior: schema-invalid: /clients/0/dependencies/0/version: ");
        assert_eq!(checked.stderr.lines().count(), 1, "{}", checked.stderr);
    }
}

pub(crate) fn usage_errors_exit_2() {
    let tree = Tree::new("usage");
    let unknown = tree.check("no-such-step", &json!({}));
    assert_eq!(unknown.code, Some(2), "{}", unknown.stderr);
    assert!(
        unknown.stderr.contains("no-such-step"),
        "{}",
        unknown.stderr
    );
    let missing = tree.prompts(&[
        "--workflow",
        WORKFLOW,
        "--step",
        "select-scope",
        "--output",
        "missing.json",
    ]);
    assert_eq!(missing.code, Some(2), "{}", missing.stderr);
    let bare = tree.prompts(&[]);
    assert_eq!(bare.code, Some(2), "{}", bare.stderr);
    let misplaced = tree.prompts(&["--service-links", "docs/services", "--before-build"]);
    assert_eq!(misplaced.code, Some(2), "{}", misplaced.stderr);
    let message = "`--before-build` doesn't apply here";
    assert!(misplaced.stderr.contains(message), "{}", misplaced.stderr);
}

/// An experience served by a Microsoft emulator or local runtime routes the whole build to
/// official integration, and the route needs that experience on record.
pub(crate) fn official_runtime_routes_to_integration() {
    let tree = Tree::new("official");
    let mut scope = fixture("select-scope");
    scope["experiences"][0]["choice"] = json!("official");
    tree.check("select-scope", &scope)
        .names("select-scope: official-unrouted: ");

    let mut routed = official_scope("local-runtime");
    routed["outcome"] = json!("official");
    routed["integrate_only"] = json!(true);
    tree.check("select-scope", &routed)
        .names("select-scope: official-unrecorded: ");
}

/// A build request naming `outcome` on its own line.
fn request(outcome: &str) -> Value {
    json!(format!(
        "Azure Resource Manager resource groups\n\nOutcome: {outcome}\n"
    ))
}

/// For an official emulator, the scope records the outcome the request names and sets the flag
/// that routes the build: `official` to official integration alone, `both` to official
/// integration and then the double, and `double` to the double. A double serves every
/// experience, so under `both` and `double` no experience is left to the emulator alone.
pub(crate) fn emulator_takes_the_requested_outcome() {
    let tree = Tree::new("outcome-routes");
    let check = |scope: &Value, outcome: &str| {
        tree.check_with("select-scope", scope, &[("service", &request(outcome))])
    };
    let mut official = official_scope("emulator");
    official["experiences"][0]["choice"] = json!("official");
    official["outcome"] = json!("official");
    official["integrate_only"] = json!(true);
    check(&official, "official").passes("select-scope");
    check(&official, "`both`").names("select-scope: outcome-mismatch: outcome must be `both`");

    let mut both = official_scope("emulator");
    both["outcome"] = json!("both");
    both["integrate_then_build"] = json!(true);
    both["integrate_only"] = json!(false);
    check(&both, "both").passes("select-scope");
    both["integrate_then_build"] = json!(false);
    check(&both, "both").names("select-scope: outcome-flag: integrate_then_build must be true");
    both["integrate_then_build"] = json!(true);
    both["experiences"][0]["choice"] = json!("official");
    check(&both, "both").names("select-scope: official-doubled: ");

    let mut double = official_scope("emulator");
    double["outcome"] = json!("double");
    check(&double, "double").passes("select-scope");
    let mut served = double.clone();
    served["experiences"][0]["choice"] = json!("official");
    check(&served, "double").names("select-scope: official-doubled: ");
    double["official"].as_object_mut().unwrap().remove("kind");
    check(&double, "double").names("select-scope: official-kind: ");
}

/// A request that names no outcome the service can take holds the run at scope selection with a
/// block that names the `service` input and the `Outcome:` lines that clear it, each read
/// whole as the request reads it, and no line for an outcome the service can't take, and only
/// then:
/// an official emulator without an outcome, a local runtime asked for a double, a service
/// without an official implementation asked for an integration, or a request whose `Outcome:`
/// lines name a value that isn't an outcome or two different outcomes.
pub(crate) fn missing_outcome_holds_the_run() {
    let tree = Tree::new("outcome-held");
    let check = |scope: &Value, service: &Value| {
        tree.check_with("select-scope", scope, &[("service", service)])
    };
    let plain = fixture("service");
    let emulator = official_scope("emulator");
    check(&emulator, &plain).names("select-scope: outcome-unheld: the request names no outcome");
    check(&emulator, &json!("Resource groups\nOutcome: emulator\n")).names(
        "select-scope: outcome-unheld: the request's `Outcome:` lines name `emulator`, which \
         isn't an outcome",
    );
    check(
        &emulator,
        &json!("Resource groups\nOutcome: official\nOutcome: double\n"),
    )
    .names(
        "select-scope: outcome-unheld: the request's `Outcome:` lines name both `official` and \
         `double`",
    );

    let mut held = emulator.clone();
    held["outcome_needed"] = json!(true);
    check(&held, &plain).names("select-scope: evidence-missing: /: ");
    held["block"] = json!({
        "cause": "The request names no outcome for a service with an official emulator.",
        "input": "service",
        "clears": "Add `Outcome: official`, `Outcome: double`, or `Outcome: both` to the request."
    });
    check(&held, &plain).passes("select-scope");
    check(&held, &request("double")).names("select-scope: outcome-unfounded: ");
    held["block"]["clears"] = json!("Add an `Outcome:` line to the request.");
    check(&held, &plain).names(
        "select-scope: outcome-unnamed: the request names no outcome for a service with an \
         official emulator, so block.clears must name the line a new request needs: \
         `Outcome: official`, `Outcome: double`, or `Outcome: both`",
    );
    held["block"]["clears"] =
        json!("Add `Outcome: official`, `Outcome: double-only`, or `Outcome: both`.");
    check(&held, &plain).names("select-scope: outcome-unnamed: ");
    held["block"]["clears"] =
        json!("Add `Outcome: official`, `Outcome: double`, or `Outcome: both`.");
    check(&held, &plain).passes("select-scope");
    held["outcome"] = json!("double");
    check(&held, &plain).names("select-scope: schema-invalid: /: ");

    let mut runtime = official_scope("local-runtime");
    runtime["experiences"][0]["choice"] = json!("official");
    check(&runtime, &plain).names("select-scope: outcome-mismatch: outcome must be `official`");
    check(&runtime, &request("both")).names("select-scope: outcome-unheld: ");
    runtime["outcome_needed"] = json!(true);
    runtime["block"] = json!({
        "cause": "The request names `both` for a local runtime, which the factory integrates.",
        "input": "service",
        "clears": "Use `Outcome: official` or `Outcome: both`."
    });
    check(&runtime, &request("both")).names(
        "select-scope: outcome-unusable: block.clears offers `Outcome: both`, which this \
         service can't take: ",
    );
    runtime["block"]["clears"] = json!("Use `Outcome: official/both`.");
    check(&runtime, &request("both")).names(
        "select-scope: outcome-unusable: block.clears offers `Outcome: official/both`, which \
         this service can't take: ",
    );
    runtime["block"]["clears"] = json!("Use `Outcome: official`.");
    check(&runtime, &request("both")).passes("select-scope");

    let unofficial = fixture("select-scope");
    check(&unofficial, &request("double")).passes("select-scope");
    check(&unofficial, &request("both")).names("select-scope: outcome-unheld: ");
    let conflicting = json!("Resource groups\nOutcome: official\nOutcome: both\n");
    check(&unofficial, &conflicting).names(
        "select-scope: outcome-unheld: the request's `Outcome:` lines name both `official` and \
         `both`, so outcome_needed must be true, with a block that names the `service` input \
         and clears with `Outcome: double`",
    );
    let mut unclear = unofficial.clone();
    unclear["outcome_needed"] = json!(true);
    unclear["block"] = json!({
        "cause": "The request's `Outcome:` lines name both `official` and `both`.",
        "input": "service",
        "clears": "Keep one `Outcome:` line in the request: `Outcome: double`."
    });
    check(&unclear, &conflicting).passes("select-scope");
}

/// Under the `both` outcome the double takes over each required scenario the official
/// implementation didn't pass, as a required scenario that isn't listed as unsupported, whose
/// case is the official result's case unchanged, so a scenario that reuses the ID with another
/// starting state, conditions, API version, action, expected result, comparison rules, kind, or
/// client takes nothing over. A taken-over case whose contract settles it locks like any other.
/// The published result carries the official result unchanged beside the double's. A run that
/// integrated nothing publishes no official result.
pub(crate) fn both_outcome_takes_over_and_reports_the_official_side() {
    let tree = Tree::new("outcome-takeover");
    let scope = both_scope();
    let official = fixture("integrate-before-double");
    let step = "write-and-validate-scenarios";
    let scenarios = fixture(step);
    let check = |scenarios: &Value, official: &Value| {
        tree.check_with(
            step,
            scenarios,
            &[
                ("select-scope", &scope),
                ("integrate-before-double", official),
            ],
        )
    };
    check(&scenarios, &official).passes(step);
    tree.check_with(step, &scenarios, &[("select-scope", &scope)])
        .names("write-and-validate-scenarios: official-result-missing: ");
    let mut optional = scenarios.clone();
    scenario(&mut optional, "rg-delete")["required"] = json!(false);
    check(&optional, &official)
        .names("write-and-validate-scenarios: takeover-missing: rg-delete: ");
    let mut unlocked = scenarios.clone();
    scenario(&mut unlocked, "rg-delete")["locked"] = json!(false);
    let refused = check(&unlocked, &official);
    refused.names("write-and-validate-scenarios: lock-mismatch: rg-delete: ");
    assert!(
        !refused.stderr.contains("takeover-missing"),
        "{}",
        refused.stderr
    );
    let mut listed = scenarios.clone();
    listed["unsupported"].as_array_mut().unwrap().push(json!({
        "item": "rg-delete",
        "reason": "The double doesn't delete resource groups.",
        "sources": ["https://learn.microsoft.com/example"]
    }));
    check(&listed, &official).names("write-and-validate-scenarios: takeover-missing: rg-delete: ");
    let changes = [
        (
            "initial_state",
            json!("No resource group with the test's name exists."),
        ),
        ("conditions", json!("The subscription is read-only.")),
        ("api_version", json!("2021-04-01")),
        ("action", json!("check_existence(resource_group_name).")),
        (
            "expected_result",
            json!("The resource group stays, and check_existence returns True."),
        ),
        ("comparison_rules", json!("Compare only the DELETE status.")),
        ("kind", json!("negative")),
        (
            "client",
            json!({ "name": "azure-mgmt-resource", "version": "23.0.0" }),
        ),
    ];
    for (key, value) in changes {
        let mut other = official.clone();
        assert_ne!(other["cases"][0][key], value, "{key}");
        other["cases"][0][key] = value;
        check(&scenarios, &other)
            .names("write-and-validate-scenarios: takeover-missing: rg-delete: ");
    }

    let step = "publish-results";
    let mut published = fixture(step);
    let reported =
        |result: &Value| tree.check_with(step, result, &[("integrate-before-double", &official)]);
    reported(&published).names("publish-results: official-unreported: ");
    published["official"] = official.clone();
    reported(&published).passes(step);
    tree.check(step, &published)
        .names("publish-results: official-unfounded: ");
    published["official"]["passed"] = json!(2);
    reported(&published).names("publish-results: official-unreported: ");
}

/// The build can't implement case `rg-delete`, which `scenarios` keep open in `row`, and passes
/// when it reports the case as not implemented, with its reason and the source at `location`.
fn leaves_out_the_open_case(tree: &Tree, scenarios: &Value, row: &str, location: &Value) {
    let mut build = fixture("build-the-fake");
    let expected = scenarios["scenarios"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["case"]["id"] == "rg-delete")
        .unwrap()["case"]["expected_result"]
        .clone();
    scenario(&mut build, "rg-delete")["expected_result"] = expected;
    let given = [("write-and-validate-scenarios", scenarios)];
    tree.check_with("build-the-fake", &build, &given)
        .names("build-the-fake: unlocked-implemented: rg-delete");
    let entry = scenario(&mut build, "rg-delete");
    entry["status"] = json!("not-implemented");
    entry["tests"] = json!([]);
    entry["reason"] = json!(format!("Open in the scenarios: {row}."));
    entry["sources"] = json!([location]);
    let checked = tree.check_with("build-the-fake", &build, &given);
    assert_eq!(checked.code, Some(0), "{row}: {}", checked.stderr);
}

/// Under the `both` outcome a taken-over case locks only when its expected result is settled.
/// While its authorized reference run is pending it stays unchanged and unlocked, and the run
/// holds. When that run didn't pass it, the sources disagree, or the official case's expected
/// result is itself a question that no passing reference run answers, it stays open, with the
/// question as its only change. Each still counts as taken over, and the build leaves each out
/// and reports it with its reason. A question in place of the expected result takes nothing over
/// under any validation but `open`.
pub(crate) fn both_outcome_takes_over_an_unsettled_case_unlocked() {
    let tree = Tree::new("outcome-unsettled");
    let scope = both_scope();
    let official = fixture("integrate-before-double");
    let step = "write-and-validate-scenarios";
    let location = official["cases"][0]["source"]["location"].clone();
    let question = |status: &str| {
        let mut question = json!({ "status": status, "investigation": "rg-delete-poller" });
        if status == "disputed" {
            let other = &fixture(step)["scenarios"][0]["case"]["source"];
            question["conflicting_sources"] = json!([other]);
        }
        question
    };
    let open = |question: Value, reason: &str| {
        let mut scenarios = fixture(step);
        let entry = scenario(&mut scenarios, "rg-delete");
        entry["case"]["expected_result"] = question;
        entry["validation"] =
            json!({ "kind": "open", "investigation": "rg-delete-poller", "reason": reason });
        entry["locked"] = json!(false);
        scenarios
    };
    let mut pending = fixture(step);
    pending["awaiting_reference"] = json!(true);
    let entry = scenario(&mut pending, "rg-delete");
    entry["validation"] =
        json!({ "kind": "awaiting-reference", "authorization": "rg-reference-1" });
    entry["locked"] = json!(false);
    let mut ran = authorized("rg-delete");
    ran["authorizations"][0]["result"] = json!({
        "run_id": "rg-reference-run-1",
        "executed_on": "2026-12-14",
        "artifact": "runs/rg-reference/result.json",
        "passed": []
    });
    let mut asked = official.clone();
    asked["cases"][0]["expected_result"] = question("undetermined");
    let failed = open(
        question("undetermined"),
        "The reference run didn't pass the case.",
    );
    let mut moved = failed.clone();
    let action = json!("check_existence(resource_group_name).");
    scenario(&mut moved, "rg-delete")["case"]["action"] = action;
    let mut unopened = failed.clone();
    unopened["awaiting_reference"] = json!(true);
    scenario(&mut unopened, "rg-delete")["validation"] =
        json!({ "kind": "awaiting-reference", "authorization": "rg-reference-1" });
    let rows = [
        ("pending", authorized("rg-delete"), &official, pending),
        ("failed reference", ran.clone(), &official, failed),
        (
            "disputed",
            fixture("references"),
            &official,
            open(question("disputed"), "The sources disagree."),
        ),
        (
            "official question",
            fixture("references"),
            &asked,
            open(question("undetermined"), "The official case is open."),
        ),
    ];
    for (row, references, official, scenarios) in rows {
        let checked = tree.check_with(
            step,
            &scenarios,
            &[
                ("references", &references),
                ("select-scope", &scope),
                ("integrate-before-double", official),
            ],
        );
        assert_eq!(checked.code, Some(0), "{row}: {}", checked.stderr);
        leaves_out_the_open_case(&tree, &scenarios, row, &location);
    }
    tree.check_with(
        step,
        &moved,
        &[
            ("references", &ran),
            ("select-scope", &scope),
            ("integrate-before-double", &official),
        ],
    )
    .names("write-and-validate-scenarios: takeover-missing: rg-delete: ");
    tree.check_with(
        step,
        &unopened,
        &[
            ("references", &authorized("rg-delete")),
            ("select-scope", &scope),
            ("integrate-before-double", &official),
        ],
    )
    .names("write-and-validate-scenarios: takeover-missing: rg-delete: ");
}

/// The references input whose authorized run `rg-reference-1` passed `rg-delete`, recording
/// `answer` as the expected result it observed, or no answer.
fn passing_reference(answer: Option<&Value>) -> Value {
    let mut references = authorized("rg-delete");
    references["authorizations"][0]["result"] = json!({
        "run_id": "rg-reference-run-1",
        "executed_on": "2026-12-14",
        "artifact": "runs/rg-reference/result.json",
        "passed": ["rg-delete"]
    });
    if let Some(answer) = answer {
        references["authorizations"][0]["result"]["answers"] =
            json!([{ "case": "rg-delete", "expected_result": answer }]);
    }
    references
}

/// An `azure` validation citing the run [`passing_reference`] records.
fn azure_validation() -> Value {
    json!({
        "kind": "azure",
        "authorization": "rg-reference-1",
        "run_id": "rg-reference-run-1",
        "executed_on": "2026-12-14",
        "artifact": "runs/rg-reference/result.json"
    })
}

/// The scenarios fixture with `rg-delete` expecting `expected` under `validation`, locked and
/// Azure-validated exactly when the validation is `azure`.
fn written_with(expected: &Value, validation: &Value) -> Value {
    let mut scenarios = fixture("write-and-validate-scenarios");
    let entry = scenario(&mut scenarios, "rg-delete");
    let locks = validation["kind"] == "azure";
    entry["case"]["expected_result"] = expected.clone();
    entry["validation"] = validation.clone();
    entry["locked"] = json!(locks);
    entry["azure_validated"] = json!(locks);
    scenarios
}

/// Under the `both` outcome, when the official case's expected result is a question and an
/// authorized reference run passed the case, the scenarios settle the question with the answer
/// that run records for the case under `azure`, as the only change, or keep the question `open`
/// when the run records no answer. The pass alone never locks the question, an answer changes
/// nothing else, a settled official case doesn't open when the run's answer agrees with it, and a
/// failed run settles nothing.
pub(crate) fn both_outcome_settles_an_official_question_only_from_a_passing_reference() {
    let tree = Tree::new("outcome-question-reference");
    let scope = both_scope();
    let step = "write-and-validate-scenarios";
    let question = json!({ "status": "undetermined", "investigation": "rg-delete-poller" });
    let settled = fixture("integrate-before-double");
    let answer = settled["cases"][0]["expected_result"].clone();
    let mut asked = settled.clone();
    asked["cases"][0]["expected_result"] = question.clone();
    let passed = passing_reference(None);
    let answered = passing_reference(Some(&answer));
    let mut failed = passed.clone();
    failed["authorizations"][0]["result"]["passed"] = json!([]);
    let azure = azure_validation();
    let open = json!({
        "kind": "open",
        "investigation": "rg-delete-poller",
        "reason": "The passing reference run doesn't answer the question."
    });
    for (row, references, scenarios) in [
        ("answered", &answered, written_with(&answer, &azure)),
        ("unanswered", &passed, written_with(&question, &open)),
    ] {
        let inputs = [
            ("references", references),
            ("select-scope", &scope),
            ("integrate-before-double", &asked),
        ];
        let checked = tree.check_with(step, &scenarios, &inputs);
        assert_eq!(checked.code, Some(0), "{row}: {}", checked.stderr);
    }
    let mut more = written_with(&answer, &azure);
    let action = json!("check_existence(resource_group_name).");
    scenario(&mut more, "rg-delete")["case"]["action"] = action;
    let other = json!("Status 204 once the deletion completes.");
    let refused = [
        (
            "question-locked",
            &asked,
            &answered,
            written_with(&question, &azure),
        ),
        ("takeover-missing", &asked, &answered, more),
        (
            "takeover-missing",
            &settled,
            &answered,
            written_with(&other, &azure),
        ),
        (
            "validation-mismatch",
            &settled,
            &answered,
            written_with(&question, &open),
        ),
        (
            "validation-mismatch",
            &asked,
            &failed,
            written_with(&answer, &azure),
        ),
    ];
    for (defect, official, references, scenarios) in refused {
        let inputs = [
            ("references", references),
            ("select-scope", &scope),
            ("integrate-before-double", official),
        ];
        tree.check_with(step, &scenarios, &inputs)
            .names(&format!("{step}: {defect}: rg-delete: "));
    }
}

/// A reference run that passed a case but records no answer for it doesn't say what the case
/// expects. The case can't lock `azure` on the pass alone, whether the scenarios wrote it or took
/// it over from an official question, so any expected result in its place fails; it stays `open`
/// with its question.
pub(crate) fn a_passing_reference_without_an_answer_leaves_the_case_open() {
    let tree = Tree::new("reference-unanswered");
    let step = "write-and-validate-scenarios";
    let both = both_scope();
    let question = json!({ "status": "undetermined", "investigation": "rg-delete-poller" });
    let mut asked = fixture("integrate-before-double");
    asked["cases"][0]["expected_result"] = question.clone();
    let passed = passing_reference(None);
    let invented = json!("Status 202, then 404 once the deletion completes.");
    let open = json!({
        "kind": "open",
        "investigation": "rg-delete-poller",
        "reason": "The passing reference run records no answer for the case."
    });
    let own = [("references", &passed)];
    let taken = [
        ("references", &passed),
        ("select-scope", &both),
        ("integrate-before-double", &asked),
    ];
    let rows: [(&str, &[(&str, &Value)]); 2] = [("own case", &own), ("official question", &taken)];
    for (row, inputs) in rows {
        let locked = written_with(&invented, &azure_validation());
        tree.check_with(step, &locked, inputs)
            .names(&format!("{step}: validation-mismatch: rg-delete: "));
        let kept = written_with(&question, &open);
        let checked = tree.check_with(step, &kept, inputs);
        assert_eq!(checked.code, Some(0), "{row}: {}", checked.stderr);
    }
}

/// A run keeps the reference rule of the contract it started under. Before contract 22 a result
/// recorded no answers, so an `azure` validation that cites the authorized run that passed the
/// case passes, as it did when the run saved it; from contract 22 the case expects the answer
/// the run records, and with none recorded the same scenarios fail.
pub(crate) fn reference_answers_keep_their_contract() {
    let tree = Tree::new("reference-answers-contract");
    let step = "write-and-validate-scenarios";
    let passed = passing_reference(None);
    let mut recorded = fixture(step);
    let expected = scenario(&mut recorded, "rg-delete")["case"]["expected_result"].clone();
    let saved = written_with(&expected, &azure_validation());
    let inputs = [("references", &passed)];
    tree.check_under(Some("12"), step, &saved, &inputs)
        .passes(step);
    tree.check_under(Some(ROUTING), step, &saved, &inputs)
        .names(&format!("{step}: validation-mismatch: rg-delete: "));
}

/// An `azure` validation locks only the expected result the passing reference run records for
/// the case, and cites that run. Another result in its place fails, whether the scenarios wrote
/// the case or took it over from an official question, and so does a validation citing another
/// run. Under the `both` outcome, a settled official case the run's answer contradicts can't
/// change, so it stays `open` with its question.
pub(crate) fn azure_validation_locks_only_the_answer_the_reference_records() {
    let tree = Tree::new("reference-contradicted");
    let step = "write-and-validate-scenarios";
    let both = both_scope();
    let question = json!({ "status": "undetermined", "investigation": "rg-delete-poller" });
    let settled = fixture("integrate-before-double");
    let answer = settled["cases"][0]["expected_result"].clone();
    let mut asked = settled.clone();
    asked["cases"][0]["expected_result"] = question.clone();
    let other = json!("Status 204 once the deletion completes.");
    let mut contradicted = settled;
    contradicted["cases"][0]["expected_result"] = other.clone();
    let answered = passing_reference(Some(&answer));
    let azure = azure_validation();
    let mut elsewhere = azure.clone();
    elsewhere["run_id"] = json!("rg-reference-run-2");
    let open = json!({
        "kind": "open",
        "investigation": "rg-delete-poller",
        "reason": "The reference run's answer contradicts the official case."
    });
    let own = [("references", &answered)];
    let taken = |official| {
        [
            ("references", &answered),
            ("select-scope", &both),
            ("integrate-before-double", official),
        ]
    };
    let (asking, contradicting) = (taken(&asked), taken(&contradicted));
    let refused: [(&[(&str, &Value)], Value); 4] = [
        (&own, written_with(&other, &azure)),
        (&asking, written_with(&other, &azure)),
        (&own, written_with(&answer, &elsewhere)),
        (&contradicting, written_with(&other, &azure)),
    ];
    for (inputs, scenarios) in refused {
        tree.check_with(step, &scenarios, inputs)
            .names(&format!("{step}: validation-mismatch: rg-delete: "));
    }
    let accepts = |row: &str, inputs: &[(&str, &Value)], scenarios: &Value| {
        let checked = tree.check_with(step, scenarios, inputs);
        assert_eq!(checked.code, Some(0), "{row}: {}", checked.stderr);
    };
    accepts("own case", &own, &written_with(&answer, &azure));
    accepts("official question", &asking, &written_with(&answer, &azure));
    let kept = written_with(&question, &open);
    accepts("contradicted official case", &contradicting, &kept);
}

/// The authorization `id` covering `rg-delete`: its run `run` passed the case and records
/// `answer` for it, or no answer, or, without a run, it has no result yet.
fn reference_run(id: &str, run: Option<&str>, answer: Option<&Value>) -> Value {
    let mut entry = authorized("rg-delete")["authorizations"][0].clone();
    entry["id"] = json!(id);
    if let Some(run) = run {
        entry["result"] = json!({
            "run_id": run,
            "executed_on": "2026-12-14",
            "artifact": format!("runs/{run}/result.json"),
            "passed": ["rg-delete"]
        });
        if let Some(answer) = answer {
            entry["result"]["answers"] =
                json!([{ "case": "rg-delete", "expected_result": answer }]);
        }
    }
    entry
}

/// An `azure` validation citing the run of [`reference_run`] `id` with `run`.
fn citing(id: &str, run: &str) -> Value {
    json!({
        "kind": "azure",
        "authorization": id,
        "run_id": run,
        "executed_on": "2026-12-14",
        "artifact": format!("runs/{run}/result.json")
    })
}

/// A row of [`every_reference_run_counts_in_any_order`]: its name, the two authorizations, and
/// the scenarios the check accepts and refuses with them.
type Order<'a> = (&'a str, &'a Value, &'a Value, Vec<Value>, Vec<Value>);

/// The reference run `run` with `answer` recorded once more for `rg-delete`.
fn answered_again(mut run: Value, answer: &Value) -> Value {
    run["result"]["answers"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "case": "rg-delete", "expected_result": answer }));
    run
}

/// Checks each row's scenarios with its two authorizations listed in order and reversed.
fn check_in_both_orders(tree: &Tree, rows: Vec<Order<'_>>) {
    let step = "write-and-validate-scenarios";
    for (row, first, second, accepted, refused) in rows {
        for (order, listed) in [("in order", [first, second]), ("reversed", [second, first])] {
            let mut references = authorized("rg-delete");
            references["authorizations"] = json!(listed);
            let inputs = [("references", &references)];
            for mut scenarios in accepted.clone() {
                if scenarios["scenarios"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|entry| entry["validation"]["kind"] == "awaiting-reference")
                {
                    scenarios["awaiting_reference"] = json!(true);
                }
                let checked = tree.check_with(step, &scenarios, &inputs);
                assert_eq!(checked.code, Some(0), "{row}, {order}: {}", checked.stderr);
            }
            for scenarios in &refused {
                tree.check_with(step, scenarios, &inputs)
                    .names(&format!("{step}: validation-mismatch: rg-delete: "));
            }
        }
    }
}

/// Every authorized reference run counts, whatever order the references list them in. A
/// passing run that records no answer doesn't hide one that does: the recorded answer locks the
/// case `azure`, citing the run that records it. Every answer counts, also each of two that one
/// run records for the case: answers that differ, in one run or across runs, settle nothing, so
/// the case stays `open`, and the same answer twice is one answer. While no run settles the
/// case, an authorized run without a result holds it `awaiting-reference`, and the case may cite
/// any such run.
pub(crate) fn every_reference_run_counts_in_any_order() {
    let tree = Tree::new("reference-order");
    let answer = fixture("integrate-before-double")["cases"][0]["expected_result"].clone();
    let other = json!("Status 204 once the deletion completes.");
    let question = json!({ "status": "undetermined", "investigation": "rg-delete-poller" });
    let open = json!({
        "kind": "open",
        "investigation": "rg-delete-poller",
        "reason": "No reference run settles the case."
    });
    let awaiting = |id: &str| json!({ "kind": "awaiting-reference", "authorization": id });
    let silent = reference_run("rg-reference-1", Some("run-1"), None);
    let answered = reference_run("rg-reference-2", Some("run-2"), Some(&answer));
    let differing = reference_run("rg-reference-1", Some("run-1"), Some(&other));
    let pending = reference_run("rg-reference-1", None, None);
    let later = reference_run("rg-reference-2", None, None);
    let torn = answered_again(
        reference_run("rg-reference-1", Some("run-1"), Some(&answer)),
        &other,
    );
    let repeated = answered_again(
        reference_run("rg-reference-1", Some("run-1"), Some(&answer)),
        &answer,
    );
    let rows: Vec<Order<'_>> = vec![
        (
            "pass-only and answered",
            &silent,
            &answered,
            vec![written_with(&answer, &citing("rg-reference-2", "run-2"))],
            vec![
                written_with(&question, &open),
                written_with(&answer, &citing("rg-reference-1", "run-1")),
            ],
        ),
        (
            "differing answers",
            &differing,
            &answered,
            vec![written_with(&question, &open)],
            vec![
                written_with(&answer, &citing("rg-reference-2", "run-2")),
                written_with(&other, &citing("rg-reference-1", "run-1")),
            ],
        ),
        (
            "pending and answered",
            &pending,
            &answered,
            vec![written_with(&answer, &citing("rg-reference-2", "run-2"))],
            vec![written_with(&answer, &awaiting("rg-reference-1"))],
        ),
        (
            "pass-only and pending",
            &silent,
            &later,
            vec![written_with(&answer, &awaiting("rg-reference-2"))],
            vec![written_with(&question, &open)],
        ),
        (
            "two pending",
            &pending,
            &later,
            vec![
                written_with(&answer, &awaiting("rg-reference-1")),
                written_with(&answer, &awaiting("rg-reference-2")),
            ],
            vec![written_with(&question, &open)],
        ),
        (
            "one run with two answers, and answered",
            &torn,
            &answered,
            vec![written_with(&question, &open)],
            vec![
                written_with(&answer, &citing("rg-reference-2", "run-2")),
                written_with(&answer, &citing("rg-reference-1", "run-1")),
            ],
        ),
        (
            "one run with two answers, and pending",
            &torn,
            &later,
            vec![written_with(&question, &open)],
            vec![written_with(&answer, &awaiting("rg-reference-2"))],
        ),
        (
            "one run with the same answer twice, and pending",
            &repeated,
            &later,
            vec![written_with(&answer, &citing("rg-reference-1", "run-1"))],
            vec![
                written_with(&answer, &awaiting("rg-reference-2")),
                written_with(&question, &open),
            ],
        ),
    ];
    check_in_both_orders(&tree, rows);
}

/// Under the `both` outcome a case copied from the official result keeps the source that result
/// records for the same case ID, though discovery didn't read it. A source in neither place, or
/// the official source of another case, is still untraced.
pub(crate) fn both_outcome_keeps_the_official_source_of_a_copied_case() {
    let tree = Tree::new("outcome-official-source");
    let scope = both_scope();
    let step = "write-and-validate-scenarios";
    let unread = |name: &str| json!(format!("https://example.org/specification/{name}.json"));
    let mut official = fixture("integrate-before-double");
    official["cases"][0]["source"]["location"] = unread("official");
    let mut scenarios = fixture(step);
    scenario(&mut scenarios, "rg-delete")["case"] = official["cases"][0].clone();
    let check = |scenarios: &Value| {
        tree.check_with(
            step,
            scenarios,
            &[
                ("select-scope", &scope),
                ("integrate-before-double", &official),
            ],
        )
    };
    check(&scenarios).passes(step);
    let mut neither = scenarios.clone();
    scenario(&mut neither, "rg-delete")["case"]["source"]["location"] = unread("unread");
    check(&neither).names("write-and-validate-scenarios: untraced-source: rg-delete: ");
    let mut other = scenarios;
    scenario(&mut other, "rg-create-or-update")["case"]["source"]["location"] = unread("official");
    check(&other).names("write-and-validate-scenarios: untraced-source: rg-create-or-update: ");
}

pub(crate) fn missing_ambient_condition_is_named() {
    let tree = Tree::new("ambient-missing");
    let mut discovery = fixture("discover-behavior");
    discovery["ambient"]
        .as_object_mut()
        .unwrap()
        .remove("latency");
    tree.check("discover-behavior", &discovery)
        .names("discover-behavior: ambient-missing: latency");
}

/// The categories come from the design's conditions table, so a condition added there is
/// required of every discovery from then on.
pub(crate) fn ambient_conditions_come_from_the_design() {
    let tree = Tree::new("ambient-design");
    let doc = tree.work().join("docs/design/ambient-conditions.md");
    let text = fs::read_to_string(&doc).unwrap();
    let last = "| [Injected signals](#injected-signals) |";
    let at = text.find(last).unwrap();
    let end = at + text[at..].find('\n').unwrap() + 1;
    let row = "| [Power](#power) | Battery level | None | Environment |\n";
    fs::write(&doc, format!("{}{row}{}", &text[..end], &text[end..])).unwrap();
    tree.check("discover-behavior", &fixture("discover-behavior"))
        .names("discover-behavior: ambient-missing: power");
}

/// "No effect found" is a finding only with the locations searched.
pub(crate) fn unsourced_ambient_condition_fails() {
    let tree = Tree::new("ambient-unsourced");
    let mut discovery = fixture("discover-behavior");
    discovery["ambient"]["time"] = json!({
        "effect": "no effect found",
        "sources": ["Searched the documentation."]
    });
    tree.check("discover-behavior", &discovery)
        .names("discover-behavior: ambient-unsourced: time");
}

/// Each source is an `https://` URL or a path in the repository. A slash alone, as in "n/a",
/// or blank text locates nothing.
pub(crate) fn source_is_a_url_or_repository_path() {
    let tree = Tree::new("located");
    for bad in ["n/a", " ", "https://", "notes/unwritten.md"] {
        let mut discovery = fixture("discover-behavior");
        discovery["ambient"]["time"]["sources"] = json!([bad]);
        tree.check("discover-behavior", &discovery)
            .names("discover-behavior: ambient-unsourced: time");
    }
    for good in [
        "https://learn.microsoft.com/azure/azure-resource-manager/management/overview",
        "docs/design/ambient-conditions.md#time",
    ] {
        let mut discovery = fixture("discover-behavior");
        discovery["ambient"]["time"]["sources"] = json!([good]);
        tree.check("discover-behavior", &discovery)
            .passes("discover-behavior");
    }
}

/// Every source of a scope experience and of a discovered experience's findings is a location.
pub(crate) fn experience_source_is_located() {
    let tree = Tree::new("experience-located");
    let mut scope = fixture("select-scope");
    scope["experiences"][0]["sources"] = json!(["n/a"]);
    tree.check("select-scope", &scope)
        .names("select-scope: experience-unsourced: ");

    let mut discovery = fixture("discover-behavior");
    discovery["experiences"][0]["findings"][0]["sources"] = json!(["n/a"]);
    tree.check("discover-behavior", &discovery)
        .names("discover-behavior: experience-unsourced: ");
}

pub(crate) fn chosen_experience_must_be_discovered() {
    let tree = Tree::new("experience");
    let mut discovery = fixture("discover-behavior");
    discovery["experiences"] = json!([]);
    tree.check("discover-behavior", &discovery)
        .names("discover-behavior: experience-undiscovered: ");
}

/// A locked case's source is a location the discovery step read.
pub(crate) fn scenario_source_traces_to_discovery() {
    let tree = Tree::new("trace");
    let mut scenarios = fixture("write-and-validate-scenarios");
    scenario(&mut scenarios, "rg-delete")["case"]["source"]["location"] =
        json!("https://example.org/specification/unread.json");
    tree.check("write-and-validate-scenarios", &scenarios)
        .names("write-and-validate-scenarios: untraced-source: rg-delete");
}

/// A client file discovery cites with a query, such as `?plain=1#L42`, is the same file a
/// scenario cites without one, so the scenario's citation traces to discovery.
pub(crate) fn client_file_query_traces_to_discovery() {
    let tree = Tree::new("trace-query");
    let file = "v2022_09_01/operations/_operations.py";
    let discovery = fixture("discover-behavior").to_string();
    let discovery: Value =
        serde_json::from_str(&discovery.replace(file, &format!("{file}?plain=1"))).unwrap();
    tree.check("discover-behavior", &discovery)
        .passes("discover-behavior");
    let scenarios = fixture("write-and-validate-scenarios");
    assert!(scenarios.to_string().contains(&format!("{file}#L")));
    tree.check_with(
        "write-and-validate-scenarios",
        &scenarios,
        &[("discover-behavior", &discovery)],
    )
    .passes("write-and-validate-scenarios");
}

/// A call shape may cite a file at the root of its client's repository by a relative path with
/// no directory or extension, such as `send#L42`. Discovery accepts that citation, so a scenario
/// that cites the same file by its full URL traces to discovery.
pub(crate) fn root_level_client_file_traces_to_discovery() {
    let tree = Tree::new("trace-root-file");
    let mut discovery = fixture("discover-behavior");
    let client = &mut discovery["clients"][0];
    let file = format!(
        "{}/blob/{}/send#L42",
        client["repository"].as_str().unwrap(),
        client["commit"].as_str().unwrap()
    );
    client["call_shapes"][0]["source"] = json!("send#L42");
    tree.check("discover-behavior", &discovery)
        .passes("discover-behavior");
    let mut scenarios = fixture("write-and-validate-scenarios");
    scenario(&mut scenarios, "rg-delete")["case"]["source"]["location"] = json!(file);
    tree.check_with(
        "write-and-validate-scenarios",
        &scenarios,
        &[("discover-behavior", &discovery)],
    )
    .passes("write-and-validate-scenarios");
}

/// Only a repository file citation drops its query: documentation pages that differ by query are
/// different pages, so a scenario citing `?version=2` doesn't trace to a discovery that read only
/// `?version=1`, while a client file cited with `?plain=1` still names the file discovery read.
pub(crate) fn documentation_queries_stay_distinct() {
    let tree = Tree::new("trace-doc-query");
    let mut discovery = fixture("discover-behavior");
    discovery["clients"][0]["documentation"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "location": "https://docs.example.com/blob?version=1",
            "retrieved_on": "2026-12-11"
        }));
    tree.check("discover-behavior", &discovery)
        .passes("discover-behavior");
    let cite = |location: &str| {
        let mut scenarios = fixture("write-and-validate-scenarios");
        scenario(&mut scenarios, "rg-delete")["case"]["source"]["location"] = json!(location);
        tree.check_with(
            "write-and-validate-scenarios",
            &scenarios,
            &[("discover-behavior", &discovery)],
        )
    };
    cite("https://docs.example.com/blob?version=2")
        .names("write-and-validate-scenarios: untraced-source: rg-delete");
    cite("https://docs.example.com/blob?version=1").passes("write-and-validate-scenarios");
    let client = &discovery["clients"][0];
    cite(&format!(
        "{}/blob/{}/sdk/resources/azure-mgmt-resource/azure/mgmt/resource/resources/\
         v2022_09_01/operations/_operations.py?plain=1#L2264",
        client["repository"].as_str().unwrap(),
        client["commit"].as_str().unwrap()
    ))
    .passes("write-and-validate-scenarios");
}

/// A case runs through a client discovery analyzed. A raw-protocol case names the tool that
/// sends the request, at its exact version, and only a case whose source is a Learn page, which
/// documents raw HTTP use, can name curl without analysis. The scope selects curl here, so the
/// selected-client rule holds.
pub(crate) fn scenario_client_was_analyzed() {
    let tree = Tree::new("analyzed");
    let mut scope = fixture("select-scope");
    scope["clients"]
        .as_array_mut()
        .unwrap()
        .push(json!({"language": "Shell", "package": "curl", "version": "8.5.0"}));
    let selected = [("select-scope", &scope)];
    let mut other = fixture("write-and-validate-scenarios");
    scenario(&mut other, "rg-delete")["case"]["client"] =
        json!({"name": "azure-mgmt-resource", "version": "23.2.0"});
    tree.check("write-and-validate-scenarios", &other)
        .names("write-and-validate-scenarios: client-unanalyzed: rg-delete");

    let mut raw = fixture("write-and-validate-scenarios");
    scenario(&mut raw, "rg-delete")["case"]["client"] = json!({"name": "curl", "version": "8.5.0"});
    tree.check_with("write-and-validate-scenarios", &raw, &selected)
        .names("write-and-validate-scenarios: client-unanalyzed: rg-delete");

    let mut documented = fixture("write-and-validate-scenarios");
    let mut raw = scenario(&mut documented, "rg-create-or-update").clone();
    raw["case"]["id"] = json!("rg-create-raw");
    raw["case"]["client"] = json!({"name": "curl", "version": "8.5.0"});
    raw["case"]["source"]["location"] = json!(
        "https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/create-or-update?view=rest-resources-2021-04-01"
    );
    raw.as_object_mut().unwrap().remove("credential_form");
    documented["scenarios"].as_array_mut().unwrap().push(raw);
    tree.check_with("write-and-validate-scenarios", &documented, &selected)
        .passes("write-and-validate-scenarios");

    scenario(&mut documented, "rg-create-raw")["case"]["client"] =
        json!({"name": "azure-mgmt-resource", "version": "23.2.0"});
    tree.check("write-and-validate-scenarios", &documented)
        .names("write-and-validate-scenarios: client-unanalyzed: rg-create-raw");

    scenario(&mut documented, "rg-create-raw")["case"]["client"] =
        json!({"name": "azure-mgmt-resource", "version": "23.1.1"});
    scenario(&mut documented, "rg-create-raw")["credential_form"] =
        scenario(&mut documented, "rg-create-or-update")["credential_form"].clone();
    tree.check("write-and-validate-scenarios", &documented)
        .passes("write-and-validate-scenarios");
}

/// Acceptance runs only the released clients the scope selected, so a locked or required case
/// sends its request through one of them, at the selected version. A raw HTTP tool the scope
/// didn't select fails even with a Learn source, and so does an analyzed release of a selected
/// package at a version the scope didn't select. A case that is neither locked nor required
/// isn't run, so it can name another sender.
pub(crate) fn scenario_sender_was_selected() {
    let tree = Tree::new("selected");
    let step = "write-and-validate-scenarios";
    let mut curl = fixture(step);
    let mut raw = scenario(&mut curl, "rg-delete").clone();
    raw["case"]["id"] = json!("rg-delete-raw");
    raw["case"]["client"] = json!({"name": "curl", "version": "8.5.0"});
    raw["case"]["source"]["location"] = json!(
        "https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/create-or-update?view=rest-resources-2021-04-01"
    );
    raw.as_object_mut().unwrap().remove("credential_form");
    curl["scenarios"].as_array_mut().unwrap().push(raw);
    tree.check(step, &curl)
        .names("write-and-validate-scenarios: client-unselected: rg-delete-raw");

    let mut discovery = fixture("discover-behavior");
    let mut later = discovery["clients"][0].clone();
    later["client"]["version"] = json!("23.2.0");
    discovery["clients"].as_array_mut().unwrap().push(later);
    let mut unselected = fixture(step);
    scenario(&mut unselected, "rg-delete")["case"]["client"] =
        json!({"name": "azure-mgmt-resource", "version": "23.2.0"});
    let checked = tree.check_with(step, &unselected, &[("discover-behavior", &discovery)]);
    checked.names("write-and-validate-scenarios: client-unselected: rg-delete");
    assert!(
        !checked.stderr.contains("client-unanalyzed"),
        "{}",
        checked.stderr
    );

    let mut open = fixture(step);
    scenario(&mut open, "rg-created-vs-existing")["case"]["client"] =
        json!({"name": "azure-mgmt-resource", "version": "23.2.0"});
    tree.check_with(step, &open, &[("discover-behavior", &discovery)])
        .passes(step);
}

/// The selected-sender rule starts at contract 7. A run pinned to contract 6 revalidates the
/// scenarios it already accepted, so a raw HTTP case whose sender the scope didn't select still
/// passes there.
pub(crate) fn scenario_sender_rule_starts_at_contract_7() {
    let tree = Tree::new("selected-contract");
    let step = "write-and-validate-scenarios";
    let mut curl = fixture(step);
    let mut raw = scenario(&mut curl, "rg-delete").clone();
    raw["case"]["id"] = json!("rg-delete-raw");
    raw["case"]["client"] = json!({"name": "curl", "version": "8.5.0"});
    raw["case"]["source"]["location"] = json!(
        "https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/create-or-update?view=rest-resources-2021-04-01"
    );
    raw.as_object_mut().unwrap().remove("credential_form");
    curl["scenarios"].as_array_mut().unwrap().push(raw);
    tree.check_under(Some("6"), step, &curl, &[]).passes(step);
    tree.check_under(Some("7"), step, &curl, &[])
        .names("write-and-validate-scenarios: client-unselected: rg-delete-raw");
}

/// From contract 7 the scenarios check needs the scope, because the selected-sender rule reads
/// it: a missing `select-scope` input, or one the runner passes as `none`, fails as
/// `input-missing` instead of skipping the rule. Contract 6 checks without it, as before.
pub(crate) fn scenarios_need_the_scope_from_contract_7() {
    let tree = Tree::new("scope-required");
    let step = "write-and-validate-scenarios";
    let output = tree.write(step, &fixture(step));
    let references = tree.write("input-references", &fixture("references"));
    let discovery = tree.write("input-discover-behavior", &fixture("discover-behavior"));
    for contract in ["6", "7"] {
        for scope in [None, Some("none")] {
            let mut args = vec![
                "--workflow",
                WORKFLOW,
                "--step",
                step,
                "--output",
                output.to_str().unwrap(),
                "--contract",
                contract,
                "--input",
                "references",
                references.to_str().unwrap(),
                "--input",
                "discover-behavior",
                discovery.to_str().unwrap(),
            ];
            if let Some(scope) = scope {
                args.extend(["--input", "select-scope", scope]);
            }
            let checked = tree.prompts(&args);
            if contract == "6" {
                checked.passes(step);
            } else {
                checked.names("write-and-validate-scenarios: input-missing: select-scope");
            }
        }
    }
}

/// A locked or required scenario names the client release that sends its request, under any
/// contract. Only a case that is neither locked nor required can leave the client out.
pub(crate) fn locked_scenario_names_its_client() {
    let tree = Tree::new("client");
    let mut missing = fixture("write-and-validate-scenarios");
    scenario(&mut missing, "rg-delete")["case"]["client"] = json!(null);
    tree.check("write-and-validate-scenarios", &missing)
        .names("write-and-validate-scenarios: client-missing: rg-delete");
    tree.check_pinned("write-and-validate-scenarios", &missing, &[])
        .names("write-and-validate-scenarios: client-missing: rg-delete");

    let mut required = fixture("write-and-validate-scenarios");
    let entry = scenario(&mut required, "rg-created-vs-existing");
    entry["required"] = json!(true);
    entry["case"]["client"] = json!(null);
    tree.check("write-and-validate-scenarios", &required)
        .names("write-and-validate-scenarios: client-missing: rg-created-vs-existing: the case is required, so it needs the client release that sends its request");

    let mut open = fixture("write-and-validate-scenarios");
    scenario(&mut open, "rg-created-vs-existing")["case"]["client"] = json!(null);
    tree.check("write-and-validate-scenarios", &open)
        .passes("write-and-validate-scenarios");

    // A raw-protocol case names the tool that sends the request, at its exact version, and the
    // scope selects that tool. The tool sends no form a pinned client library builds, so the
    // case names none, and the library's own case still covers the operation's forms.
    let mut scope = fixture("select-scope");
    scope["clients"]
        .as_array_mut()
        .unwrap()
        .push(json!({"language": "Shell", "package": "curl", "version": "8.5.0"}));
    let mut curl = fixture("write-and-validate-scenarios");
    let mut raw = scenario(&mut curl, "rg-delete").clone();
    raw["case"]["id"] = json!("rg-delete-raw");
    raw["case"]["client"] = json!({"name": "curl", "version": "8.5.0"});
    raw["case"]["source"]["location"] = json!(
        "https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/create-or-update?view=rest-resources-2021-04-01"
    );
    raw.as_object_mut().unwrap().remove("credential_form");
    curl["scenarios"].as_array_mut().unwrap().push(raw);
    tree.check_with(
        "write-and-validate-scenarios",
        &curl,
        &[("select-scope", &scope)],
    )
    .passes("write-and-validate-scenarios");
}

/// Without a reference authorization the scenarios lock from the contract and the run goes on;
/// claiming to wait for a reference that nobody authorized is a defect, not a hold.
pub(crate) fn no_reference_authorization_never_holds() {
    let tree = Tree::new("no-reference");
    let references = fixture("references");
    assert_eq!(references["authorizations"], json!([]));
    let passing = fixture("write-and-validate-scenarios");
    assert_eq!(passing["awaiting_reference"], json!(false));
    tree.check("write-and-validate-scenarios", &passing)
        .passes("write-and-validate-scenarios");

    let mut held = fixture("write-and-validate-scenarios");
    held["awaiting_reference"] = json!(true);
    tree.check("write-and-validate-scenarios", &held)
        .names("write-and-validate-scenarios: hold-mismatch: ");

    let mut claimed = fixture("write-and-validate-scenarios");
    scenario(&mut claimed, "rg-delete")["azure_validated"] = json!(true);
    tree.check("write-and-validate-scenarios", &claimed)
        .names("write-and-validate-scenarios: azure-validated-mismatch: rg-delete");
}

/// An authorized reference run without a result means the case waits for it: locking it from
/// the contract instead fails, and the waiting output passes with the hold flag set.
pub(crate) fn unrun_authorization_holds_instead_of_locking() {
    let tree = Tree::new("unrun");
    let references = authorized("rg-delete");
    let locked = fixture("write-and-validate-scenarios");
    tree.check_with(
        "write-and-validate-scenarios",
        &locked,
        &[("references", &references)],
    )
    .names("write-and-validate-scenarios: validation-mismatch: rg-delete");

    let mut waiting = fixture("write-and-validate-scenarios");
    waiting["awaiting_reference"] = json!(true);
    let entry = scenario(&mut waiting, "rg-delete");
    entry["validation"] =
        json!({ "kind": "awaiting-reference", "authorization": "rg-reference-1" });
    entry["locked"] = json!(false);
    tree.check_with(
        "write-and-validate-scenarios",
        &waiting,
        &[("references", &references)],
    )
    .passes("write-and-validate-scenarios");
}

/// Output that isn't JSON is reported as such, before any other rule.
pub(crate) fn output_not_json_is_named() {
    let tree = Tree::new("output-not-json");
    let output = tree.root.join("files").join("select-scope.json");
    fs::write(&output, "{ \"service\": ").unwrap();
    tree.prompts(&[
        "--workflow",
        WORKFLOW,
        "--step",
        "select-scope",
        "--output",
        output.to_str().unwrap(),
    ])
    .names("select-scope: output-not-json: ");
}

/// An input that isn't JSON is named, and the output is still checked.
pub(crate) fn input_not_json_is_named() {
    let tree = Tree::new("input-not-json");
    let output = tree.write("discover-behavior", &fixture("discover-behavior"));
    let input = tree.root.join("files").join("input-select-scope.json");
    fs::write(&input, "not JSON").unwrap();
    tree.prompts(&[
        "--workflow",
        WORKFLOW,
        "--step",
        "discover-behavior",
        "--output",
        output.to_str().unwrap(),
        "--input",
        "select-scope",
        input.to_str().unwrap(),
    ])
    .names("discover-behavior: input-not-json: select-scope: ");
}

/// Every number in an output reads exactly, because the rules that compare values would take
/// two numbers that differ only past 64-bit precision for one. A published `official` whose
/// count differs from the official result's only there is refused; counts the check reads
/// exactly, up to the largest 64-bit integer, are compared as written. The default parse is
/// approximate, so a long decimal can read one unit off in its last place; the value it reads
/// as, or the number as a string, isn't refused as inexact.
pub(crate) fn a_number_the_check_cant_read_exactly_is_refused() {
    let tree = Tree::new("inexact-number");
    let step = "publish-results";
    let check = |official_count: &str, published_count: &str| {
        let mut official = fixture("integrate-before-double");
        official["passed"] = json!(424_242);
        let mut published = fixture(step);
        published["official"] = official.clone();
        let input = tree
            .root
            .join("files")
            .join("input-integrate-before-double.json");
        fs::write(
            &input,
            official.to_string().replace("424242", official_count),
        )
        .unwrap();
        let output = tree.root.join("files").join(format!("{step}.json"));
        fs::write(
            &output,
            published.to_string().replace("424242", published_count),
        )
        .unwrap();
        let mut paths = vec![("integrate-before-double", input)];
        for &name in inputs_of(step) {
            paths.push((name, tree.write(&format!("input-{name}"), &fixture(name))));
        }
        let mut args = vec![
            "--workflow",
            WORKFLOW,
            "--step",
            step,
            "--output",
            output.to_str().unwrap(),
            "--contract",
            ROUTING,
        ];
        for (name, path) in &paths {
            args.extend(["--input", *name, path.to_str().unwrap()]);
        }
        tree.prompts(&args)
    };
    check("424242", "424242").passes(step);
    check("18446744073709551615", "18446744073709551615").passes(step);
    check("18446744073709551615", "18446744073709551614")
        .names("publish-results: official-unreported: ");
    check("123456789012345678901", "123456789012345678902").names(
        "publish-results: output-inexact-number: `123456789012345678902` reads as \
         `1.2345678901234567e20`",
    );
    check("424242", "378614.58032486675").names(
        "publish-results: output-inexact-number: `378614.58032486675` reads as \
         `3.786145803248667e5`",
    );
    for written in ["3.786145803248667e5", "\"378614.58032486675\""] {
        let checked = check("424242", written);
        assert!(!checked.stderr.contains("inexact"), "{}", checked.stderr);
    }
}

/// A run keeps the number rule of the contract it started under. Before contract 22 the check
/// reads an output's numbers as its JSON parser does, so a port written with a fraction past
/// 64-bit precision passes, as it did when the run saved it; from contract 22 the same output is
/// refused as inexact.
pub(crate) fn inexact_numbers_keep_their_contract() {
    let tree = Tree::new("inexact-number-contract");
    let step = "discover-behavior";
    let written = fixture(step)
        .to_string()
        .replace("\"ports\":[443]", "\"ports\":[443.0000000000000000001]");
    assert!(written.contains("443.0000000000000000001"), "{written}");
    let output = tree.root.join("files").join(format!("{step}.json"));
    fs::write(&output, &written).unwrap();
    let inputs: Vec<_> = inputs_of(step)
        .iter()
        .map(|&name| (name, tree.write(&format!("input-{name}"), &fixture(name))))
        .collect();
    let check = |contract: &str| {
        let mut args = vec![
            "--workflow",
            WORKFLOW,
            "--step",
            step,
            "--output",
            output.to_str().unwrap(),
            "--contract",
            contract,
        ];
        for (name, path) in &inputs {
            args.extend(["--input", *name, path.to_str().unwrap()]);
        }
        tree.prompts(&args)
    };
    check("12").passes(step);
    check(ROUTING)
        .names("discover-behavior: output-inexact-number: `443.0000000000000000001` reads as ");
}

/// A required field the output leaves out is missing evidence.
pub(crate) fn missing_field_is_missing_evidence() {
    let tree = Tree::new("evidence-missing");
    let mut scope = fixture("select-scope");
    scope.as_object_mut().unwrap().remove("service");
    let checked = tree.check("select-scope", &scope);
    checked.names("select-scope: evidence-missing: /: ");
    assert!(checked.stderr.contains("service"), "{}", checked.stderr);
}

/// Each client the scope pins is analyzed at the same version.
pub(crate) fn pinned_client_must_be_analyzed() {
    let tree = Tree::new("client-unanalyzed");
    let mut discovery = fixture("discover-behavior");
    discovery["clients"][0]["client"]["version"] = json!("23.2.0");
    tree.check("discover-behavior", &discovery)
        .names("discover-behavior: client-unanalyzed: azure-mgmt-resource 23.1.1");
}

/// A dependency library a scope can list by mistake: it sends no requests to the service.
pub(crate) fn dependency_client() -> Value {
    json!({ "language": "Python", "package": "typing_extensions", "version": "4.12.2" })
}

/// Discovery's question to scope about [`dependency_client`].
pub(crate) const NO_REQUESTS: &str = "typing_extensions 4.12.2 sends no requests to Azure \
                                      Resource Manager: is it a client this build analyzes?";

/// The fixture scope with [`dependency_client`] among its clients.
pub(crate) fn scope_with_dependency() -> Value {
    let mut scope = fixture("select-scope");
    scope["clients"]
        .as_array_mut()
        .unwrap()
        .push(dependency_client());
    scope
}

/// The fixture discovery that asks scope about `client` instead of analyzing it, where no
/// analyzed client lists it as a dependency.
fn discovery_asking_about(client: &Value) -> Value {
    let mut discovery = fixture("discover-behavior");
    discovery["needs_evidence"] = json!({
        "select-scope": [{ "question": NO_REQUESTS, "client": client }]
    });
    discovery
}

/// The fixture discovery that asks scope about [`dependency_client`] instead of analyzing it,
/// with the analyzed client listing it among its dependencies.
pub(crate) fn discovery_asking_about_dependency() -> Value {
    let mut discovery = discovery_asking_about(&dependency_client());
    discovery["clients"][0]["dependencies"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "name": "typing_extensions", "version": "4.12.2" }));
    discovery
}

/// The ways a scope client discovery asks about stays a client, by step 2 of the select-scope
/// prompt: each gives the scope and the discovery, and names why the client stays.
fn clients_that_stay() -> Vec<(Value, Value, &'static str)> {
    let scope = scope_with_dependency();
    let direct = discovery_asking_about(&dependency_client());
    let mut credential = discovery_asking_about_dependency();
    let mut form = credential["credential_forms"][0].clone();
    form["client"] = dependency_client();
    credential["credential_forms"]
        .as_array_mut()
        .unwrap()
        .push(form);
    let mut issuing = scope_with_dependency();
    let token = json!({ "name": "Token", "plane": "identity", "api_version": "none" });
    issuing["operations"].as_array_mut().unwrap().push(token);
    let dependency = discovery_asking_about_dependency();
    vec![
        (scope.clone(), direct, "no client discovery analyzed"),
        (scope, credential, "discovery records a credential form"),
        (issuing, dependency, "the fake issues tokens"),
    ]
}

/// Discovery may ask scope about a dependency library instead of analyzing it, and about no
/// client the select-scope prompt's step 2 keeps: a client no analyzed client depends on, such as
/// a token validator the tests call directly, one that sends a credential form, or any client
/// when the fake issues tokens is still unanalyzed, and the defect says why.
pub(crate) fn discovery_analyzes_a_client_scope_keeps() {
    let tree = Tree::new("client-stays-unanalyzed");
    for (scope, discovery, why) in clients_that_stay() {
        tree.check_under(
            Some(CLIENT_ROUTE),
            "discover-behavior",
            &discovery,
            &[("select-scope", &scope)],
        )
        .names(&format!(
            "discover-behavior: client-unanalyzed: typing_extensions 4.12.2: discovery asked \
                 scope about it, but {why}"
        ));
    }
}

/// Scope answering discovery can't drop a client step 2 of its prompt keeps, though discovery
/// asked about it: the token validator, a credential-building package, or a client no analyzed
/// client depends on. The drop fails as `client-kept` and names why the client stays.
pub(crate) fn scope_keeps_a_client_its_definition_keeps() {
    let tree = Tree::new("scope-keeps-client");
    for (earlier, asked, why) in clients_that_stay() {
        let mut reply = earlier.clone();
        reply["clients"] = fixture("select-scope")["clients"].clone();
        reply["evidence_answers"] = json!([{
            "question": NO_REQUESTS,
            "answer": "It sends no requests, so it leaves the clients.",
            "sources": ["https://pypi.org/project/typing-extensions/4.12.2/"]
        }]);
        let inputs = [("select-scope", &earlier), ("discover-behavior", &asked)];
        tree.check_under(Some(CLIENT_ROUTE), "select-scope", &reply, &inputs)
            .names(&format!(
                "select-scope: client-kept: typing_extensions 4.12.2: {why}"
            ));
    }
}

/// A scope client discovery neither analyzes nor asks scope about is still unanalyzed, so a
/// client that sends requests can't be left out of discovery.
pub(crate) fn unasked_scope_client_must_be_analyzed() {
    let tree = Tree::new("client-unasked");
    let scope = scope_with_dependency();
    tree.check_under(
        Some(CLIENT_ROUTE),
        "discover-behavior",
        &fixture("discover-behavior"),
        &[("select-scope", &scope)],
    )
    .names("discover-behavior: client-unanalyzed: typing_extensions 4.12.2");
}

/// Discovery that asks scope about a client that sends no requests passes without analyzing it,
/// so the run routes back to scope; asking again after scope kept the client and answered fails,
/// so a client that does send requests comes back to discovery to be analyzed.
pub(crate) fn no_request_client_goes_back_to_scope() {
    let tree = Tree::new("client-asked");
    let scope = scope_with_dependency();
    let discovery = discovery_asking_about_dependency();
    tree.check_under(
        Some(CLIENT_ROUTE),
        "discover-behavior",
        &discovery,
        &[("select-scope", &scope)],
    )
    .passes("discover-behavior");
    let mut kept = scope.clone();
    kept["evidence_answers"] = json!([{
        "question": NO_REQUESTS,
        "answer": "It sends the service's requests through its own transport.",
        "sources": ["https://pypi.org/project/typing-extensions/4.12.2/"]
    }]);
    tree.check_under(
        Some(CLIENT_ROUTE),
        "discover-behavior",
        &discovery,
        &[("select-scope", &kept)],
    )
    .names(&format!(
        "discover-behavior: reply-asks-question: {NO_REQUESTS}"
    ));
}

/// Scope answering discovery's question may drop the client the question names, and only that
/// client: dropping another is still a change on route back.
pub(crate) fn scope_drops_only_the_client_discovery_asked_about() {
    let tree = Tree::new("scope-drops-client");
    let earlier = scope_with_dependency();
    let asked = discovery_asking_about_dependency();
    let mut reply = fixture("select-scope");
    reply["evidence_answers"] = json!([{
        "question": NO_REQUESTS,
        "answer": "It is a dependency of the released client and sends no requests, so it \
                   leaves the clients.",
        "sources": ["https://pypi.org/project/typing-extensions/4.12.2/"]
    }]);
    let inputs = [("select-scope", &earlier), ("discover-behavior", &asked)];
    tree.check_under(Some(CLIENT_ROUTE), "select-scope", &reply, &inputs)
        .passes("select-scope");
    let mut unanswered = reply.clone();
    unanswered["evidence_answers"] = json!([]);
    tree.check_under(Some(CLIENT_ROUTE), "select-scope", &unanswered, &inputs)
        .names(&format!("select-scope: question-unanswered: {NO_REQUESTS}"));
    let mut other = reply.clone();
    other["clients"] = json!([dependency_client()]);
    tree.check_under(Some(CLIENT_ROUTE), "select-scope", &other, &inputs)
        .names("select-scope: changed-on-route-back: `clients`");
}

/// A run on contract 27 or earlier keeps the verdicts its check gave discovery: its pinned
/// workflow has no route back to scope, so a result that asks scope about a dependency library
/// fails the schema and leaves the library unanalyzed, and the attempt fails, as before contract
/// [`CLIENT_ROUTE`]. A client the select-scope prompt's step 2 keeps fails the same way, without
/// the reason contract 28 gives.
pub(crate) fn discovery_keeps_its_verdicts_before_the_client_route() {
    let tree = Tree::new("client-route-before");
    let mut cases = vec![(scope_with_dependency(), discovery_asking_about_dependency())];
    cases.extend(
        clients_that_stay()
            .into_iter()
            .map(|(scope, discovery, _)| (scope, discovery)),
    );
    for (scope, discovery) in cases {
        let checked = tree.check_under(
            Some(BEFORE_CLIENT_ROUTE),
            "discover-behavior",
            &discovery,
            &[("select-scope", &scope)],
        );
        checked.names("discover-behavior: schema-invalid: /");
        checked.names("discover-behavior: client-unanalyzed: typing_extensions 4.12.2");
        assert!(
            checked.stderr.contains("needs_evidence")
                && !checked.stderr.contains("discovery asked scope"),
            "{}",
            checked.stderr
        );
    }
}

/// A run on contract 27 or earlier keeps the verdicts its check gave scope: a scope that drops a
/// client discovery asked about changes its earlier result on route back, whether or not the
/// select-scope prompt's step 2 keeps the client, and the contract 28 reason doesn't apply.
pub(crate) fn scope_keeps_its_verdicts_before_the_client_route() {
    let tree = Tree::new("scope-route-before");
    let mut cases = vec![(scope_with_dependency(), discovery_asking_about_dependency())];
    cases.extend(
        clients_that_stay()
            .into_iter()
            .map(|(scope, discovery, _)| (scope, discovery)),
    );
    for (earlier, asked) in cases {
        let mut reply = earlier.clone();
        reply["clients"] = fixture("select-scope")["clients"].clone();
        let inputs = [("select-scope", &earlier), ("discover-behavior", &asked)];
        let checked = tree.check_under(Some(BEFORE_CLIENT_ROUTE), "select-scope", &reply, &inputs);
        checked.names("select-scope: changed-on-route-back: `clients`");
        assert!(
            !checked.stderr.contains("client-kept"),
            "{}",
            checked.stderr
        );
    }
}

/// Each operation the scope selects appears in the discovered contract.
pub(crate) fn selected_operation_must_be_discovered() {
    let tree = Tree::new("operation-undiscovered");
    let mut discovery = fixture("discover-behavior");
    discovery["contract"]["operations"]
        .as_array_mut()
        .unwrap()
        .retain(|operation| operation["operation_id"] != "ResourceGroups_List");
    tree.check("discover-behavior", &discovery)
        .names("discover-behavior: operation-undiscovered: ResourceGroups_List");
}

/// A case id appears once in the scenarios.
pub(crate) fn duplicate_scenario_is_named() {
    let tree = Tree::new("duplicate-scenario");
    let mut scenarios = fixture("write-and-validate-scenarios");
    let copy = scenario(&mut scenarios, "rg-delete").clone();
    scenarios["scenarios"].as_array_mut().unwrap().push(copy);
    tree.check("write-and-validate-scenarios", &scenarios)
        .names("write-and-validate-scenarios: duplicate-scenario: rg-delete");
}

/// A case locked from the contract is marked locked.
pub(crate) fn contract_validation_locks_the_case() {
    let tree = Tree::new("lock-mismatch");
    let mut scenarios = fixture("write-and-validate-scenarios");
    scenario(&mut scenarios, "rg-delete")["locked"] = json!(false);
    tree.check("write-and-validate-scenarios", &scenarios)
        .names("write-and-validate-scenarios: lock-mismatch: rg-delete");
}

/// A case whose expected result is still a question never locks.
pub(crate) fn open_question_never_locks() {
    let tree = Tree::new("question-locked");
    let mut scenarios = fixture("write-and-validate-scenarios");
    scenario(&mut scenarios, "rg-created-vs-existing")["locked"] = json!(true);
    tree.check("write-and-validate-scenarios", &scenarios)
        .names("write-and-validate-scenarios: question-locked: rg-created-vs-existing");
}

/// An open case states its question; a guessed result in its place fails.
pub(crate) fn open_case_states_its_question() {
    let tree = Tree::new("open-guessed");
    let mut scenarios = fixture("write-and-validate-scenarios");
    scenario(&mut scenarios, "rg-created-vs-existing")["case"]["expected_result"] =
        json!("Status 201 with the ResourceGroup body.");
    tree.check("write-and-validate-scenarios", &scenarios)
        .names("write-and-validate-scenarios: open-guessed: rg-created-vs-existing");
}

/// When the build routes back to scope or discovery, that step answers each question the build
/// asked it: an answer, or a gap that says no source settles it, with the sources read. A reply
/// that leaves a question out fails, and so does an entry with neither an answer nor a gap.
pub(crate) fn routed_back_questions_need_an_answer_or_a_gap() {
    let tree = Tree::new("evidence-answers");
    let question = "What does the list return when the tenant has no subscriptions?";
    for step in ["select-scope", "discover-behavior"] {
        let mut build = fixture("build-the-fake");
        let mut needs = json!({});
        needs[step] = json!([{ "question": question }]);
        build["needs_evidence"] = needs;
        let routed = [("build-the-fake", &build)];
        let mut reply = fixture(step);
        tree.check_with(step, &reply, &routed)
            .names(&format!("{step}: question-unanswered: {question}"));

        reply["evidence_answers"] = json!([{
            "question": question,
            "gap": "No Microsoft source describes the list for a tenant with no subscriptions.",
            "sources": ["https://learn.microsoft.com/rest/api/resources/subscriptions/list"]
        }]);
        tree.check_with(step, &reply, &routed).passes(step);

        reply["evidence_answers"][0]
            .as_object_mut()
            .unwrap()
            .remove("gap");
        let checked = tree.check_with(step, &reply, &routed);
        checked.names(&format!("{step}: "));
        assert!(
            !checked.stderr.contains("question-unanswered"),
            "{}",
            checked.stderr
        );
    }
}

/// An answer to a route back can cite a file in this repository, such as an acceptance suite's
/// verified recipe for running a released client offline, as well as an `https://` page. A
/// repository path the base doesn't hold, or a source that isn't a location, fails.
pub(crate) fn routed_back_answer_cites_a_url_or_repository_file() {
    let tree = Tree::new("answer-located");
    let recipe = tree.work().join("tests/acceptance/key-vault/README.md");
    fs::create_dir_all(recipe.parent().unwrap()).unwrap();
    fs::write(&recipe, "# Run the Key Vault acceptance clients\n").unwrap();
    let question = "How does the pinned credential get a token from a local authority offline?";
    for step in ["select-scope", "discover-behavior"] {
        let mut build = fixture("build-the-fake");
        let mut needs = json!({});
        needs[step] = json!([{ "question": question }]);
        build["needs_evidence"] = needs;
        let routed = [("build-the-fake", &build)];
        let mut reply = fixture(step);
        for good in [
            "tests/acceptance/key-vault/README.md#L7",
            "https://learn.microsoft.com/python/api/azure-identity/azure.identity.clientsecretcredential",
        ] {
            reply["evidence_answers"] = json!([{
                "question": question,
                "answer": "The suite's verified recipe passes the issuer's root as the transport's trust.",
                "sources": [good]
            }]);
            tree.check_with(step, &reply, &routed).passes(step);
        }
        for bad in ["tests/acceptance/key-vault/unwritten.md", "n/a"] {
            reply["evidence_answers"][0]["sources"] = json!([bad]);
            tree.check_with(step, &reply, &routed)
                .names(&format!("{step}: answer-unsourced: {question}"));
        }
    }
}

/// The answer-source rule starts at contract 7. A run pinned to contract 6 revalidates replies
/// the earlier check accepted, so a source that isn't a location still passes there.
pub(crate) fn routed_back_answer_source_rule_starts_at_contract_7() {
    let tree = Tree::new("answer-located-contract");
    let question = "How does the pinned credential get a token from a local authority offline?";
    for step in ["select-scope", "discover-behavior"] {
        let mut build = fixture("build-the-fake");
        let mut needs = json!({});
        needs[step] = json!([{ "question": question }]);
        build["needs_evidence"] = needs;
        let routed = [("build-the-fake", &build)];
        let mut reply = fixture(step);
        reply["evidence_answers"] = json!([{
            "question": question,
            "answer": "The suite's verified recipe passes the issuer's root as the transport's trust.",
            "sources": ["the Key Vault acceptance suite"]
        }]);
        tree.check_under(Some("6"), step, &reply, &routed)
            .passes(step);
        tree.check_under(Some("7"), step, &reply, &routed)
            .names(&format!("{step}: answer-unsourced: {question}"));
    }
}

/// A reply to a route back keeps the step's earlier result, because the scenarios and the build
/// already rest on it and the run returns straight to the build. Adding answers passes; changing
/// the selected client version fails.
pub(crate) fn routed_back_reply_keeps_the_earlier_result() {
    let tree = Tree::new("route-back-kept");
    let step = "select-scope";
    let question = "Which API version lists subscriptions?";
    let mut build = fixture("build-the-fake");
    let mut needs = json!({});
    needs[step] = json!([{ "question": question }]);
    build["needs_evidence"] = needs;
    let earlier = fixture(step);
    let routed = [("build-the-fake", &build), (step, &earlier)];

    let mut reply = earlier.clone();
    reply["evidence_answers"] = json!([{
        "question": question,
        "answer": "The selected API version, 2022-12-01.",
        "sources": ["https://learn.microsoft.com/rest/api/resources/subscriptions/list"]
    }]);
    tree.check_with(step, &reply, &routed).passes(step);

    reply["clients"][0]["version"] = "23.0.0".into();
    tree.check_with(step, &reply, &routed)
        .names("select-scope: changed-on-route-back: `clients`");
}

/// A second route back adds answers and gaps to the earlier ones and keeps them all, so a reply
/// that drops an earlier answer or gap fails.
pub(crate) fn routed_back_reply_keeps_earlier_answers_and_gaps() {
    let tree = Tree::new("route-back-kept-answers");
    let step = "select-scope";
    let (first, second) = (
        "Which API version lists subscriptions?",
        "Does the list filter by tenant?",
    );
    let sources = ["https://learn.microsoft.com/rest/api/resources/subscriptions/list"];
    let mut build = fixture("build-the-fake");
    let mut needs = json!({});
    needs[step] = json!([{ "question": second }]);
    build["needs_evidence"] = needs;
    let mut earlier = fixture(step);
    earlier["gaps"] = json!(["A"]);
    earlier["evidence_answers"] =
        json!([{ "question": first, "answer": "2022-12-01.", "sources": sources }]);
    let routed = [("build-the-fake", &build), (step, &earlier)];
    let answer =
        json!({ "question": second, "answer": "Yes, the caller's tenant.", "sources": sources });

    let mut reply = earlier.clone();
    reply["evidence_answers"] = json!([earlier["evidence_answers"][0], answer]);
    tree.check_with(step, &reply, &routed).passes(step);

    reply["evidence_answers"] = json!([answer]);
    reply["gaps"] = json!([]);
    let result = tree.check_with(step, &reply, &routed);
    result.names("select-scope: changed-on-route-back: `evidence_answers`");
    result.names("select-scope: changed-on-route-back: `gaps`");
}
