//! Every form of a credential the pinned released clients send is tested or declared
//! unsupported. Discovery records each form an operation receives, such as a bearer token sent
//! up front and the same request resent after a claims challenge, with the client source that
//! builds it. The scenarios run a case for each form on each operation, or list the form as
//! unsupported with its sources, so a build can't pass on the one form its scenarios happened to
//! use.
use crate::support::{Tree, fixture, scenario};
use serde_json::{Value, json};

/// The credential form with `id` in a discovery output.
fn form<'a>(discovery: &'a mut Value, id: &str) -> &'a mut Value {
    discovery["credential_forms"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|entry| entry["id"] == id)
        .unwrap()
}

/// A form discovery recorded fails the scenarios step until a locked or required case through
/// the same client covers it on each operation it names, or an `unsupported` entry lists it with
/// its sources. An `unsupported` entry for the whole operation covers every form it receives. An
/// open case that names the form doesn't cover it. The rule applies from contract 5; a run that
/// started under contract 4 isn't asked for forms even when its discovery records them.
pub(crate) fn every_credential_form_is_locked_or_unsupported() {
    let tree = Tree::new("forms-covered");
    let covered = fixture("write-and-validate-scenarios");
    tree.check("write-and-validate-scenarios", &covered)
        .passes("write-and-validate-scenarios");

    let mut omitted = fixture("write-and-validate-scenarios");
    omitted["unsupported"] = json!([]);
    let uncovered = "write-and-validate-scenarios: credential-form-uncovered: \
                     bearer-token-after-claims-challenge: ResourceGroups_Delete";
    tree.check("write-and-validate-scenarios", &omitted)
        .names(uncovered);
    tree.check_under(Some("4"), "write-and-validate-scenarios", &omitted, &[])
        .passes("write-and-validate-scenarios");

    let read = "https://github.com/Azure/azure-rest-api-specs/blob/2e5d83cb6120f521e833f7dfc56f6397592581dd/specification/resources/resource-manager/Microsoft.Resources/stable/2022-09-01/resources.json#L831";
    let mut without_delete = covered.clone();
    for entry in without_delete["scenarios"].as_array_mut().unwrap() {
        entry["covers"]
            .as_array_mut()
            .unwrap()
            .retain(|item| item != "ResourceGroups_Delete");
    }
    tree.check("write-and-validate-scenarios", &without_delete)
        .names(
            "write-and-validate-scenarios: credential-form-uncovered: bearer-token: \
             ResourceGroups_Delete",
        );
    without_delete["unsupported"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "item": "ResourceGroups_Delete",
            "reason": "No use case deletes a group in this build.",
            "sources": [read]
        }));
    tree.check("write-and-validate-scenarios", &without_delete)
        .passes("write-and-validate-scenarios");

    let mut open = omitted.clone();
    scenario(&mut open, "rg-created-vs-existing")["credential_form"] =
        json!("bearer-token-after-claims-challenge");
    tree.check("write-and-validate-scenarios", &open).names(
        "write-and-validate-scenarios: credential-form-uncovered: \
         bearer-token-after-claims-challenge: ResourceGroups_CreateOrUpdate",
    );
}

/// A locked or required case on an operation that receives a credential names the form it
/// sends, a form discovery recorded, through the client release that sends it.
pub(crate) fn credential_bearing_scenario_names_its_form() {
    let tree = Tree::new("forms-named");
    let mut unnamed = fixture("write-and-validate-scenarios");
    scenario(&mut unnamed, "rg-delete")
        .as_object_mut()
        .unwrap()
        .remove("credential_form");
    let checked = tree.check("write-and-validate-scenarios", &unnamed);
    checked.names("write-and-validate-scenarios: credential-form-unnamed: rg-delete");
    checked.names(
        "write-and-validate-scenarios: credential-form-uncovered: bearer-token: \
         ResourceGroups_Delete",
    );

    let mut unknown = fixture("write-and-validate-scenarios");
    scenario(&mut unknown, "rg-delete")["credential_form"] = json!("client-secret");
    tree.check("write-and-validate-scenarios", &unknown)
        .names("write-and-validate-scenarios: credential-form-unknown: rg-delete: client-secret");

    let mut other_release = fixture("write-and-validate-scenarios");
    scenario(&mut other_release, "rg-delete")["case"]["client"]["version"] = json!("23.0.0");
    tree.check("write-and-validate-scenarios", &other_release)
        .names("write-and-validate-scenarios: credential-form-client: rg-delete: bearer-token");
}

