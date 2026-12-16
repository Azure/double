//! The scenarios step refuses any case that acceptance's pack validator would refuse. Acceptance
//! checks the specification pack before any client starts, so a case it refuses there costs a
//! check-and-repair attempt. The scenarios check runs the same validator on the step's cases and
//! reports its message.
use crate::support::{Tree, fixture, scenario};
use serde_json::{Value, json};

/// The fixture scenarios with the open case `rg-created-vs-existing` disputed by its own source.
fn self_disputed() -> Value {
    let mut output = fixture("write-and-validate-scenarios");
    let case = &mut scenario(&mut output, "rg-created-vs-existing")["case"];
    case["expected_result"] = json!({
        "status": "disputed",
        "investigation": "rg-put-status",
        "conflicting_sources": [case["source"].clone()],
    });
    output
}

/// A disputed case whose conflicting sources repeat its own source fails the scenarios step with
/// the pack validator's message, and the same case disputed by a distinct source passes.
pub(crate) fn scenarios_pass_the_pack_validator() {
    let tree = Tree::new("pack-valid");
    tree.check(
        "write-and-validate-scenarios",
        &fixture("write-and-validate-scenarios"),
    )
    .passes("write-and-validate-scenarios");

    tree.check("write-and-validate-scenarios", &self_disputed())
        .names(
            "write-and-validate-scenarios: pack-invalid: rg-created-vs-existing: \
             conflicting_sources must identify a source distinct from the case source",
        );

    let mut distinct = self_disputed();
    let case = &mut scenario(&mut distinct, "rg-created-vs-existing")["case"];
    let mut other = case["source"].clone();
    other["location"] = json!(
        "https://github.com/Azure/azure-rest-api-specs/blob/2e5d83cb6120f521e833f7dfc56f6397592581dd/specification/resources/resource-manager/Microsoft.Resources/stable/2022-09-01/resources.json#L831"
    );
    case["expected_result"]["conflicting_sources"] = json!([other]);
    tree.check("write-and-validate-scenarios", &distinct)
        .passes("write-and-validate-scenarios");
}

/// A locked, required case with no client release fails the scenarios step, which acceptance
/// would otherwise refuse with "names no client release" before any client starts.
pub(crate) fn locked_required_case_without_client_fails() {
    let tree = Tree::new("pack-client");
    let mut output = fixture("write-and-validate-scenarios");
    scenario(&mut output, "rg-delete")["case"]["client"] = Value::Null;
    tree.check("write-and-validate-scenarios", &output)
        .names("write-and-validate-scenarios: client-missing: rg-delete");
}

/// A run that started under contract 4 keeps that contract, so the pack validator doesn't run
/// on its scenarios.
pub(crate) fn in_flight_runs_keep_their_pack_contract() {
    let tree = Tree::new("pack-in-flight");
    tree.check_under(
        Some("4"),
        "write-and-validate-scenarios",
        &self_disputed(),
        &[],
    )
    .passes("write-and-validate-scenarios");
}
