//! Scope, discovery, and scenario outputs: what the first three steps must show.
use crate::support::{Tree, WORKFLOW, authorized, fixture, scenario};
use serde_json::json;
use std::fs;

const STEPS: &[&str] = &[
    "select-scope",
    "discover-behavior",
    "write-and-validate-scenarios",
    "build-the-fake",
    "check-and-repair",
    "run-acceptance",
    "publish-results",
];

/// Each step's fixture output passes with the fixture inputs it reads. The references input
/// authorizes no reference run, so this is also the path where scenarios lock from the
/// contract and Azure validation stays open.
pub(crate) fn every_step_fixture_passes() {
    let tree = Tree::new("pass");
    for step in STEPS {
        tree.check(step, &fixture(step)).passes(step);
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
}

/// An experience served by a Microsoft emulator or local runtime routes the whole build to
/// official integration, and the route needs that experience on record.
pub(crate) fn official_runtime_routes_to_integration() {
    let tree = Tree::new("official");
    let mut scope = fixture("select-scope");
    scope["experiences"][0]["choice"] = json!("official");
    tree.check("select-scope", &scope)
        .names("select-scope: official-unrouted: ");

    let mut routed = fixture("select-scope");
    routed["official_implementation"] = json!(true);
    routed["official"] = json!({
        "name": "Example local runtime",
        "version": "1.0.0",
        "source": { "location": "https://learn.microsoft.com/example", "retrieved_on": "2026-12-12" }
    });
    tree.check("select-scope", &routed)
        .names("select-scope: official-unrecorded: ");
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