/// Discovery records each form against the operations this service answers, for a client it
/// analyzed, citing that client's source.
pub(crate) fn credential_form_cites_its_client_source() {
    let tree = Tree::new("forms-discovered");
    let discovery = fixture("discover-behavior");
    tree.check("discover-behavior", &discovery)
        .passes("discover-behavior");

    let mut documented = discovery.clone();
    form(&mut documented, "bearer-token")["sources"] =
        json!(["https://learn.microsoft.com/rest/api/resources/resource-groups/create-or-update"]);
    tree.check("discover-behavior", &documented)
        .names("discover-behavior: credential-form-untraced: bearer-token");

    let mut elsewhere = discovery.clone();
    form(&mut elsewhere, "bearer-token")["operations"][0] = json!("ResourceGroups_Get");
    tree.check("discover-behavior", &elsewhere)
        .names("discover-behavior: credential-form-operation: bearer-token: ResourceGroups_Get");

    let mut unpinned = discovery.clone();
    form(&mut unpinned, "bearer-token")["client"]["version"] = json!("23.0.0");
    tree.check("discover-behavior", &unpinned)
        .names("discover-behavior: credential-form-client: bearer-token");

    let mut repeated = discovery.clone();
    let copy = form(&mut repeated, "bearer-token").clone();
    repeated["credential_forms"]
        .as_array_mut()
        .unwrap()
        .push(copy);
    tree.check("discover-behavior", &repeated)
        .names("discover-behavior: credential-form-repeated: bearer-token");
}

/// Contract 5 requires discovery to record the credential forms. A run that started under
/// contract 4 or earlier keeps its contract: its discovery recorded none, so its scenarios name
/// none and need no `unsupported` entry for one, and the form rules don't apply to it.
pub(crate) fn in_flight_runs_keep_their_credential_contract() {
    let tree = Tree::new("forms-contract");
    let mut earlier = fixture("discover-behavior");
    earlier.as_object_mut().unwrap().remove("credential_forms");
    tree.check("discover-behavior", &earlier)
        .names("discover-behavior: evidence-missing: ");
    tree.check_under(Some("4"), "discover-behavior", &earlier, &[])
        .passes("discover-behavior");

    let mut scenarios = fixture("write-and-validate-scenarios");
    scenarios["unsupported"] = json!([]);
    for entry in scenarios["scenarios"].as_array_mut().unwrap() {
        entry.as_object_mut().unwrap().remove("credential_form");
    }
    let inputs = [("discover-behavior", &earlier)];
    tree.check_under(
        Some("4"),
        "write-and-validate-scenarios",
        &scenarios,
        &inputs,
    )
    .passes("write-and-validate-scenarios");
    tree.check_pinned("write-and-validate-scenarios", &scenarios, &inputs)
        .passes("write-and-validate-scenarios");

    // A discovery that records forms asks for them only under contract 5.
    let recorded = [("discover-behavior", &fixture("discover-behavior"))];
    tree.check_under(
        Some("4"),
        "write-and-validate-scenarios",
        &scenarios,
        &recorded,
    )
    .passes("write-and-validate-scenarios");
    tree.check("write-and-validate-scenarios", &scenarios)
        .names("write-and-validate-scenarios: credential-form-uncovered: ");
}
