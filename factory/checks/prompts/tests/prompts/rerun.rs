//! A rerun of the scenarios step keeps the coverage of the set it replaces: each operation,
//! experience, and requirement a prior required scenario covered, at its API version, and each
//! operation and requirement it covered together. A scenario that loses coverage carries a
//! cited `dropped` entry, or the lost item an `unsupported` entry.
use crate::support::{Tree, fixture, scenario};
use serde_json::{Value, json};

const STEP: &str = "write-and-validate-scenarios";

/// The fixture set with one more required scenario: listing checked against the delete
/// requirement, a pairing no other fixture scenario covers.
pub(crate) fn prior() -> Value {
    let mut prior = fixture(STEP);
    let mut extra = scenario(&mut prior, "rg-list-follows-next-link").clone();
    extra["case"]["id"] = json!("rg-list-after-delete");
    extra["covers"] = json!(["ResourceGroups_List", "rg-delete"]);
    prior["scenarios"].as_array_mut().unwrap().push(extra);
    prior
}

/// The source the fixture's `unsupported` entry cites.
fn source() -> Value {
    fixture(STEP)["unsupported"][0]["sources"].clone()
}

/// A rerun that leaves out a prior required scenario, with coverage no other scenario keeps
/// and no reason, fails and names the scenario and what it covered.
pub(crate) fn rerun_that_drops_a_scenario_fails() {
    let tree = Tree::new("rerun-dropped");
    tree.check_with(STEP, &fixture(STEP), &[(STEP, &prior())])
        .names(
            "write-and-validate-scenarios: scenario-dropped: rg-list-after-delete: \
             ResourceGroups_List with rg-delete at 2022-09-01",
        );
}

/// The same rerun passes when a `dropped` entry says why with sources, and fails when the entry
/// names no prior scenario.
pub(crate) fn rerun_that_says_why_it_dropped_passes() {
    let tree = Tree::new("rerun-reason");
    let mut scenarios = fixture(STEP);
    scenarios["dropped"] = json!([{
        "scenario": "rg-list-after-delete",
        "reason": "Deleting a resource group never changes how the list pages, so the pairing tests nothing the list and delete scenarios don't.",
        "sources": source()
    }]);
    tree.check_with(STEP, &scenarios, &[(STEP, &prior())])
        .passes(STEP);

    scenarios["dropped"][0]["scenario"] = json!("rg-list-after-purge");
    tree.check_with(STEP, &scenarios, &[(STEP, &prior())])
        .names("write-and-validate-scenarios: dropped-unknown: rg-list-after-purge");
}

/// A rerun that keeps a scenario's ID but covers less with it fails: an operation and
/// requirement it no longer covers together, or the API version it no longer runs at.
pub(crate) fn rerun_that_narrows_a_scenario_fails() {
    let tree = Tree::new("rerun-narrowed");
    let mut scenarios = prior();
    scenario(&mut scenarios, "rg-list-after-delete")["covers"] = json!(["ResourceGroups_List"]);
    tree.check_with(STEP, &scenarios, &[(STEP, &prior())])
        .names(
            "write-and-validate-scenarios: scenario-narrowed: rg-list-after-delete: \
             ResourceGroups_List with rg-delete at 2022-09-01",
        );

    let mut moved = fixture(STEP);
    scenario(&mut moved, "rg-delete")["case"]["api_version"] = json!("2021-04-01");
    tree.check_with(STEP, &moved, &[(STEP, &fixture(STEP))])
        .names("write-and-validate-scenarios: scenario-narrowed: rg-delete: ");
}

/// From contract 12 a case that sends several API versions covers its items at each of them,
/// so a rerun that reorders the list, or splits it across two required scenarios, keeps the
/// coverage, and one that drops a version loses it. Contract 11 compares the whole list as one
/// version, as it always has.
pub(crate) fn rerun_compares_each_api_version() {
    let tree = Tree::new("rerun-versions");
    let mut scope = fixture("select-scope");
    scope["operations"][3]["api_version"] = json!(["2022-09-01", "2021-04-01"]);
    let with = |version: &str| {
        let mut scenarios = fixture(STEP);
        scenario(&mut scenarios, "rg-delete")["case"]["api_version"] = json!(version);
        scenarios
    };
    let prior = with("2022-09-01, 2021-04-01");
    let inputs = [("select-scope", &scope), (STEP, &prior)];

    let reordered = with("2021-04-01, 2022-09-01");
    tree.check_with(STEP, &reordered, &inputs).passes(STEP);

    let mut split = with("2022-09-01");
    let mut older = scenario(&mut split, "rg-delete").clone();
    older["case"]["id"] = json!("rg-delete-older");
    older["case"]["api_version"] = json!("2021-04-01");
    split["scenarios"].as_array_mut().unwrap().push(older);
    tree.check_with(STEP, &split, &inputs).passes(STEP);

    let narrowed = tree.check_with(STEP, &with("2022-09-01"), &inputs);
    narrowed.names("write-and-validate-scenarios: scenario-narrowed: rg-delete: ");
    assert!(
        narrowed
            .stderr
            .contains("ResourceGroups_Delete at 2021-04-01;")
            && !narrowed.stderr.contains("at 2022-09-01"),
        "{}",
        narrowed.stderr
    );

    let whole = tree.check_under(Some("11"), STEP, &reordered, &inputs);
    whole.names("write-and-validate-scenarios: scenario-narrowed: rg-delete: ");
    assert!(
        whole
            .stderr
            .contains("ResourceGroups_Delete at 2022-09-01, 2021-04-01;"),
        "{}",
        whole.stderr
    );
}

/// A first run has no prior set, so the same narrowed set passes.
pub(crate) fn first_run_has_nothing_to_keep() {
    let tree = Tree::new("rerun-first");
    let mut scenarios = prior();
    scenario(&mut scenarios, "rg-list-after-delete")["covers"] = json!(["ResourceGroups_List"]);
    tree.check(STEP, &scenarios).passes(STEP);
}

/// A rerun that renames and reorders scenarios but keeps every unit they covered passes.
pub(crate) fn rerun_that_renames_and_reorders_passes() {
    let tree = Tree::new("rerun-renamed");
    let mut scenarios = prior();
    let list = scenarios["scenarios"].as_array_mut().unwrap();
    list.reverse();
    for entry in list.iter_mut() {
        let id = format!("{}-again", entry["case"]["id"].as_str().unwrap());
        entry["case"]["id"] = json!(id);
    }
    tree.check_with(STEP, &scenarios, &[(STEP, &prior())])
        .passes(STEP);
}

/// The comparison is contract 8's: a run that started under contract 7 passes the same rerun,
/// so revalidating output it already accepted doesn't fail.
pub(crate) fn contract_seven_rerun_keeps_its_rules() {
    let tree = Tree::new("rerun-pinned");
    let mut scenarios = fixture(STEP);
    scenarios["dropped"] = json!([{
        "scenario": "rg-list-after-purge",
        "reason": "A dropped entry naming no prior scenario.",
        "sources": source()
    }]);
    for output in [&fixture(STEP), &scenarios] {
        tree.check_under(Some("7"), STEP, output, &[(STEP, &prior())])
            .passes(STEP);
    }
    tree.check_under(Some("8"), STEP, &fixture(STEP), &[(STEP, &prior())])
        .names("write-and-validate-scenarios: scenario-dropped: rg-list-after-delete: ");
}
